//! Sale lifecycle transitions after checkout.
//!
//! Key functions: `finalize_sale` / `finalize_sale_in_tx` (pending to
//! completed), `complete_sale_with_resolved_shortfalls` (shortfall
//! recovery), `void_pending_sale` and `void_sale`, plus stale-pending
//! detection and reaping (`find_stale_pending_sales`,
//! `reap_stale_pending_sales`).
//!
//! Invariants: every status transition bumps `version` inside a
//! transaction; voiding never adjusts inventory; voids write audit
//! entries.

use super::*;
use crate::AuditEntry;
use crate::SaleStatus;
use foundation::{time_verdict::Boundary, timestamp::expired_stored_deadline_ids};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use std::collections::BTreeMap;

// Cross-vertical write contract for this core-owned path: Phase 5 P5.1, checked by
// `the_foreign_writes_name_owners_that_sales_declares` in `sales_lifecycle_tests.rs`.
// `payments` became sales-owned in P5.4 (modules/ownership.json). P5.3 removed the
// last `customers` write from this file: the accrual now goes through
// `Store::accrue_lifetime_spend_in_tx` in `db/customers.rs`, the single core writer
// of that crm-owned table.

/// LOY-06: award loyalty points at the moment a sale reaches `completed`.
///
/// Deliberately NON-FATAL: a captured payment must never be rolled back
/// because the loyalty ledger had a problem (missing account, tier
/// misconfiguration, …). Failures are logged and the completion proceeds;
/// the award is idempotent per sale, so a later manual earn (or a future
/// reconciliation) can recover it.
///
/// Earns on the BASE total when the CUR-02 snapshot is present: the
/// points formula is currency-naive (`total_minor * points_per_unit /
/// 100`), so charging in a low-exponent currency would otherwise
/// multiply the reward by the exchange rate.
///
/// WHAT "BASE TOTAL" COSTS, since the reason above is about currency and the
/// consequence is about trust. `base_total_minor` is CLIENT-SUPPLIED
/// (`CompleteSaleWithResolvedShortfallsArgs.base_total_minor`, copied straight
/// in `crates/kasirmu-bridge/src/pos/checkout.rs:464`) and no server read re-derives it -- the server
/// re-derives `sale.total` but not this. It is also stored faithfully: SQLite
/// `INTEGER` is an AFFINITY, not a 32-bit cap, so an i64 round-trips exactly
/// (verified against the real schema). So the earn basis is exactly what the
/// client asked for.
///
/// That feeds the POINTS ladder, which SATURATES rather than wrapping on
/// overflow -- deliberately, and pinned by
/// `compute_points_extremes_do_not_overflow` in loyalty_tests.rs. Saturating
/// is the right call for a ladder, so the open question is the INPUT, not
/// the arithmetic: bounding `base_total_minor` needs a real sale ceiling, and
/// none is defined in the schema or the engine. Guessing one would refuse
/// legitimate large sales, which is worse than an over-large award.
///
/// The sibling use of the same value REFUSES instead of saturating, because
/// `accrue_lifetime_spend_in_tx` is a plain SQL `total_spent_minor + ?1` and
/// SQLite RAISES on overflow, logged by the `tracing::warn!` below. Points
/// saturate, spend refuses: deliberate on the ladder, incidental on the
/// balance, and both visible rather than silent.
///
/// Covered by loyalty_integration.rs: `earn_basis_prefers_base_total_over_
/// the_charged_total`, `earn_basis_falls_back_to_the_sale_total_without_the_
/// snapshot`, and `base_total_minor_is_believed_without_re_derivation` --
/// delete that last one when the value is bounded.
fn apply_customer_stats_on_completion(tx: &rusqlite::Transaction<'_>, sale_id: &str) {
    let Some((customer_id, base_total_minor, total_minor, sale_currency)) =
        completion_sale_customer(tx, sale_id)
    else {
        return;
    };
    let Some(earn_total) =
        completion_earn_total(tx, sale_id, base_total_minor, total_minor, &sale_currency)
    else {
        return;
    };
    award_completion_stats(tx, &customer_id, sale_id, earn_total);
}

/// Phase 1 of [`apply_customer_stats_on_completion`]: the sale row's
/// customer and totals, or `None` when there is nobody to award (no
/// customer attached, row vanished, or the lookup failed -- logged,
/// non-fatal).
fn completion_sale_customer(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
) -> Option<(String, Option<i64>, i64, String)> {
    let sale_row = tx.query_row(
        "SELECT customer_id, base_total_minor, total_minor, currency FROM sales WHERE id = ?1",
        rusqlite::params![sale_id],
        |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        },
    );
    match sale_row {
        Ok((Some(cid), base, total, currency)) => Some((cid, base, total, currency)),
        // No customer attached (or row vanished): nothing to award.
        Ok((None, ..)) => None,
        Err(e) => {
            tracing::warn!(error = %e, sale_id, "loyalty award: sale lookup failed (non-fatal)");
            None
        }
    }
}

/// Phase 2 of [`apply_customer_stats_on_completion`]: the earn basis
/// (base total when believable, else the sale total) minus refunds
/// already taken against the pending sale, or `None` when the refunds
/// read failed and the award must be skipped rather than grossed.
fn completion_earn_total(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
    base_total_minor: Option<i64>,
    total_minor: i64,
    sale_currency: &str,
) -> Option<i64> {
    // The earn basis must never REDUCE a customer's recorded spend. `base_total_minor`
    // is client-supplied and unvalidated (see the doc block above), so a negative
    // value from a buggy or hostile client used to accrue `total_spent_minor + -X`
    // here — a silent downward write to a CRM balance, on the same path that is
    // supposed to only add to it. LOYALTY-01 already stops non-positive points
    // (`earn_points_with_conn` returns None), but the spend accrual below had no
    // such floor. A non-positive base is therefore not believed at all and the
    // server-re-derived sale total is used instead; `max(0)` keeps a corrupt total
    // from reaching the ledger as a debit.
    let gross_basis = match base_total_minor {
        Some(base) if base > 0 => base,
        _ => total_minor.max(0),
    };

    // FINALIZE-ACCRUES-THE-REFUNDED-AMOUNT-01: a refund against a PENDING sale
    // rewrites neither the sale's totals nor any earn row (its reversal finds
    // nothing to reverse, because the sale had not accrued yet), so `finalize_sale`
    // accrued the GROSS and credited the customer with money they were refunded.
    // The refunds are counted here, in the sale's own currency, and mapped onto the
    // earn basis (base currency) proportionally when the two differ — the same
    // conversion the sale itself used. Half-up, floored at zero.
    // FINALIZE-REFUNDS-READ-FAULT-ACCRUES-GROSS-01: this used `.unwrap_or(0)`,
    // the shape `crates/kasirmu-core/src/db/refunds.rs:367` records as fixed
    // ("never be mistaken for 'no refunds yet' via unwrap_or(0)"). Here the
    // mistake is bigger than the over-refund guard's: an unreadable refunds
    // table reads as "nothing was refunded", so the award below credits points
    // and lifetime spend for money the customer already got back. The award is
    // non-fatal by design, so the honest response to a failed read is to SKIP
    // it — fabricating a zero baseline is exactly what the guard exists to stop.
    let refunded_charged: i64 = match tx.query_row(
        "SELECT COALESCE(SUM(total_minor), 0) FROM refunds WHERE sale_id = ?1 AND currency = ?2",
        rusqlite::params![sale_id, sale_currency],
        |row| row.get(0),
    ) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                error = %e,
                sale_id,
                "loyalty award: refunds lookup failed, skipping the award (non-fatal)"
            );
            return None;
        }
    };
    let refunded_basis: i64 = if refunded_charged <= 0 {
        0
    } else if refunded_charged >= total_minor || total_minor <= 0 {
        gross_basis
    } else {
        let num = i128::from(refunded_charged) * i128::from(gross_basis);
        let den = i128::from(total_minor);
        i64::try_from((num * 2 + den) / (den * 2)).unwrap_or(gross_basis)
    };
    Some(gross_basis.saturating_sub(refunded_basis).max(0))
}

