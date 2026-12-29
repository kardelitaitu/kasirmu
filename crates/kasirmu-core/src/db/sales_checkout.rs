//! Sale checkout via ADR-19 location-aware stock deduction.
//!
//! Key functions: `complete_sale_deduction` (single-location fast path)
//! and `complete_sale_deduction_with_locations` (topology-aware,
//! multi-location allocation), plus the `batch_lookup_products` and
//! `stock_at_locations` helpers used only by this flow.
//!
//! Invariants: stock checks, deductions, sale + line persistence, and
//! deduction provenance all run inside one `BEGIN IMMEDIATE`
//! transaction; money paths use checked arithmetic (MONEY-01..07).

use super::*;
use crate::SaleStatus;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use std::collections::HashMap;

/// Live stock for one product at each route location, in route order.
///
/// `pub(super)` so the resolved-shortfall retry
/// (`db::sales_lifecycle`) reads availability through the SAME helper as the
/// first pass instead of re-deriving it.
pub(super) fn stock_at_locations(
    tx: &rusqlite::Transaction<'_>,
    product_id: &str,
    locations: &[crate::inventory::LocationId],
) -> Result<Vec<crate::sale_deduction::LocationStock>, CoreError> {
    locations
        .iter()
        .map(|location_id| {
            // A missing row is legitimate: the product was never stocked at
            // this location, and zero is the right answer. A read failure is
            // not -- `.unwrap_or(0)` used to collapse it into "out of stock",
            // which surfaced as a shortfall dialog for stock the store owns.
            //
            // CHECKOUT-BLIND-ON-LEGACY-STOCK-01: this read was summary-ONLY,
            // while the product list COALESCEs onto legacy `inventory.qty` and
            // `adjust_stock_at_location_with_reason` reads through
            // `legacy_aware_location_qty`. A store whose stock lives in the
            // legacy table therefore LISTED stock and refused to sell it. Only
            // the canonical default location takes the legacy path, because
            // legacy `inventory` holds one aggregate row per product: applying
            // it at every route location would multiply the same quantity.
            let qty: i64 = if location_id.as_str() == crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID
            {
                Store::new(tx).legacy_aware_location_qty(tx, product_id, location_id.as_str())?
            } else {
                tx.query_row(
                    "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
                    rusqlite::params![product_id, location_id.as_str()],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(0)
            };
            let location_name: String = tx
                .query_row(
                    "SELECT name FROM inventory_locations WHERE id = ?1",
                    rusqlite::params![location_id.as_str()],
                    |row| row.get(0),
                )
                .unwrap_or_else(|_| location_id.as_str().to_owned());
            Ok(crate::sale_deduction::LocationStock {
                location_id: location_id.clone(),
                location_name,
                qty_available: qty,
            })
        })
        .collect()
}

#[derive(Debug, Clone)]
struct RecipeIngredientAllocation {
    sku: String,
    qty_per_unit: i64,
    allocations: Vec<crate::sale_deduction::LocationAllocation>,
}

impl Store<'_> {
    /// Complete a sale with location-aware stock deduction (ADR-19 §6).
    ///
    /// This is the shared implementation used by both desktop and tablet
    /// POS commands. It performs the following inside a single `BEGIN IMMEDIATE`:
    ///
    /// 1. Creates an `inventory_transaction` audit session (§9a).
    /// 2. Resolves the primary deduction location via
    ///    [`resolve_primary_location`](crate::location_resolver::resolve_primary_location)
    ///    (tier 1 → explicit override, tier 2 → single-binding, tier 3 →
    ///    multi-binding primary, tier 4 → canonical default).
    /// 3. For each sale line, checks stock at the resolved(primary) location.
    ///    Collects ALL shortfalls before any writes.
    /// 4. If ANY shortfalls exist: ROLLBACK, return
    ///    [`PartialStockResult`](crate::sale_deduction::PartialStockResult)
    ///    with per-SKU shortfall details and available alternatives.
    /// 5. If ALL lines sufficed: calls [`adjust_stock_batch`](crate::db::Store::adjust_stock_batch)
    ///    atomically, creates the sale + payments, writes `deduction_locations`
    ///    JSON on the `sales` row with status = 'pending', COMMIT.
    ///
    /// The `workspace_instance_id` is used to resolve the primary location.
    /// Pass `None` for legacy single-location deployments — the canonical
    /// default UUID is used.
    #[allow(clippy::too_many_arguments)]
    pub fn complete_sale_deduction(
        &self,
        sale: &Sale,
        workspace_instance_id: Option<&str>,
        payment_splits: &[crate::PaymentSplitArg],
        staff_user_id: &str,
        terminal_id: Option<&str>,
    ) -> Result<crate::sale_deduction::CompleteSaleResult, CoreError> {
        // PROPAGATES, matching the four bridge callers and the sibling in
        // `sales_lifecycle.rs`. The earlier `.unwrap_or_else(|_| get_default_location_id())`
        // made a FAILED resolve look like an unbound workspace, so the deduction went to
        // the canonical default location instead of the bound one — silently.
        // `resolve_primary_location` already returns tier 4 for a workspace with no
        // binding, so only an ERROR reaches here, and an error is not "unbound".
        //
        // `None` means LEGACY SINGLE-LOCATION, as this function's doc has always said, and
        // the canonical default LOCATION is the right answer for that case. It used to
        // substitute the literal `"default"` as a workspace-instance id and resolve through
        // `resolve_primary_location`, which is a different question: that resolver is keyed
        // by workspace instance, and nothing is ever registered under that id.
        // `provision_device` (provisioning.rs:418) creates workspaces with `new_id()`
        // (fresh UUIDs) and `seed_provisioned_baseline` names them `default-store-pos` and
        // friends — neither produces a bare `default`. Measured 2026-10-01: 37 tests across
        // `db::sales::tests`, `payment_failure_integration` and
        // `corruption_recovery_integration` all failed with
        // `NotFound { entity: "workspace_instance", id: "default" }`.
        //
        // So `None` now takes the documented path directly, with no lookup to fail. A
        // caller that means "this workspace" passes the real id and gets the real
        // resolution, error included.
        let location = match workspace_instance_id {
            Some(id) => crate::location_resolver::resolve_primary_location(self.conn, id, None)?,
            None => crate::location_resolver::get_default_location_id(),
        };
        self.complete_sale_deduction_with_locations(
            sale,
            workspace_instance_id,
            &[location],
            payment_splits,
            staff_user_id,
            terminal_id,
            &[],
        )
    }
}

/// Batch-lookup product (id, product_type) for multiple SKUs in a single query.
///
/// Returns a `HashMap<SKU, (product_id, product_type)>`. SKUs not found
/// in the database are absent from the map (caller handles missing entries).
fn batch_lookup_products(
    conn: &rusqlite::Connection,
    skus: &[&str],
) -> Result<HashMap<String, (String, String)>, CoreError> {
    if skus.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders: Vec<String> = (0..skus.len()).map(|i| format!("?{}", i + 1)).collect();
    let sql = format!(
        "SELECT sku, id, product_type FROM products WHERE sku IN ({})",
        placeholders.join(",")
    );
    let mut stmt = conn.prepare(&sql)?;
    let params: Vec<&dyn rusqlite::types::ToSql> = skus
        .iter()
        .map(|s| s as &dyn rusqlite::types::ToSql)
        .collect();
    let rows = stmt.query_map(params.as_slice(), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut map = HashMap::new();
    for row in rows {
        let (sku, id, ptype) = row?;
        map.insert(sku, (id, ptype));
    }
    Ok(map)
}

impl Store<'_> {
    /// Complete a sale by greedily allocating each tracked line across the
    /// topology-selected locations in route order. All stock checks,
    /// deductions, sale persistence, and deduction provenance remain inside
    /// one SQLite transaction; an underfunded route set rolls back entirely.
    ///
    /// `checkout_applications` carries promotion applications the caller
    /// computed via [`Store::compute_checkout_promotions`] — the sale's
    /// total is expected to already be reduced by their sum. Each row is
    /// persisted inside this same transaction (with a duplicate guard) so
    /// the audit trail commits atomically with the sale.
    #[allow(clippy::too_many_arguments)]
    pub fn complete_sale_deduction_with_locations(
        &self,
        sale: &Sale,
        workspace_instance_id: Option<&str>,
        stock_locations: &[crate::inventory::LocationId],
        payment_splits: &[crate::PaymentSplitArg],
        _staff_user_id: &str,
        _terminal_id: Option<&str>,
        checkout_applications: &[crate::PromotionApplication],
    ) -> Result<crate::sale_deduction::CompleteSaleResult, CoreError> {
        self.complete_sale_deduction_with_locations_and_estimate(
            sale,
            workspace_instance_id,
            stock_locations,
            payment_splits,
            _staff_user_id,
            _terminal_id,
            checkout_applications,
            false,
        )
    }

    /// F2-5: checkout with the client's tax-estimate CLAIM. The claim is a
    /// boolean only — the note's content is authored by core: at insert, in
    /// the same transaction as the sale, the stamp records
    /// `{"estimated":true,"computed_tax":<i64>}` where `computed_tax` is the
    /// tax core itself computed for the cart (the caller computed it via
    /// `compute_sale_tax_for_location` before this door; nothing client-side
    /// ever writes the number). D61 ruling 4: never silent-zero — the sale
    /// is flagged so history can flag it for recompute. `false` (or the
    /// legacy wrapper) stamps nothing: NULL = unstamped = no claim.
    /// The same checkout, with the caller's effective subscription tier supplied so
    /// safety rule 4 can be enforced: a dynamic rail the tier never included is refused
    /// here rather than merely hidden in the UI.
    ///
    /// `effective_tier: None` means the CALLER could not resolve one (no signed
    /// subscription row); that skips the tier check instead of denying. An unknown tier
    /// is not a Free tier, and refusing every sale on a signature the desktop could not
    /// read would be the worst direction to fail.
    ///
    /// The tier-less door below forwards `None`, which is why every existing caller and
    /// test keeps its behaviour byte for byte; a caller that HAS the tier should use this
    /// one so the gate is live.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] naming the tender when the tier withholds it, or
    /// forwarding any error the tier-less door raises.
    #[allow(clippy::too_many_arguments)]
    pub fn complete_sale_deduction_with_locations_and_tier(
        &self,
        sale: &Sale,
        workspace_instance_id: Option<&str>,
        stock_locations: &[crate::inventory::LocationId],
        payment_splits: &[crate::PaymentSplitArg],
        staff_user_id: &str,
        terminal_id: Option<&str>,
        checkout_applications: &[crate::PromotionApplication],
        effective_tier: Option<&crate::subscription::SubscriptionTier>,
    ) -> Result<crate::sale_deduction::CompleteSaleResult, CoreError> {
        self.complete_sale_deduction_core(
            sale,
            workspace_instance_id,
            stock_locations,
            payment_splits,
            staff_user_id,
            terminal_id,
            checkout_applications,
            false,
            effective_tier,
        )
    }

    /// The tier-less door. Behaviour is unchanged from before rule 4 existed: it
    /// forwards `None`, so no tier is consulted and no sale that completed yesterday
    /// can start failing today. Callers that hold a subscription should prefer
    /// [`Self::complete_sale_deduction_with_locations_and_tier`].
    #[allow(clippy::too_many_arguments)]
    pub fn complete_sale_deduction_with_locations_and_estimate(
        &self,
        sale: &Sale,
        workspace_instance_id: Option<&str>,
        stock_locations: &[crate::inventory::LocationId],
        payment_splits: &[crate::PaymentSplitArg],
        staff_user_id: &str,
        terminal_id: Option<&str>,
        checkout_applications: &[crate::PromotionApplication],
        tax_estimated: bool,
    ) -> Result<crate::sale_deduction::CompleteSaleResult, CoreError> {
        // No tier in hand here: forward None, which skips rule 4 rather than denying.
        self.complete_sale_deduction_core(
            sale,
            workspace_instance_id,
            stock_locations,
            payment_splits,
            staff_user_id,
            terminal_id,
            checkout_applications,
            tax_estimated,
            None,
        )
    }

    /// The one checkout body. Private because the two public doors differ ONLY in
    /// whether they carry a subscription tier -- a second copy of this 600-line
    /// transaction is how the two would drift apart.
    #[allow(clippy::too_many_arguments)]
    fn complete_sale_deduction_core(
        &self,
        sale: &Sale,
        workspace_instance_id: Option<&str>,
        stock_locations: &[crate::inventory::LocationId],
        payment_splits: &[crate::PaymentSplitArg],
        _staff_user_id: &str,
        _terminal_id: Option<&str>,
        checkout_applications: &[crate::PromotionApplication],
        tax_estimated: bool,
        effective_tier: Option<&crate::subscription::SubscriptionTier>,
    ) -> Result<crate::sale_deduction::CompleteSaleResult, CoreError> {
        use crate::inventory_transaction::InventoryTransactionId;
        use crate::sale_deduction::{Shortfall, StockDeduction};

        // NEGATIVE-CHARGE-UNDERCHARGE-01: every public door funnels here, so the
        // surcharge sign check sits at this choke point rather than in each
        // wrapper. The charge fields are ADDED to the total before the payment
        // coverage check, so a negative tip or service charge is a client-
        // authored undercharge (measured: a 1000 cart settled at 200).
        crate::db::sales::validate_sale_charges(sale)?;

        // MONEY-03 follow-up: a negative line qty would record a negative
        // ledger total AND credit stock (the deduction delta is `-qty`, which
        // is positive when qty is negative). CartLine asserts qty > 0, but this
        // is the ledger boundary — reject hostile or hand-built sales up front.
        for line in &sale.lines {
            if line.qty <= 0 {
                return Err(CoreError::Validation {
                    field: "qty",
                    message: format!("sale line quantity must be positive, got {}", line.qty),
                });
            }
        }

        // Enforce subscription offline grace period / read-only lock.
        // Once the grace period expires, the register cannot process sales.
        self.enforce_pos_writable()?;

        // ADR-19 §5.2: a single IMMEDIATE transaction prevents two concurrent
        // sales from racing on the same inventory row. IMMEDIATE (not the
        // DEFERRED `unchecked_transaction` returns) is what the ADR asks for:
        // under WAL a deferred read-then-write that loses the race fails with
        // SQLITE_BUSY_SNAPSHOT, which the busy handler cannot absorb, whereas
        // IMMEDIATE contends at BEGIN where the 5000 ms busy_timeout applies.
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;

        // ── Credit facility & ceiling enforcement (F23/F24) ─────────────
        let has_credit_split = payment_splits
            .iter()
            .any(|s| s.method.eq_ignore_ascii_case("credit"))
            || sale
                .payment_method
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("credit"));

        if has_credit_split {
            if !crate::Settings::is_credit_enabled(&tx)? {
                return Err(CoreError::Validation {
                    field: "payment_method",
                    message: "store credit facility is not enabled in settings".to_string(),
                });
            }

            let max_limit_minor = crate::Settings::get_credit_max_limit(&tx)?;
            if max_limit_minor > 0 {
                // Clippy `if_not_else`: an `if !X { A } else { B }` reads better inverted.
                let credit_requested: i64 = if payment_splits.is_empty() {
                    sale.total.minor_units
                } else {
                    // MONEY-BOUNDS: checked, not `.sum()` — this runs
                    // before `validate_payment_splits_cover_total`, and a
                    // wrapped (negative) credit total would sail under
                    // the ceiling check below.
                    payment_splits
                        .iter()
                        .filter(|s| s.method.eq_ignore_ascii_case("credit"))
                        .try_fold(0_i64, |acc, s| acc.checked_add(s.amount_minor))
                        .ok_or_else(|| CoreError::Validation {
                            field: "payments",
                            message: "credit payment split total overflow".into(),
                        })?
                };

                let cust_id = sale.customer_id.as_deref().unwrap_or("");
                let cust_name = payment_splits
                    .iter()
                    .find(|s| s.method.eq_ignore_ascii_case("credit"))
                    .and_then(|s| s.gateway_reference.as_deref())
                    .unwrap_or("");

                // Compute existing unsettled credit for this customer.
                //
                // CREDIT-CEILING-SUMS-CURRENCIES-01: `credit_requested` is denominated in
                // the SALE's currency, so the existing debt it is added to must be too.
                // The sum had no currency predicate, so a 40,000 IDR debt consumed a
                // 50,000 USD ceiling and blocked a legitimate 20,000 USD credit sale —
                // minor units of two currencies added together and compared with one.
                let sale_currency = sale.total.currency.to_string();
                let outstanding_minor: i64 = tx.query_row(
                    "SELECT COALESCE(SUM(p.amount_minor), 0)
                     FROM payments p
                     JOIN sales s ON p.sale_id = s.id
                     WHERE p.method = 'credit'
                       AND p.currency = ?3
                       AND p.settled_at IS NULL
                       AND s.status != 'voided'
                       -- CREDIT-WRITEOFF-STILL-CONSUMES-01: a forgiven debt leaves
                       -- the AR book (the ageing report selects only open/partial)
                       -- but kept consuming the ceiling, so the customer stayed
                       -- blocked by a balance no screen shows and nobody can collect.
                       -- A written-off receivable is no longer outstanding credit.
                       AND NOT EXISTS (
                         SELECT 1 FROM receivables rr
                          WHERE rr.sale_id = s.id AND rr.status = 'written_off'
                       )
                       AND (
                         (?1 != '' AND s.customer_id = ?1)
                         OR (?2 != '' AND p.gateway_reference = ?2)
                         -- CREDIT-LIMIT-ANONYMOUS-BYPASS-01: a sale with neither a
                         -- customer id nor a name matched NO branch above, so the
                         -- outstanding total was 0 every time and a configured ceiling
                         -- could be exceeded one anonymous sale at a time. Anonymous
                         -- credit now shares one bucket, which is what the ceiling
                         -- means when there is nobody to attribute it to.
                         OR (
                           ?1 = '' AND ?2 = ''
                           AND COALESCE(s.customer_id, '') = ''
                           AND COALESCE(p.gateway_reference, '') = ''
                         )
                       )",
                    rusqlite::params![cust_id, cust_name, sale_currency],
                    |row| row.get(0),
                )?;

                let total_credit = outstanding_minor.saturating_add(credit_requested);
                if total_credit > max_limit_minor {
                    return Err(CoreError::Validation {
                        field: "credit_limit",
                        message: format!(
                            "credit limit exceeded: outstanding balance {outstanding_minor} + attempted credit {credit_requested} exceeds ceiling {max_limit_minor}",
                        ),
                    });
                }
            }
        }

        // ── Resolve topology route order ──────────────────────────
        let default_location = crate::location_resolver::get_default_location_id();
        let stock_locations = if stock_locations.is_empty() {
            std::slice::from_ref(&default_location)
        } else {
            stock_locations
        };
        let primary_location = stock_locations[0].clone();

        // ── Payment-rail re-validation (plan safety rule 2) ────────
        //
        // The settings UI hides rails the site has disabled, but a hidden button is
        // not an enforcement point: never trust the UI. Every tender a sale claims --
        // the header's `payment_method` and every split row -- is checked against the
        // site's EFFECTIVE rail surface before a single row is written. A market with
        // no surface configured refuses no RAIL (see the predicate's doc comment), so
        // this cannot break a store that has not set rails up yet; the ADR-73 split
        // marker rules in `validate_sale_tenders` apply regardless of surface.
        //
        // `credit` is deliberately absent from the surface: it is a CORE rail gated
        // by its own settings (F23/F24, enforced above), not a `local_payment_methods`
        // row. Checking it here would refuse every credit sale on every configured
        // site, which is the opposite of the intent.
        self.validate_sale_tenders(
            &primary_location,
            sale.payment_method.as_deref(),
            payment_splits,
            effective_tier,
        )?;

        // ── Phase 1: stock check + shortfall collection ────────────
        let mut deductions: Vec<StockDeduction> = Vec::with_capacity(sale.lines.len());
        let mut line_deductions: HashMap<String, Vec<crate::sale_deduction::LocationAllocation>> =
            HashMap::new();
        let mut recipe_line_deductions: HashMap<String, Vec<RecipeIngredientAllocation>> =
            HashMap::new();
        let mut line_tracks_inventory: HashMap<String, bool> = HashMap::new();
        let mut shortfalls: Vec<Shortfall> = Vec::new();
        let mut stock_warnings: Vec<crate::sale_deduction::StockWarning> = Vec::new();
        // Planned deductions COMPOSE within one checkout, exactly as
        // `adjust_stock_batch` composes them in Phase 2 and as the
        // inventory handler's per-line UPDATEs compose inside its
        // transaction: a later line sharing a product (duplicate retail
        // lines, two dishes sharing an ingredient, a dish plus a direct
        // sale of its ingredient) must be checked against stock NET of
        // what earlier lines already plan to deduct. Checking every
        // line against the untouched DB stock planned -8 + -8 against
        // 10 on hand; Phase 2 then refused the whole sale with a bare
        // InsufficientStockAtLocation — blocking a kitchen order that
        // must proceed with a warning, and denying the cashier the
        // shortfall-resolution dialog a single overselling line gets.
        let mut planned: HashMap<(String, String), i64> = HashMap::new();

        // Batch-lookup all SKUs in a single query (avoids N+1 per-line SELECT).
        let skus: Vec<&str> = sale.lines.iter().map(|l| l.sku.as_str()).collect();
        let product_map = batch_lookup_products(&tx, &skus)?;

        for line in &sale.lines {
            let Some((pid, ptype_str)) = product_map.get(line.sku.as_str()) else {
                shortfalls.push(Shortfall {
                    sku: line.sku.clone(),
                    product_name: line.sku.clone(),
                    requested_qty: line.qty,
                    primary_qty_available: 0,
                    deficit: line.qty,
                    primary_location_id: primary_location.clone(),
                    alternatives: vec![],
                });
                continue;
            };
            // The parsed type drives `tracks_inventory` below, which decides
            // whether this line is stock-checked at all — so an unmapped string
            // is not a cosmetic miss: Retail would shortfalled a Service product
            // on stock it does not keep. The fallback stays, the helper warns.
            let ptype = crate::product::ProductType::parse_stored_or_default(
                Some(ptype_str.as_str()),
                line.sku.as_str(),
                "Store::complete_sale_deduction_with_locations_and_estimate:sale_line",
            );
            let tracks_inventory = ptype.tracks_inventory();
            line_tracks_inventory.insert(line.id.clone(), tracks_inventory);
            let recipe = self.get_recipe_ingredients(pid)?;
            let has_recipe = !recipe.is_empty();

            if !tracks_inventory && !has_recipe {
                // Skip checking stock for non-inventory products (service and restaurant items) that do not have a recipe.
                continue;
            }

            // 1. Check composite product stock if it tracks inventory
            if tracks_inventory {
                let mut availability = stock_at_locations(&tx, pid, stock_locations)?;
                for location in &mut availability {
                    if let Some(&already) =
                        planned.get(&(pid.clone(), location.location_id.as_str().to_owned()))
                    {
                        location.qty_available = location.qty_available.saturating_sub(already);
                    }
                }
                if let Some(allocations) =
                    crate::sale_deduction::allocate_stock_in_route_order(line.qty, &availability)
                {
                    for allocation in &allocations {
                        *planned
                            .entry((pid.clone(), allocation.location_id.as_str().to_owned()))
                            .or_insert(0) += allocation.qty;
                    }
                    deductions.extend(allocations.iter().map(|allocation| StockDeduction {
                        sku: line.sku.clone(),
                        location_id: allocation.location_id.clone(),
                        delta: -allocation.qty,
                    }));
                    line_deductions.insert(line.id.clone(), allocations);
                } else {
                    let available = availability
                        .first()
                        .map_or(0, |location| location.qty_available);
                    let alternatives = if stock_locations.len() > 1 {
                        availability
                            .into_iter()
                            .skip(1)
                            .filter(|a| a.qty_available > 0)
                            .collect()
                    } else if let Some(ws_id) = workspace_instance_id {
                        crate::location_resolver::resolve_location_chain_for_sku(
                            &tx, ws_id, &line.sku, line.qty,
                        )?
                        .into_iter()
                        .filter(|a| a.location_id != primary_location)
                        .collect()
                    } else {
                        vec![]
                    };

                    shortfalls.push(Shortfall {
                        sku: line.sku.clone(),
                        product_name: line.sku.clone(),
                        requested_qty: line.qty,
                        primary_qty_available: available,
                        deficit: line.qty.saturating_sub(available),
                        primary_location_id: primary_location.clone(),
                        alternatives,
                    });
                }
            }

            // 2. Check BOM ingredients if has recipe
            if has_recipe {
                for ingredient in recipe {
                    // Load ingredient product details
                    let ing_info: Option<(String, String, String)> = match tx.query_row(
                        "SELECT sku, name, product_type FROM products WHERE id = ?1",
                        rusqlite::params![ingredient.ingredient_product_id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    ) {
                        Ok(val) => Some(val),
                        Err(rusqlite::Error::QueryReturnedNoRows) => None,
                        Err(e) => return Err(CoreError::Db(e)),
                    };

                    if let Some((ing_sku, ing_name, ing_ptype_str)) = ing_info {
                        // Same contract as the sale-line parse above: an
                        // unmapped ingredient type deducts stock a Service
                        // ingredient does not keep.
                        let ing_ptype = crate::product::ProductType::parse_stored_or_default(
                            Some(ing_ptype_str.as_str()),
                            &ing_sku,
                            "Store::complete_sale_deduction_with_locations_and_estimate:recipe_ingredient",
                        );
                        if ing_ptype.tracks_inventory() {
                            // MONEY-03: line.qty arrives from untrusted IPC input
                            // and must use checked arithmetic like `compute_line_tax`
                            // (TAX-04). Dev/test builds disable overflow checks, so
                            // a bare `*` silently wraps and completes the sale with
                            // a corrupt stock delta.
                            let required_qty = line
                                .qty
                                .checked_mul(ingredient.quantity_required)
                                .ok_or_else(|| CoreError::Validation {
                                field: "qty",
                                message: "ingredient deduction quantity overflow".into(),
                            })?;
                            let mut availability = stock_at_locations(
                                &tx,
                                &ingredient.ingredient_product_id,
                                stock_locations,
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
                            if let Some(allocations) =
                                crate::sale_deduction::allocate_stock_in_route_order(
                                    required_qty,
                                    &availability,
                                )
                            {
                                for allocation in &allocations {
                                    *planned
                                        .entry((
                                            ingredient.ingredient_product_id.clone(),
                                            allocation.location_id.as_str().to_owned(),
                                        ))
                                        .or_insert(0) += allocation.qty;
                                }
                                deductions.extend(allocations.iter().map(|allocation| {
                                    StockDeduction {
                                        sku: ing_sku.clone(),
                                        location_id: allocation.location_id.clone(),
                                        delta: -allocation.qty,
                                    }
                                }));
                                recipe_line_deductions
                                    .entry(line.id.clone())
                                    .or_default()
                                    .push(RecipeIngredientAllocation {
                                        sku: ing_sku,
                                        qty_per_unit: ingredient.quantity_required,
                                        allocations,
                                    });
                            } else {
                                let available = availability
                                    .first()
                                    .map_or(0, |location| location.qty_available);

                                // Kitchen stock (recipe BOM ingredient) does not block ordering menu items.
                                // It is only used as a warning/alarm. We deduct whatever is available.
                                if available > 0 {
                                    *planned
                                        .entry((
                                            ingredient.ingredient_product_id.clone(),
                                            primary_location.as_str().to_owned(),
                                        ))
                                        .or_insert(0) += available;
                                    deductions.push(StockDeduction {
                                        sku: ing_sku.clone(),
                                        location_id: primary_location.clone(),
                                        delta: -available,
                                    });
                                    recipe_line_deductions
                                        .entry(line.id.clone())
                                        .or_default()
                                        .push(RecipeIngredientAllocation {
                                            sku: ing_sku.clone(),
                                            qty_per_unit: ingredient.quantity_required,
                                            allocations: vec![
                                                crate::sale_deduction::LocationAllocation {
                                                    location_id: primary_location.clone(),
                                                    qty: available,
                                                },
                                            ],
                                        });
                                }

                                stock_warnings.push(crate::sale_deduction::StockWarning {
                                    sku: ing_sku.clone(),
                                    product_name: ing_name,
                                    requested_qty: required_qty,
                                    qty_available: available,
                                    deficit: required_qty.saturating_sub(available),
                                });

                                tracing::warn!(
                                    sku = %ing_sku,
                                    requested = required_qty,
                                    available = available,
                                    "kitchen stock shortfall for recipe ingredient — menu order proceeds with warning"
                                );
                            }
                        }
                    }
                }
            }
        }

        // ── Retail shortfall path: rollback, return PartialStockResult ───
        // Only finished goods (retail products that track inventory directly)
        // require cashier multi-location resolution. Kitchen stock shortfalls
        // bypass this and proceed as warnings above.
        if !shortfalls.is_empty() {
            tx.rollback()?;
            return Err(CoreError::Validation {
                field: "stock",
                message: serde_json::to_string(&crate::sale_deduction::PartialStockResult {
                    requires_resolution: true,
                    shortfalls,
                })
                .unwrap_or_else(|_| "shortfalls serialization failed".into()),
            });
        }

        // MONEY-04: validate payment splits against the ledger total AFTER
        // stock resolution (so the PartialStockResult dialog keeps precedence)
        // but BEFORE any write — the error path rolls the whole tx back.
        // The total is promotion-reduced when the caller applied checkout
        // promotions (PROMO-3 integration).
        validate_payment_splits_cover_total(payment_splits, sale.total.minor_units)?;

        // ── Phase 2: execute deductions ───────────────────────────
        let deduct_tx_id = InventoryTransactionId::new();
        let term_id = _terminal_id.map(crate::terminal::TerminalId::from);
        let user_id = crate::user::UserId::from(_staff_user_id.to_owned());
        self.adjust_stock_batch(
            &tx,
            &deductions,
            Some("sale"),
            None,
            term_id.as_ref(),
            Some(&user_id),
        )?;

        // ── Write deduction_locations JSON ────────────────────────
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let deduction_json = serde_json::json!({
            "version": 1,
            "lines": sale.lines.iter().map(|line| {
                let tracks_inv = line_tracks_inventory.get(&line.id).copied().unwrap_or(true);
                let deductions = line_deductions
                    .get(&line.id.clone()).map_or_else(|| vec![serde_json::json!({
                        "location_id": primary_location.as_str(),
                        "qty": line.qty,
                        "sold_at": now,
                    })], |allocations| {
                        allocations
                            .iter()
                            .map(|allocation| serde_json::json!({
                                "location_id": allocation.location_id.as_str(),
                                "qty": allocation.qty,
                                "sold_at": now,
                            }))
                            .collect::<Vec<_>>()
                    });
                let mut line_obj = serde_json::json!({
                    "sale_line_id": line.id,
                    "sku": line.sku,
                    "tracks_inventory": tracks_inv,
                    "deductions": deductions,
                });
                if let Some(ing_allocs) = recipe_line_deductions.get(&line.id) {
                    let ingredients: Vec<serde_json::Value> = ing_allocs.iter().map(|ing| {
                        serde_json::json!({
                            "sku": ing.sku,
                            "qty_per_unit": ing.qty_per_unit,
                            "deductions": ing.allocations.iter().map(|alloc| {
                                serde_json::json!({
                                    "location_id": alloc.location_id.as_str(),
                                    "qty": alloc.qty,
                                    "sold_at": now,
                                })
                            }).collect::<Vec<_>>(),
                        })
                    }).collect();
                    line_obj["ingredients"] = serde_json::Value::Array(ingredients);
                }
                line_obj
            }).collect::<Vec<_>>()
        })
        .to_string();

        // ── Persist sale + payments ───────────────────────────────
        let cur_str = std::str::from_utf8(&sale.currency.0).map_err(|e| CoreError::Validation {
            field: "currency",
            message: format!("invalid UTF-8 in currency bytes: {e}"),
        })?;

        // F2-5: the estimate note is composed HERE, at insert, inside the
        // checkout transaction — the computed tax is core's own number, the
        // client only supplied the boolean claim.
        let tax_estimate_note: Option<String> = if tax_estimated {
            Some(
                serde_json::json!({
                    "estimated": true,
                    "computed_tax": sale.tax_total.minor_units,
                })
                .to_string(),
            )
        } else {
            None
        };

        // ADR-20 §6: pending_expires_at = NOW + 30 min for stale-reaper.
        let pending_expires_at = chrono::Utc::now()
            .checked_add_signed(chrono::Duration::minutes(30))
            .map_or_else(
                || now.clone(),
                |t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            );

        // ── Receipt hierarchy code (phase 3) ─────────────────────
        // Mint the frozen 22-char nomor faktur and capture the terminal id.
        // Indices are resolved (and allocated lazily when missing) and the
        // sequence is claimed inside this same tx, so a voided sale consumes
        // neither an index nor a number. When no terminal is known the code
        // cannot be formed; `display_code` stays NULL and the sale still
        // completes with today's behaviour.
        let (display_code, terminal_id_val) = self.mint_receipt_code(
            &tx,
            "default",
            primary_location.as_str(),
            _terminal_id,
            _staff_user_id,
            &now,
        )?;

        tx.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                 tendered_minor, discount_percent, discount_label, user_id,
                                 created_at, updated_at, subtotal_minor, tax_total_minor,
                                 customer_id, deduction_locations, version,
                                 pending_expires_at, tenant_id,
                                 base_currency, base_total_minor, tender_rate_millionths,
                                 tip_minor, service_charge_minor, tax_estimate_note,
                                 terminal_id, display_code)
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 1, ?16, 'default',
                     ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
            rusqlite::params![
                sale.id, sale.total.minor_units, cur_str, sale.line_count,
                sale.payment_method, sale.tendered_minor,
                sale.discount_percent, sale.discount_label, sale.user_id,
                sale.created_at, now,
                sale.subtotal.minor_units, sale.tax_total.minor_units,
                sale.customer_id, deduction_json, pending_expires_at,
                sale.base_currency, sale.base_total_minor, sale.tender_rate_millionths,
                sale.tip_minor, sale.service_charge_minor, tax_estimate_note,
                terminal_id_val, display_code,
            ],
        )?;

        for line in &sale.lines {
            insert_sale_line(&tx, line, &sale.id, "default")?;
        }

        // ── TRANSACTIONAL OUTBOX (main checkout path) ───────────────────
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
        // row above is 'pending', finalize captures nothing.
        super::super::webhook_capture::capture_sale_completed_in_tx(&tx, sale, "pending")?;

        // ── AUDIT LOG IN-TX (PCI 10.2.1) ──────────────────────────────
        // The audit row for this sale is written HERE, inside the
        // settlement transaction, at the same seat as the outbox row: after
        // the sale rows, before the payment inserts, so a later UNIQUE
        // collision on payments.idempotency_key takes the audit row down
        // with the sale exactly as it takes the queue row down. The audit
        // lane's analogue of SaleSyncEnqueuer's outbox guard is
        // AuditLogHandler, which probes has_audit_row_for and skips when
        // this row already exists, so this lane produces exactly one row.
        // The legacy complete_sale door (lane one, sales_crud.rs create_sale
        // + two update_sale_status calls) has no transaction spanning
        // completion and is NOT wired - it keeps relying on the handler.
        //
        // ACTOR DIVERGENCE (deliberate, documented on both ends): the wired
        // doors stamp the real actor from the sale (sale.user_id - PCI
        // 10.2.1 requires the user ID), while the legacy lane keeps the
        // empty-string actor the handler has always written, because
        // SaleCompleted carries no actor field. The same action therefore
        // has two actor shapes in audit_log depending on which door settled
        // the sale; do not "fix" one end without the other.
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

        // ── Gift-card tenders, INSIDE the settlement transaction (ADR-82) ──
        // A gift card is a tender, so the card is debited here — after the sale
        // rows exist, before the tender rows do — and never before or after
        // settlement. `redeem_gift_card_in_tx` re-derives the amount due from
        // the sale's own line items and the tenders already recorded, so the
        // card cannot pay more than the sale is owed, cannot pay a sale that is
        // unknown, closed, or another store's, and a settlement that fails rolls
        // the debit back with it: the card is untouched.
        settle_gift_card_tenders_in_tx(
            &tx,
            &sale.id,
            cur_str,
            sale.user_id.as_deref().unwrap_or_default(),
            payment_splits,
        )?;

        // Create payment records.
        // A gift-card split reaches this loop like every other tender: the row
        // it writes IS the tender the debit above was matched to, in the same
        // transaction, so the ledger can never show paid money the card was not
        // debited for.
        if !payment_splits.is_empty() {
            for split in payment_splits {
                let payment_id = uuid::Uuid::now_v7().to_string();
                let method_norm = split.method.to_ascii_lowercase();
                let gateway_status = split.effective_gateway_status();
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
                // One `payment.recorded` row PER SPLIT, immediately after
                // that split's INSERT, inside the settlement transaction: the
                // pull-side arm inserts one `payments` row per item and probes
                // that row's own identity, so a single item carrying several
                // tenders could not be replayed idempotently. Until this seat
                // existed nothing in production enqueued `payment.recorded`,
                // and the arm was unreachable. The UNIQUE collision on
                // `payments.idempotency_key` that the outbox seat above is
                // tested against still rolls back every row written here.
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

        // ── Receivable for deferred tenders (same tx as the sale) ──
        // RECEIVABLE-WRITTEN-AFTER-COMMIT-01: the POS used to raise this with a
        // SECOND IPC after the sale had committed, and only toasted the failure.
        // A revoked `receivables:create`, a busy DB or a closed window then left a
        // completed kasbon sale that nobody owed: absent from the Kasbon screen,
        // uncollectable, and still counted against the customer by the checkout
        // credit ceiling. The debt belongs to the sale, so it is written HERE —
        // the same seat as the outbox and audit rows — and a failure rolls the
        // sale back instead of losing the debt.
        // MONEY-BOUNDS: checked fold (refusal on overflow) — this sum
        // becomes a receivable amount, so a wrap would mint wrong debt.
        let deferred_minor: i64 = payment_splits
            .iter()
            .filter(|split| {
                matches!(
                    split.method.to_ascii_lowercase().as_str(),
                    "open_bill" | "pay_later" | "credit"
                )
            })
            .try_fold(0_i64, |acc, split| acc.checked_add(split.amount_minor))
            .ok_or_else(|| CoreError::Validation {
                field: "payments",
                message: "deferred payment split total overflow".into(),
            })?;
        if deferred_minor > 0
            && let Some(customer_id) = sale.customer_id.as_deref()
        {
            let receivable = crate::receivable::NewReceivable {
                // The sales row above is stamped 'default' by this lane; the debt
                // follows the sale's own tenant rather than inventing one.
                tenant_id: "default".into(),
                customer_id: customer_id.to_string(),
                sale_id: Some(sale.id.clone()),
                source: "pos".into(),
                reference: display_code.clone().unwrap_or_else(|| sale.id.clone()),
                amount: crate::Money {
                    minor_units: deferred_minor,
                    currency: sale.currency,
                },
                due_date: None,
                note: String::default(),
            };
            self.create_receivable_in_tx(&receivable)?;
        }

        // ── Persist promotion applications (same tx as the sale) ──
        // PROMO-3 checkout integration: the caller reduced sale.total via
        // compute_checkout_promotions; the audit rows commit atomically
        // with the sale (guards documented on the helper).
        crate::db::promotions::persist_checkout_applications(&tx, &sale.id, checkout_applications)?;

        // ── Statutory numbering (regional slice 5) ────────────────
        // The claim runs INSIDE this transaction (constraint: statutory
        // sequence writes must be atomic with the sale — a rolled-back
        // sale must not consume a number). Unconfigured entities stamp
        // nothing and keep today's behavior. The `now` timestamp drives
        // the period bucket, matching the sale's own business moment.
        let statutory_number = self.claim_statutory_number_for_sale(
            &tx,
            &sale.id,
            primary_location.as_str(),
            "receipt",
            &now,
        )?;

        tx.commit()?;

        Ok(crate::sale_deduction::CompleteSaleResult {
            sale_id: sale.id.clone(),
            status: SaleStatus::Pending,
            // Prefer the frozen hierarchy code; fall back to the sale id only
            // when no terminal was known (display_code stays NULL — see mint).
            receipt_number: display_code.clone().unwrap_or_else(|| sale.id.clone()),
            deduct_tx_id,
            statutory_number,
            stock_warnings,
        })
    }
}

/// Debit every gift-card tender of a settlement, inside the settlement
/// transaction (ADR-82 D1-D6).
///
/// Called by the checkout door after the sale rows exist and BEFORE its tender
/// loop inserts the `payments` rows: the due a card is capped by is the sale's
/// own, and the tenders this same settlement is about to write are not yet part
/// of it. A failure here rolls the whole settlement back, so stored value is
/// never debited for a sale that does not complete — and because the door's
/// tender loop runs unconditionally over the same splits, the debit can never
/// commit without the tender row that records it.
///
/// The card number travels in `gateway_reference`, the field every rail-backed
/// tender uses for the reference its rail returns. A gift-card split without one
/// names no card to debit, so it is refused rather than written as paid.
fn settle_gift_card_tenders_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
    currency: &str,
    actor: &str,
    payment_splits: &[crate::PaymentSplitArg],
) -> Result<(), CoreError> {
    for split in payment_splits
        .iter()
        .filter(|split| split.method.trim().eq_ignore_ascii_case("gift_card"))
    {
        let card = split
            .gateway_reference
            .as_deref()
            .map(str::trim)
            .filter(|card| !card.is_empty())
            .ok_or_else(|| CoreError::Validation {
                field: "gateway_reference",
                message: "a gift card tender must carry the card number in gateway_reference"
                    .into(),
            })?;
        Store::redeem_gift_card_in_tx(
            tx,
            card,
            split.amount_minor,
            sale_id,
            Some(currency),
            None,
            actor,
        )?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "sales_checkout_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "webhook_writer_census_tests.rs"]
mod webhook_writer_census_tests;