/// Phase 3 of [`apply_customer_stats_on_completion`]: accrue lifetime
/// spend and award points for `earn_total`, both non-fatal.
fn award_completion_stats(
    tx: &rusqlite::Transaction<'_>,
    customer_id: &str,
    sale_id: &str,
    earn_total: i64,
) {
    // CRM-06: accrue lifetime spend in the SAME base-currency amount the
    // award uses, through the core-owned crm surface (Phase 5 P5.3):
    // `Store::accrue_lifetime_spend_in_tx` in `db/customers.rs` is the single
    // writer of `total_spent_minor`, so the sale lifecycle never issues the
    // `UPDATE customers` itself. Statement-level atomic increment (no
    // read-modify-write race); SQLite raises on i64 overflow, which is logged
    // non-fatal below. The old owner — the event-bus CrmHistoryHandler — had no
    // idempotency guard and no currency validation; its subscription
    // was removed in platform/startup so this is the single writer.
    if let Err(e) = Store::accrue_lifetime_spend_in_tx(tx, customer_id, earn_total) {
        tracing::warn!(error = %e, sale_id, "customer spend accrual failed (non-fatal)");
    }
    match crate::db::loyalty::earn_points_with_conn(tx, customer_id, sale_id, earn_total) {
        Ok(Some(t)) => {
            tracing::debug!(
                sale_id,
                points = t.points,
                "loyalty points awarded on completion"
            );
        }
        // Total too small to earn — expected for near-zero sales.
        Ok(None) => {}
        Err(e) => {
            tracing::warn!(error = %e, sale_id, "loyalty award failed (non-fatal)");
        }
    }
}

impl Store<'_> {
    /// Log the `sale.completed` audit row for a pending→completed transition,
    /// using the same action string, target and payload shape as the checkout
    /// door (`sales_checkout.rs`: actor = the sale's user, `{sale_id,
    /// total_minor, currency, line_count}`), plus a `path` marker naming which
    /// door settled it.
    ///
    /// `finalize_sale` and `finalize_sale_in_tx` flip the status and award
    /// loyalty but wrote no audit row, while the checkout door logs
    /// `sale.completed` — so the same revenue event was audited on one path and
    /// silent on the other, and the two paths are the only ones that can settle
    /// a captured pending sale.
    fn log_sale_completed_on_finalize(
        tx: &rusqlite::Transaction<'_>,
        sale_id: &str,
        path: &str,
    ) -> Result<(), CoreError> {
        let (user_id, total_minor, currency, line_count): (Option<String>, i64, String, i64) = tx
            .query_row(
            "SELECT user_id, total_minor, currency, line_count FROM sales WHERE id = ?1",
            rusqlite::params![sale_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let audit = crate::AuditEntry::new(
            user_id.unwrap_or_default(),
            "sale.completed",
            Some("sale"),
            Some(sale_id),
            Some(
                serde_json::json!({
                    "sale_id": sale_id,
                    "total_minor": total_minor,
                    "currency": currency,
                    "line_count": line_count,
                    "path": path,
                })
                .to_string(),
            ),
            "success",
        );
        Self::log_audit_in_tx(tx, &audit)
    }

    /// Finalize a pending sale and post its persisted payments to the general ledger.
    ///
    /// The revenue account and tender mapping are explicit caller inputs. The sale
    /// status, loyalty/audit work, and ledger journal share one transaction; a
    /// missing mapping or invalid ledger account rolls back the entire transition.
    pub fn finalize_sale_with_ledger(
        &self,
        sale_id: &str,
        revenue_account_id: &str,
        tender_accounts: &BTreeMap<String, String>,
    ) -> Result<(), CoreError> {
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE sales SET status = 'completed', updated_at = ?1, version = version + 1 \
             WHERE id = ?2 AND status = 'pending'",
            rusqlite::params![
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                sale_id
            ],
        )?;
        if changed == 1 {
            crate::ledger_store::post_sale_journal_from_payments_in_tx(
                &tx,
                sale_id,
                revenue_account_id,
                tender_accounts,
            )
            .map_err(|error| CoreError::Validation {
                field: "ledger",
                message: error.to_string(),
            })?;
            apply_customer_stats_on_completion(&tx, sale_id);
            Self::log_sale_completed_on_finalize(&tx, sale_id, "finalize_with_ledger")?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Finalize a pending sale using tenant and currency scoped ledger mappings.
    ///
    /// Revenue and each persisted payment method are resolved inside the same
    /// transaction as the status transition. Missing mappings roll back the
    /// sale completion and leave no ledger journal behind.
    pub fn finalize_sale_with_mapped_ledger(&self, sale_id: &str) -> Result<(), CoreError> {
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE sales SET status = 'completed', updated_at = ?1, version = version + 1 \
             WHERE id = ?2 AND status = 'pending'",
            rusqlite::params![
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                sale_id
            ],
        )?;
        if changed == 1 {
            crate::ledger_store::post_sale_journal_from_mappings_in_tx(&tx, sale_id).map_err(
                |error| CoreError::Validation {
                    field: "ledger",
                    message: error.to_string(),
                },
            )?;
            apply_customer_stats_on_completion(&tx, sale_id);
            Self::log_sale_completed_on_finalize(&tx, sale_id, "finalize_with_mapped_ledger")?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Transition a pending sale's status to `completed` after payment capture is successful.
    pub fn finalize_sale(&self, sale_id: &str) -> Result<(), CoreError> {
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE sales SET status = 'completed', updated_at = ?1, version = version + 1 \
             WHERE id = ?2 AND status = 'pending'",
            rusqlite::params![
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                sale_id
            ],
        )?;
        // LOY-06: award loyalty points atomically with the transition.
        // `changed == 1` guarantees exactly one award per sale even if the
        // caller retries finalize.
        if changed == 1 {
            crate::ledger_store::post_sale_journal_if_configured_in_tx(&tx, sale_id).map_err(
                |error| CoreError::Validation {
                    field: "ledger",
                    message: error.to_string(),
                },
            )?;
            apply_customer_stats_on_completion(&tx, sale_id);
            Self::log_sale_completed_on_finalize(&tx, sale_id, "finalize")?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Same as [`Store::finalize_sale`] but inside a caller-owned transaction
    /// (used by the sync daemon's atomic remote-apply path — a nested
    /// `unchecked_transaction` there would fail with "cannot start a
    /// transaction within a transaction").
    pub fn finalize_sale_in_tx(
        tx: &rusqlite::Transaction<'_>,
        sale_id: &str,
    ) -> Result<(), CoreError> {
        let changed = tx.execute(
            "UPDATE sales SET status = 'completed', updated_at = ?1, version = version + 1 \
             WHERE id = ?2 AND status = 'pending'",
            rusqlite::params![
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                sale_id
            ],
        )?;
        // LOY-06: same atomic award inside the caller's transaction.
        if changed == 1 {
            crate::ledger_store::post_sale_journal_if_configured_in_tx(tx, sale_id).map_err(
                |error| CoreError::Validation {
                    field: "ledger",
                    message: error.to_string(),
                },
            )?;
            apply_customer_stats_on_completion(tx, sale_id);
            Self::log_sale_completed_on_finalize(tx, sale_id, "finalize_in_tx")?;
        }
        Ok(())
    }

    /// Complete a sale with cashier-resolved shortfalls (ADR-19 §6b).
    ///
    /// This is the second command in the two-command shortfall resolution flow.
    /// After [`complete_sale_deduction`](Self::complete_sale_deduction) returns a
    /// [`PartialStockResult`](crate::sale_deduction::PartialStockResult), the cashier
    /// resolves each shortfall via the Stock Shortfall dialog (pick alternative
    /// locations, split fulfillment, or manager override).
    ///
    /// The function:
    ///   1. Opens `BEGIN IMMEDIATE` (fresh transaction — the first attempt was rolled back).
    ///   2. Re-checks stock at ALL specified locations for each SKU in the resolutions.
    ///      If any location now has insufficient stock (another terminal sold the item
    ///      while the dialog was shown), returns [`CoreError::InsufficientStockAtLocation`].
    ///   3. Executes all deductions via [`adjust_stock_batch`](Self::adjust_stock_batch).
    ///   4. Writes `deduction_locations` JSON with per-line per-location breakdown.
    ///   5. Creates the sale row with `status = 'completed'` (SF-01: the
    ///      retry settles an already-captured payment, so it is terminal —
    ///      no pending window, no reaper exposure).
    ///   6. Creates payment records.
    ///   7. COMMIT.
    ///
    /// Returns [`CompleteSaleResult`](crate::sale_deduction::CompleteSaleResult) on success.
    #[allow(clippy::too_many_arguments)]
    pub fn complete_sale_with_resolved_shortfalls(
        &self,
        sale: &Sale,
        workspace_instance_id: Option<&str>,
        payment_splits: &[crate::PaymentSplitArg],
        staff_user_id: &str,
        terminal_id: Option<&str>,
        resolutions: &[crate::sale_deduction::ResolvedShortfall],
        checkout_applications: &[crate::PromotionApplication],
    ) -> Result<crate::sale_deduction::CompleteSaleResult, CoreError> {
        self.complete_sale_with_resolved_shortfalls_in_locations(
            sale,
            workspace_instance_id,
            payment_splits,
            staff_user_id,
            terminal_id,
            resolutions,
            checkout_applications,
            &[],
        )
    }

    /// Route-aware variant of [`Self::complete_sale_with_resolved_shortfalls`].
    ///
    /// `stock_locations` is the SAME allocation-priority route the first
    /// checkout attempt used (the topology runtime plan, primary first). It is
    /// consulted for every line that has no cashier resolution: the first pass
    /// spread such lines across the route, so re-deducting them at one location
    /// here made the retry refuse a sale the first pass had accepted — the
    /// Stock Shortfall dialog could then never settle a split-stock cart. An
    /// empty slice keeps the legacy single-location behaviour.
    ///
    /// BOM ingredients for unresolved lines follow the same rule and the same
    /// kitchen contract as the first pass: allocate across the route, and when
    /// the route cannot cover the requirement deduct what the primary location
    /// holds, warn, and let the sale settle (kitchen stock never blocks a sale).
    #[allow(clippy::too_many_arguments)]
    pub fn complete_sale_with_resolved_shortfalls_in_locations(
        &self,
        sale: &Sale,
        workspace_instance_id: Option<&str>,
        payment_splits: &[crate::PaymentSplitArg],
        staff_user_id: &str,
        terminal_id: Option<&str>,
        resolutions: &[crate::sale_deduction::ResolvedShortfall],
        checkout_applications: &[crate::PromotionApplication],
        stock_locations: &[crate::inventory::LocationId],
    ) -> Result<crate::sale_deduction::CompleteSaleResult, CoreError> {
        // NEGATIVE-CHARGE-UNDERCHARGE-01: this door also inserts the sale row
        // directly; a negative tip/service charge would otherwise be stored and
        // would reduce the amount collected without a grant.
        crate::validate_sale_charges(sale)?;

        use crate::inventory_transaction::InventoryTransactionId;
        use crate::sale_deduction::ResolvedShortfall;

        // MONEY-03 follow-up: same negative-qty rejection as
        // complete_sale_deduction — a negative qty would credit stock.
        for line in &sale.lines {
            if line.qty <= 0 {
                return Err(CoreError::Validation {
                    field: "qty",
                    message: format!("sale line quantity must be positive, got {}", line.qty),
                });
            }
        }

        // Enforce subscription offline grace period / read-only lock.
        self.enforce_pos_writable()?;

        // ── BEGIN IMMEDIATE ───────────────────────────────────────
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;

        // ── Phase 1: Build deduction list from resolutions ────────
        let mut deductions: Vec<crate::sale_deduction::StockDeduction> = Vec::new();
        // Track per-line per-location breakdown for deduction_locations JSON
        let mut line_deductions: Vec<serde_json::Value> = Vec::with_capacity(sale.lines.len());
        // Kitchen shortfalls on unresolved lines are warnings, never blockers —
        // the same contract the first checkout pass applies.
        let mut stock_warnings: Vec<crate::sale_deduction::StockWarning> = Vec::new();
        // Planned deductions COMPOSE within one settlement, exactly as
        // the checkout door composes them (c80518043) and as
        // `adjust_stock_batch` composes them in Phase 2: a later line
        // sharing a product (duplicate retail lines, two dishes sharing
        // an ingredient, a resolved line plus a dish using the same
        // ingredient) must be checked against stock NET of what earlier
        // lines already plan to deduct. Checking every line against the
        // untouched DB stock planned -8 + -8 against 10 on hand; Phase 2
        // then refused the whole sale with a bare
        // InsufficientStockAtLocation — blocking a kitchen order that
        // must proceed with a warning on this door too.
        let mut planned: std::collections::HashMap<(String, String), i64> =
            std::collections::HashMap::new();

        // Build a lookup: sku → ResolvedShortfall
        let resolutions_by_sku: std::collections::HashMap<&str, &ResolvedShortfall> =
            resolutions.iter().map(|r| (r.sku.as_str(), r)).collect();

        // Resolve primary/default location once for non-resolution lines.
        //
        // PROPAGATES rather than falling back, matching every bridge caller
        // (`crates/kasirmu-bridge/src/pos/checkout.rs:709`, `:869`, `:1041`, `:1111`, `:1157`;
        // `crates/kasirmu-bridge/src/pos/cart.rs:165` and `:170`),
        // `None` means LEGACY SINGLE-LOCATION, and the canonical default LOCATION is
        // the right answer for that — the same correction as the sibling in
        // `sales_checkout.rs`, and for the same reason. This used to substitute the
        // literal `"default"` as a workspace-instance id and resolve through
        // `resolve_primary_location`, which is keyed by workspace instance: nothing is
        // ever registered under that id. `provision_device` (provisioning.rs:418) creates
        // workspaces with `new_id()` and `seed_provisioned_baseline` names them
        // `default-store-pos` and friends — neither produces a bare `default`.
        // Measured 2026-10-01: 10 `db::sales::tests` failed with
        // `NotFound { entity: "workspace_instance", id: "default" }` on this path.
        let resolved_primary = match workspace_instance_id {
            Some(id) => crate::location_resolver::resolve_primary_location(&tx, id, None)?,
            None => crate::location_resolver::get_default_location_id(),
        };
        // The first pass defines the primary as the route head; mirror that when
        // a route is supplied. Without a route the resolved primary is the only
        // location, which is the legacy single-location contract.
        let route: Vec<crate::inventory::LocationId> = if stock_locations.is_empty() {
            vec![resolved_primary]
        } else {
            stock_locations.to_vec()
        };
        let primary_location = route[0].clone();
        //
        // `?` where all four bridge callers also use it. An earlier
        // `.unwrap_or_else(|_| get_default_location_id())`
        // made a FAILED resolve indistinguishable from an unbound workspace, so the
        // deduction below was applied to the CANONICAL DEFAULT location instead of the
        // one this workspace is bound to — silently, inside a committed transaction.
        //
        // The distinction that matters: tier 4 IS the documented fall-through for a
        // workspace with genuinely no binding, and `resolve_primary_location` still
        // returns it for that case. Only an ERROR reaches this line, and an error is
        // not "unbound" — it means the binding could not be read, so the store must
        // refuse rather than deduct somewhere arbitrary.

        // ADR-73 D3: the retry settles the same sale the main door priced,
        // so it owes the same tender validation — marker accepted exactly
        // with legs, every leg checked against the rail surface. No tier
        // is supplied on this door, matching the main door's unknown-tier
        // narrowing. Before this, a split retry could settle a rail the
        // main door had just refused.
        self.validate_sale_tenders(
            &primary_location,
            sale.payment_method.as_deref(),
            payment_splits,
            None,
        )?;

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        for line in &sale.lines {
            // Check product info to determine if this line tracks inventory.
            // Phase 5 P5.2: the `products` read lives in `db::inventory_seam`.
            let product_info =
                crate::db::inventory_seam::product_info_by_sku_in_tx(&tx, &line.sku)?
                    .map(|info| (info.product_id, info.product_type));

            // Same contract as the checkout path: this verdict decides whether
            // the line is deducted at all, and the fallback (Retail) tracks
            // inventory. The fallback stays so one bad row never fails the sale;
            // the helper warns.
            let tracks_inventory = product_info.as_ref().is_some_and(|(_, pt)| {
                crate::product::ProductType::parse_stored_or_default(
                    Some(pt.as_str()),
                    line.sku.as_str(),
                    "Store::complete_sale_with_resolved_shortfalls:sale_line",
                )
                .tracks_inventory()
            });

            // MSL-28: `?`, not `.unwrap_or_default()`. The recipe read decides
            // whether this line is stock-checked at all (`has_recipe` feeds
            // `needs_stock` below), so a FAILED read must not be reported as "this
            // product has no recipe": that quietly flips `needs_stock` false and
            // the line is never deducted. The product that exposes it is a SERVICE
            // item whose stock comes solely from its recipe — `tracks_inventory` is
            // false for `service`, so `has_recipe` is the only thing making the
            // line deduct at all. The sale then settles with inventory
            // under-reported and no error anywhere.
            //
            // `sales_checkout.rs:259` reads the SAME function and propagates; two
            // doors, one read, and this was the one that disagreed.
            let recipe = match product_info.as_ref() {
                Some((pid, _)) => self.get_recipe_ingredients(pid)?,
                None => vec![],
            };
            let has_recipe = !recipe.is_empty();

            let needs_stock = tracks_inventory || has_recipe;
            let mut current_line_ingredients: Vec<serde_json::Value> = Vec::new();

            // Allocations this line actually commits, per location. Recorded in
            // `deduction_locations` so a void/refund restores the right shelves.
            let mut line_allocations: Vec<crate::sale_deduction::LocationAllocation> = Vec::new();

            if let Some(resolution) = resolutions_by_sku.get(line.sku.as_str()) {
                let resolved_product_id =
                    crate::db::inventory_seam::require_product_id_by_sku_in_tx(&tx, &line.sku)?;
                // Phase 5 P5.2: logic in `plan_resolution_deductions`; reads stay here.
                let resolution_deductions = crate::sale_deduction::plan_resolution_deductions(
                    &line.sku,
                    line.qty,
                    resolution,
                    |location| {
                        let qty = crate::db::inventory_seam::location_qty_in_tx(
                            &tx,
                            &resolved_product_id,
                            location.as_str(),
                        )?;
                        let already = planned
                            .get(&(resolved_product_id.clone(), location.as_str().to_owned()))
                            .copied()
                            .unwrap_or(0);
                        Ok(qty.saturating_sub(already))
                    },
                    |location| match workspace_instance_id {
                        Some(ws_id) => crate::db::inventory_seam::allow_negative_at_in_tx(
                            &tx,
                            ws_id,
                            location.as_str(),
                        ),
                        None => Ok(false),
                    },
                )?;
                for deduction in &resolution_deductions {
                    *planned
                        .entry((
                            resolved_product_id.clone(),
                            deduction.location_id.as_str().to_owned(),
                        ))
                        .or_insert(0) += -deduction.delta;
                }
                deductions.extend(resolution_deductions);
                line_allocations = resolution
                    .allocations
                    .iter()
                    .filter(|allocation| allocation.qty > 0)
                    .cloned()
                    .collect();
            } else if needs_stock {
                // Lines NOT in resolutions but that track inventory still need
                // stock deduction because the entire first sale transaction was
                // rolled back. Allocate across the SAME route the first pass used:
                // putting the whole quantity at the primary location refuses a sale
                // the first pass would have accepted whenever the line is split
                // across locations, which is exactly the cart the Stock Shortfall
                // dialog exists to settle.
                if tracks_inventory {
                    let product_id =
                        crate::db::inventory_seam::require_product_id_by_sku_in_tx(&tx, &line.sku)?;
                    let mut availability =
                        super::sales_checkout::stock_at_locations(&tx, &product_id, &route)?;
                    for location in &mut availability {
                        if let Some(&already) = planned
                            .get(&(product_id.clone(), location.location_id.as_str().to_owned()))
                        {
                            location.qty_available = location.qty_available.saturating_sub(already);
                        }
                    }
                    let Some(allocations) = crate::sale_deduction::allocate_stock_in_route_order(
                        line.qty,
                        &availability,
                    ) else {
                        let available_qty: i64 = availability.iter().map(|l| l.qty_available).sum();
                        return Err(CoreError::InsufficientStockAtLocation {
                            sku: line.sku.clone(),
                            location_id: primary_location.clone(),
                            requested_delta: line.qty,
                            available_qty,
                        });
                    };
                    for allocation in &allocations {
                        *planned
                            .entry((
                                product_id.clone(),
                                allocation.location_id.as_str().to_owned(),
                            ))
                            .or_insert(0) += allocation.qty;
                    }
                    deductions.extend(allocations.iter().map(|allocation| {
                        crate::sale_deduction::StockDeduction {
                            sku: line.sku.clone(),
                            location_id: allocation.location_id.clone(),
                            delta: -allocation.qty,
                        }
                    }));
                    line_allocations = allocations;
                }

                // BOM ingredients for non-resolution lines: same route parity and
                // the same kitchen contract as the first pass — allocate across the
                // route, and deduct what the primary location holds (with a warning)
                // when the route cannot cover the requirement.
                if has_recipe {
                    for ingredient in recipe {
                        // Phase 5 P5.2: the `products` read lives in `db::inventory_seam`.
                        let ing_info = crate::db::inventory_seam::ingredient_info_by_id_in_tx(
                            &tx,
                            &ingredient.ingredient_product_id,
                        )?;

                        if let Some(info) = ing_info {
                            let ing_sku = info.product_id;
                            let ing_ptype_str = info.product_type;
                            // Same contract as the sale-line parse above: an
                            // unmapped ingredient type deducts stock a Service
                            // ingredient does not keep.
                            let ing_ptype = crate::product::ProductType::parse_stored_or_default(
                                Some(ing_ptype_str.as_str()),
                                &ing_sku,
                                "Store::complete_sale_with_resolved_shortfalls:recipe_ingredient",
                            );
                            if ing_ptype.tracks_inventory() {
                                // MONEY-03: same overflow contract as the primary
                                // deduction path — the non-resolution BOM branch
                                // must reject an overflowing line qty up front.
                                let required_qty = line
                                    .qty
                                    .checked_mul(ingredient.quantity_required)
                                    .ok_or_else(|| CoreError::Validation {
                                        field: "qty",
                                        message: "ingredient deduction quantity overflow".into(),
                                    })?;
                                let mut availability = super::sales_checkout::stock_at_locations(
                                    &tx,
                                    &ingredient.ingredient_product_id,
                                    &route,
                                )?;
                                for location in &mut availability {
                                    if let Some(&already) = planned.get(&(
                                        ingredient.ingredient_product_id.clone(),
                                        location.location_id.as_str().to_owned(),
                                    )) {
                                        location.qty_available =
                                            location.qty_available.saturating_sub(already);
                                    }
                                }
                                let allocations = if let Some(allocations) =
                                    crate::sale_deduction::allocate_stock_in_route_order(
                                        required_qty,
                                        &availability,
                                    ) {
                                    allocations
                                } else {
                                    let available = availability
                                        .first()
                                        .map_or(0, |location| location.qty_available);
                                    stock_warnings.push(crate::sale_deduction::StockWarning {
                                        sku: ing_sku.clone(),
                                        product_name: ing_sku.clone(),
                                        requested_qty: required_qty,
                                        qty_available: available,
                                        deficit: required_qty.saturating_sub(available),
                                    });
                                    tracing::warn!(
                                        sku = %ing_sku,
                                        requested = required_qty,
                                        available,
                                        "kitchen stock shortfall on shortfall retry — sale proceeds with warning"
                                    );
                                    if available > 0 {
                                        vec![crate::sale_deduction::LocationAllocation {
                                            location_id: primary_location.clone(),
                                            qty: available,
                                        }]
                                    } else {
                                        vec![]
                                    }
                                };
                                if !allocations.is_empty() {
                                    for allocation in &allocations {
                                        *planned
                                            .entry((
                                                ingredient.ingredient_product_id.clone(),
                                                allocation.location_id.as_str().to_owned(),
                                            ))
                                            .or_insert(0) += allocation.qty;
                                    }
                                    deductions.extend(allocations.iter().map(|allocation| {
                                        crate::sale_deduction::StockDeduction {
                                            sku: ing_sku.clone(),
                                            location_id: allocation.location_id.clone(),
                                            delta: -allocation.qty,
                                        }
                                    }));
                                    current_line_ingredients.push(serde_json::json!({
                                        "sku": ing_sku,
                                        "qty_per_unit": ingredient.quantity_required,
                                        "deductions": allocations
                                            .iter()
                                            .map(|allocation| serde_json::json!({
                                                "location_id": allocation.location_id.as_str(),
                                                "qty": allocation.qty,
                                                "sold_at": now,
                                            }))
                                            .collect::<Vec<_>>(),
                                    }));
                                }
                            }
                        }
                    }
                }
            }

            // Build deduction_locations entry from the allocations this line
            // actually commits. A line that deducts no finished goods keeps the
            // legacy single-location entry so the provenance shape is unchanged.
            let mut line_obj = if line_allocations.is_empty() {
                serde_json::json!({
                    "sale_line_id": line.id,
                    "sku": line.sku,
                    "tracks_inventory": tracks_inventory,
                    "deductions": [{
                        "location_id": primary_location.as_str(),
                        "qty": line.qty,
                        "sold_at": now
                    }],
                })
            } else {
                let deductions_entry: Vec<serde_json::Value> = line_allocations
                    .iter()
                    .map(|allocation| {
                        serde_json::json!({
                            "location_id": allocation.location_id.as_str(),
                            "qty": allocation.qty,
                            "sold_at": now
                        })
                    })
                    .collect();
                serde_json::json!({
                    "sale_line_id": line.id,
                    "sku": line.sku,
                    "tracks_inventory": tracks_inventory,
                    "deductions": deductions_entry,
                })
            };
            if !current_line_ingredients.is_empty() {
                line_obj["ingredients"] = serde_json::Value::Array(current_line_ingredients);
            }
            line_deductions.push(line_obj);
        }

        // MONEY-04: same ledger-integrity contract as complete_sale_deduction.
        validate_payment_splits_cover_total(payment_splits, sale.total.minor_units)?;

        // ── Gift-card tenders REFUSED on this door (ADR-82 D1/D6) ─────
        // A gift card is a tender: its debit has to run inside the sale's own
        // settlement transaction, capped by the amount due that transaction
        // re-derives. This door writes its sale row TERMINAL ('completed', see
        // SF-01 below), so the sale it is settling was never open — there is no
        // due to bound a debit against here, and accepting the split would
        // record a `payments` row for money no card was debited for, which is
        // exactly the split-ledger disagreement ADR-82 closes. Refuse, and say
        // where the tender belongs, rather than settle it wrong.
        if payment_splits
            .iter()
            .any(|split| split.method.trim().eq_ignore_ascii_case("gift_card"))
        {
            return Err(CoreError::Validation {
                field: "payment_method",
                message: "gift-card tenders are settled on the main checkout door, inside the \
                          sale's own settlement transaction (ADR-82); this shortfall-retry door \
                          refuses them rather than record a tender the card was never debited for"
                    .into(),
            });
        }

        // ── Phase 2: Execute deductions ───────────────────────────
        let deduct_tx_id = InventoryTransactionId::new();
        let term_id = terminal_id.map(crate::terminal::TerminalId::from);
        let user_id = crate::user::UserId::from(staff_user_id.to_owned());
        self.adjust_stock_batch(
            &tx,
            &deductions,
            Some("sale"),
            None,
            term_id.as_ref(),
            Some(&user_id),
        )?;

        // ── Phase 3: Persist sale + payments ──────────────────────
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let cur_str = std::str::from_utf8(&sale.currency.0).map_err(|e| CoreError::Validation {
            field: "currency",
            message: format!("invalid UTF-8 in currency bytes: {e}"),
        })?;

        let deduction_json = serde_json::json!({
            "version": 1,
            "lines": line_deductions,
        })
        .to_string();

        // ── Receipt hierarchy code (phase 3) ─────────────────────
        // Same mint as the main checkout door: resolve (and lazily allocate
        // when missing) the location/terminal/staff index ids, claim the
        // store-local sequence and freeze the 22-char nomor faktur inside the
        // settlement tx. When no terminal is known the code cannot be formed,
        // `display_code` stays NULL, and the sale still completes.
        let (display_code, terminal_id_val) = self.mint_receipt_code(
            &tx,
            "default",
            primary_location.as_str(),
            terminal_id,
            staff_user_id,
            &now,
        )?;

        // SF-01: the shortfall retry settles a payment that was already
        // captured before the first attempt — the sale is terminal on
        // write. Writing 'pending' here left retry sales invisible to
        // every report (they filter status='completed') and, once the
        // ADR-20 stale-pending reaper is wired, would auto-void paid
        // transactions 30 minutes later. No expiry window is needed.
        tx.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                 tendered_minor, discount_percent, discount_label, user_id,
                                 created_at, updated_at, subtotal_minor, tax_total_minor,
                                 customer_id, deduction_locations, version,
                                 pending_expires_at, tenant_id,
                                 base_currency, base_total_minor, tender_rate_millionths,
                                 tip_minor, service_charge_minor, terminal_id, display_code)
             VALUES (?1, ?2, ?3, ?4, 'completed', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 1, NULL, 'default',
                     ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
            rusqlite::params![
                sale.id, sale.total.minor_units, cur_str, sale.line_count,
                sale.payment_method, sale.tendered_minor,
                sale.discount_percent, sale.discount_label, sale.user_id,
                sale.created_at, now,
                sale.subtotal.minor_units, sale.tax_total.minor_units,
                sale.customer_id, deduction_json,
                sale.base_currency, sale.base_total_minor, sale.tender_rate_millionths,
                sale.tip_minor, sale.service_charge_minor,
                terminal_id_val, display_code,
            ],
        )?;

        // LOY-06: this is a completion path too — award points atomically,
        // exactly as finalize_sale does for the main two-step flow.
        apply_customer_stats_on_completion(&tx, &sale.id);

        for line in &sale.lines {
            insert_sale_line(&tx, line, &sale.id, "default")?;
        }

        // ── TRANSACTIONAL OUTBOX (ADR-19 §6b shortfall-resolved path) ───────────────────
        // The sync row for this sale is written HERE, inside the settlement
        // transaction, not by an event handler afterwards. Sync for sales is
        // outbox-only and there is no reconciliation sweep in the tree, so the
        // old commit-then-publish order lost the row permanently on a crash or
        // a handler error in that window - silently, because the bus swallows
        // handler Err and panics (event_bus.rs:259-281), and invisibly to the
        // operator, because a sale that was never enqueued shows up as none of
        // pending / synced / failed / oldest-pending.
        //
        // SaleSyncEnqueuer still runs on the event and now skips the insert
        // when a pending row for this sale id already exists, so this lane
        // produces exactly one row. The legacy complete_sale door (lane one,
        // sales_crud.rs create_sale + two update_sale_status calls) has no
        // transaction spanning completion and is NOT wired - it keeps relying
        // on the handler. See the note there.
        Store::enqueue_sale_outbox_in_tx(&tx, sale)?;
        // ADR-89 D3: webhook capture at the same originator seat; the
        // retry row is terminal 'completed' on write (SF-01).
        super::super::webhook_capture::capture_sale_completed_in_tx(&tx, sale, "completed")?;

        // ── AUDIT LOG IN-TX (PCI 10.2.1) ──────────────────────────────
        // Same seat and same contract as the main checkout door
        // (sales_checkout.rs): the audit row enters the settlement
        // transaction after the sale rows and before the payment inserts,
        // so a payments.idempotency_key UNIQUE collision rolls it back with
        // the sale, and AuditLogHandler's has_audit_row_for probe keeps the
        // handler from doubling it after commit.
        //
        // ACTOR DIVERGENCE (deliberate, documented on both ends): this door
        // stamps the real actor from the sale (sale.user_id); the legacy
        // complete_sale lane keeps the handler's empty-string actor because
        // SaleCompleted carries no actor field. Same action, two actor
        // shapes in audit_log depending on the settling door.
        let audit_actor = sale.user_id.clone().unwrap_or_default();
        let audit_entry = crate::AuditEntry::new(
            audit_actor,
            "sale.completed",
            Some("sale"),
            Some(sale.id.clone()),
            Some(
                serde_json::json!({
                    "sale_id": sale.id.clone(),
                    "total_minor": sale.total.minor_units,
                    "currency": cur_str,
                    "line_count": sale.lines.len(),
                })
                .to_string(),
            ),
            "success",
        );
        Store::log_audit_in_tx(&tx, &audit_entry)?;

        if !payment_splits.is_empty() {
            for split in payment_splits {
                let payment_id = uuid::Uuid::now_v7().to_string();
                let method_norm = split.method.to_ascii_lowercase();
                let gateway_status = split.effective_gateway_status();
                // COR-7: persist the split's idempotency key exactly as the
                // main checkout path does (sales_checkout.rs) — without it,
                // a shortfall-retry that commits but loses its response is
                // invisible to the replay lookup, and a re-tap would ring up
                // a second sale. UNIQUE idx_payments_idempotency_key makes
                // any colliding write fail the whole tx (fail closed).
                tx.execute(
                    "INSERT INTO payments (id, sale_id, method, amount_minor, currency,
                                           gateway_reference, gateway_status, gateway_response,
                                           created_at, idempotency_key)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    rusqlite::params![
                        payment_id,
                        sale.id,
                        method_norm,
                        split.amount_minor,
                        cur_str,
                        split.gateway_reference,
                        gateway_status,
                        split.gateway_response,
                        now,
                        split.idempotency_key,
                    ],
                )?;
                // ── TRANSACTIONAL OUTBOX (C4 S2, the producer) ────────
                // Same seat and same contract as the main checkout door
                // (sales_checkout.rs): one `payment.recorded` row PER SPLIT,
                // right after that split's INSERT, inside the settlement
                // transaction. A tender row on one door but not its sibling
                // would be the invented-inconsistency class.
                Store::enqueue_payment_recorded_outbox_in_tx(
                    &tx,
                    &payment_id,
                    &sale.id,
                    split,
                    sale.currency,
                    &now,
                )?;
            }
        }

        // ── Persist promotion applications (same tx as the sale) ──
        // PROMO-3 checkout integration: the caller reduced sale.total via
        // compute_checkout_promotions; the audit rows commit atomically
        // with the sale (guards documented on the helper).
        crate::db::promotions::persist_checkout_applications(&tx, &sale.id, checkout_applications)?;

        // ── General ledger (opt-in per tenant) ────────────────────
        // Same seat as the main checkout door: needed when a configured
        // tenant takes the shortfall-retry path. Unconfigured tenants
        // post nothing and keep today's behaviour exactly.
        crate::ledger_store::post_sale_journal_if_configured_in_tx(&tx, &sale.id).map_err(
            |error| CoreError::Validation {
                field: "ledger",
                message: error.to_string(),
            },
        )?;

        // ── Statutory numbering (regional slice 5) ────────────────
        // Same in-transaction contract as complete_sale_deduction_with_locations:
        // this is the ADR-19 §6b sibling checkout path, and a statutory number
        // on one path but not its sibling would be the invented-inconsistency
        // class. Unconfigured entities stamp nothing.
        let statutory_number = self.claim_statutory_number_for_sale(
            &tx,
            &sale.id,
            primary_location.as_str(),
            "receipt",
            &now,
        )?;

        tx.commit()?;

        // ADR #37 D3: recompute popularity for every sold SKU — the sale
        // ledger rows are durable now, so the sales signal (decayed units)
        // reflects this transaction. Runs outside the tx (read-only pass).
        //
        // O-H01: this used to call `recompute_popularity` once per LINE — five
        // queries and a full category-means JSON parse each, so an N-line sale
        // paid 6N round trips. The batch variant does four queries and one parse
        // regardless of cart size. It is one call, so a failure now warns once for
        // the whole sale instead of once per SKU; the SKUs are still identified,
        // because the error is reported against the line set that produced it.
        let sold_skus: Vec<String> = sale.lines.iter().map(|l| l.sku.clone()).collect();
        if let Err(e) = self.recompute_popularity_batch(&sold_skus) {
            tracing::warn!(
                skus = sold_skus.len(),
                error = %e,
                "popularity recompute failed after sale"
            );
        }

        Ok(crate::sale_deduction::CompleteSaleResult {
            sale_id: sale.id.clone(),
            status: foundation::SaleStatus::Completed,
            // Prefer the frozen hierarchy code; fall back to the sale id when
            // no terminal was known (display_code stays NULL — see mint).
            receipt_number: display_code.clone().unwrap_or_else(|| sale.id.clone()),
            deduct_tx_id,
            statutory_number,
            stock_warnings,
        })
    }

    /// Void a pending sale and restore the reserved/dedicated stock back to original locations.
    pub fn void_pending_sale(&self, sale_id: &str) -> Result<(), CoreError> {
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;

        // REAP-CREDITS-A-REFUNDED-PENDING-SALE-01: this credits back the FULL
        // `deduction_locations`, so reaping a sale that was already partly refunded
        // credits the refunded units a second time (measured: 2-unit sale refunded 1
        // → shelf 9, then reap → 11). A refunded pending sale is a sale that was
        // PAID for and partly returned; it must be finalized (or voided explicitly),
        // never silently expired. Refusing here leaves the stock exactly as the
        // refund left it and the reaper logs the skip.
        let refunds: i64 = tx.query_row(
            "SELECT COUNT(*) FROM refunds WHERE sale_id = ?1",
            rusqlite::params![sale_id],
            |row| row.get(0),
        )?;
        if refunds > 0 {
            tx.rollback()?;
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "sale {sale_id} has {refunds} refund(s); a refunded sale cannot be expired as stale — finalize or void it explicitly"
                ),
            });
        }

        // NULL deduction_locations is a legal state: the import/CLI door
        // (create_sale, MONEY-07) never writes the column, so imported
        // pending sales have nothing deducted through the location system.
        // Skip-credit (do NOT default-credit: that would invent stock).
        // Malformed JSON stays fail-closed.
        let deduction_locations_json: Option<String> = tx
            .query_row(
                "SELECT deduction_locations FROM sales WHERE id = ?1 AND status = 'pending'",
                rusqlite::params![sale_id],
                |row| row.get(0),
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound {
                    entity: "pending sale",
                    id: sale_id.to_owned(),
                },
                other => CoreError::Db(other),
            })?;

        match deduction_locations_json.as_deref() {
            None | Some("" | "null") => {
                tracing::info!(
                    sale_id,
                    "voiding pending sale without deduction_locations — no location credits to restore"
                );
            }
            Some(json) => {
                let v: serde_json::Value =
                    serde_json::from_str(json).map_err(|e| CoreError::Validation {
                        field: "deduction_locations",
                        message: e.to_string(),
                    })?;

                if let Some(lines) = v["lines"].as_array() {
                    for line in lines {
                        let sku = line["sku"].as_str().ok_or_else(|| CoreError::Validation {
                            field: "sku",
                            message: "missing sku in deduction_locations".into(),
                        })?;

                        // 1. Credit recipe ingredients if present
                        if let Some(ingredients) = line["ingredients"].as_array() {
                            for ing in ingredients {
                                let ing_sku =
                                    ing["sku"].as_str().ok_or_else(|| CoreError::Validation {
                                        field: "sku",
                                        message: "missing ingredient sku in deduction_locations"
                                            .into(),
                                    })?;
                                if let Some(ing_deductions) = ing["deductions"].as_array() {
                                    for d in ing_deductions {
                                        let loc_id =
                                            d["location_id"].as_str().ok_or_else(|| {
                                                CoreError::Validation {
                                                    field: "location_id",
                                                    message: "missing location_id in deductions"
                                                        .into(),
                                                }
                                            })?;
                                        let qty = d["qty"].as_i64().ok_or_else(|| {
                                            CoreError::Validation {
                                                field: "qty",
                                                message: "missing qty in deductions".into(),
                                            }
                                        })?;
                                        self.adjust_stock_at_location_with_reason(
                                            &tx,
                                            ing_sku,
                                            qty,
                                            &crate::inventory::LocationId::from(loc_id),
                                            Some("void_pending"),
                                            None,
                                            None,
                                            None,
                                        )?;
                                    }
                                }
                            }
                        }

                        // 2. Credit the dish itself ONLY IF tracks_inventory is true
                        let tracks_inv = line["tracks_inventory"].as_bool().unwrap_or(true);
                        if tracks_inv && let Some(deductions) = line["deductions"].as_array() {
                            for d in deductions {
                                let loc_id = d["location_id"].as_str().ok_or_else(|| {
                                    CoreError::Validation {
                                        field: "location_id",
                                        message: "missing location_id in deductions".into(),
                                    }
                                })?;
                                let qty =
                                    d["qty"].as_i64().ok_or_else(|| CoreError::Validation {
                                        field: "qty",
                                        message: "missing qty in deductions".into(),
                                    })?;

                                // Credit stock back (positive delta)
                                self.adjust_stock_at_location_with_reason(
                                    &tx,
                                    sku,
                                    qty,
                                    &crate::inventory::LocationId::from(loc_id),
                                    Some("void_pending"),
                                    None,
                                    None,
                                    None,
                                )?;
                            }
                        }
                    }
                }
            }
        }

        let rows = tx.execute(
            "UPDATE sales SET status = 'voided', updated_at = ?1, version = version + 1 \
             WHERE id = ?2 AND status = 'pending'",
            rusqlite::params![
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                sale_id
            ],
        )?;
        // COR-8: if the sale was already voided, skip the audit and commit silently.
        if rows == 0 {
            tx.rollback()?;
            return Ok(());
        }

        // S3: cancel any KDS tickets already created for this sale (the
        // ticket can exist between checkout completion and finalize) so the
        // voided sale never leaves a ghost ticket on the kitchen board.
        self.cancel_kds_orders_for_sale_in_tx(&tx, sale_id)?;

        // ADR-89 D3: capture only here, after the CAS rows==1 arm; the
        // rows==0 idempotent arm returned Ok above with no event, and
        // a stock-credit failure earlier rolls back before this seat.
        super::super::webhook_capture::capture_sale_voided_in_tx(&tx, sale_id, "pending")?;

        // MSL-18: this reversal used to write NO audit row, which contradicted
        // the module invariant one line above it ("voids write audit entries")
        // and its own sibling `void_sale`, which records `sale.void` with the
        // reason, user and total. A pending void reverses every stock deduction
        // the sale made and flips the row to `voided`, and it is reachable from
        // the register UI, so an operator asking who voided a sale got an answer
        // for a completed one and silence for a pending one.
        //
        // Written through `log_audit`, which JOINS this transaction rather than
        // opening its own, so the row commits or dies with the void. The reason
        // is recorded as a marker rather than a field: `void_pending_sale`'s
        // callers (the UI's failure path and the stale-pending reaper) pass no
        // user-supplied reason, and the reaper is not a user at all.
        let total_minor: Option<i64> = tx
            .query_row(
                "SELECT total_minor FROM sales WHERE id = ?1",
                rusqlite::params![sale_id],
                |row| row.get(0),
            )
            .optional()?;
        let details = serde_json::json!({
            "total_minor": total_minor,
            "reversal": "pending_sale_void",
        })
        .to_string();
        let audit = AuditEntry::new(
            "system",
            "sale.void",
            Some("sale"),
            Some(sale_id),
            Some(details),
            "success",
        );
        self.log_audit(&audit)?;

        tx.commit()?;
        Ok(())
    }

    /// Find all pending sales whose `pending_expires_at` is in the past.
    ///
    /// ADR-20 §6: a sale is considered "stale" once its 30-min expiry
    /// window (set at creation time in `complete_sale_deduction`) has
    /// fully passed. The verdict is judged in Rust through the
    /// time-verdict seam — the seam cannot run in SQL — over the
    /// pending rows carrying a stamped expiry (the partial index
    /// `idx_sales_pending_expires` from migration 096 still bounds the
    /// candidate scan to that set; there is no LIMIT for the filter
    /// to interact with). Boundary is Inclusive, preserving the
    /// former SQL spelling exactly: at the expiry instant itself the
    /// sale is NOT yet stale, one tick later it is. A NULL expiry is
    /// never stale. An unparseable stored expiry IS stale: the old
    /// text comparison let a garbage value sorting above `now` (say
    /// `zzz`) hold its stock reservation forever, so failing closed
    /// hands the row to the reaper instead. `now` is truncated to
    /// milliseconds, the precision the column stores and the former
    /// text threshold carried, so the boundary tick does not move.
    pub fn find_stale_pending_sales(&self) -> Result<Vec<String>, CoreError> {
        let now = chrono::DateTime::from_timestamp_millis(chrono::Utc::now().timestamp_millis())
            .unwrap_or_else(chrono::Utc::now);
        let mut stmt = self.conn.prepare(
            "SELECT id, pending_expires_at FROM sales \
             WHERE status = 'pending' AND pending_expires_at IS NOT NULL",
        )?;
        let candidates: Vec<(String, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()
            .map_err(CoreError::from)?;
        // Inclusive: at the expiry instant not yet stale. NULL rows
        // never reach here; a garbage expiry judges expired.
        Ok(expired_stored_deadline_ids(
            candidates,
            now,
            Boundary::Inclusive,
        ))
    }

    /// Auto-void all stale pending sales whose `pending_expires_at` has passed.
    ///
    /// ADR-20 §6: intended to be called every 60 seconds by a background
    /// worker. Each stale sale is voided via [`void_pending_sale`](Self::void_pending_sale)
    /// which credits stock back to original deduction locations.
    ///
    /// Returns the number of stale sales that were voided.
    ///
    /// # Errors
    ///
    /// - Returns `CoreError::Db` if the query fails.
    /// - Individual void failures are logged but do NOT abort the batch.
    pub fn reap_stale_pending_sales(&self) -> Result<u32, CoreError> {
        let stale = self.find_stale_pending_sales()?;
        let mut count = 0u32;
        for sale_id in &stale {
            if let Err(e) = self.void_pending_sale(sale_id) {
                // Log but don't abort — other stale sales may succeed.
                tracing::warn!("failed to void stale pending sale {}: {}", sale_id, e);
            } else {
                count += 1;
            }
        }
        Ok(count)
    }
}

// ── Void Sale ───────────────────────────────────────────────────────

impl Store<'_> {
    /// Void a sale — sets status to Voided and logs an audit entry.
    /// Does NOT adjust inventory; stock is managed independently.
    pub fn void_sale(&self, sale_id: &str, user_id: &str, reason: &str) -> Result<Sale, CoreError> {
        let sale = self.get_sale(sale_id)?.ok_or_else(|| CoreError::NotFound {
            entity: "sale",
            id: sale_id.to_owned(),
        })?;

        if sale.status != SaleStatus::Active {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "only active sales can be voided (current: {})",
                    sale.status.as_stored_str()
                ),
            });
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;

        // 1. Update status to Voided with optimistic concurrency (ADR #6).
        // The status predicate makes this a compare-and-set: the
        // pre-check above reads OUTSIDE this transaction, so a
        // concurrent finalize could complete the sale in between —
        // without the guard that completed (paid, points-awarded) sale
        // would be silently overwritten to voided.
        let rows = tx.execute(
            "UPDATE sales SET status = 'voided', updated_at = ?1, version = version + 1
             WHERE id = ?2 AND status = 'active'",
            rusqlite::params![now, sale_id],
        )?;
        if rows == 0 {
            tx.rollback()?;
            return Err(CoreError::Conflict {
                entity: "sale",
                field: "version",
            });
        }

        // 2. Audit log entry.
        let details = serde_json::json!({
            "reason": reason,
            "total_minor": sale.total.minor_units,
        })
        .to_string();
        let audit = AuditEntry::new(
            user_id,
            "sale.void",
            Some("sale"),
            Some(sale_id),
            Some(details),
            "success",
        );
        self.log_audit(&audit)?;

        // S3: cancel active KDS tickets in the same transaction — a voided
        // sale's tickets must not linger on the kitchen board.
        self.cancel_kds_orders_for_sale_in_tx(&tx, sale_id)?;

        // ── TRANSACTIONAL OUTBOX (C4 S2, the producer) ──────────────
        // The sync row for this void is written HERE, inside the void
        // transaction and after the compare-and-set above succeeded, so a void
        // made on one terminal actually reaches the others: until this seat
        // existed nothing in production enqueued `void_sale`, and the
        // pull-side arm was unreachable. The CAS is what makes the row
        // conditional - the `rows == 0` branch above rolls back before this
        // point, so a lost race writes no queue row.
        Store::enqueue_void_sale_outbox_in_tx(&tx, sale_id)?;
        // ADR-89 D3: capture only after the CAS above succeeded.
        super::super::webhook_capture::capture_sale_voided_in_tx(&tx, sale_id, "active")?;

        tx.commit()?;

        self.get_sale(sale_id)?.ok_or_else(|| CoreError::NotFound {
            entity: "sale",
            id: sale_id.to_owned(),
        })
    }
}

#[cfg(test)]
#[path = "sales_lifecycle_tests.rs"]
mod tests;
