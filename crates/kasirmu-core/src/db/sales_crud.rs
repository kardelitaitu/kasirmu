//! Sale row CRUD and query helpers.
//!
//! Key functions: `create_sale` / `create_sale_in_tx`, the `list_sales*`
//! family (history cap, store, user, customer scopes), `get_sale` and
//! `update_sale_status`, with the shared `validate_sale_money` /
//! `insert_sale_with_lines` helpers and the shared `row_to_sale_line` /
//! `row_to_sale_header` row mappers.
//!
//! Tenant scoping: the three doors above come in two shapes each. The
//! un-suffixed one writes and reads under `'default'`, which is correct for a
//! store database (one tenant by construction, per the tenant migrations'
//! own rationale) and is what every non-HTTP lane in this crate uses. The
//! `_for_tenant` twin carries the tenant into the predicate, and is what the
//! kasirmu-api sales routes use — they resolve a tenant from the token claim
//! and cannot authorise another tenant's row with it. There is no third
//! shape: a door that silently substitutes `'default'` for a tenant the
//! caller held is the defect the `_for_tenant` family exists to prevent.
//!
//! Invariants: money and quantities are i64 minor units validated by
//! the MONEY-06/07 rules; all writes run in explicit transactions.

use super::*;
use crate::SaleStatus;
use crate::db::row_currency;
use rusqlite::OptionalExtension;

/// Validate the non-negative money/qty class guarded by MONEY-06/MONEY-07
/// (shared by `create_sale` and `create_sale_in_tx`).
fn validate_sale_money(sale: &Sale) -> Result<(), CoreError> {
    for line in &sale.lines {
        if line.qty <= 0 {
            return Err(CoreError::Validation {
                field: "qty",
                message: format!("sale line quantity must be positive, got {}", line.qty),
            });
        }
        if line.line_total.minor_units < 0 {
            return Err(CoreError::Validation {
                field: "line_total",
                message: format!(
                    "sale line total must be non-negative, got {}",
                    line.line_total.minor_units
                ),
            });
        }
        if line.tax_amount.minor_units < 0 {
            return Err(CoreError::Validation {
                field: "tax_amount",
                message: format!(
                    "sale line tax must be non-negative, got {}",
                    line.tax_amount.minor_units
                ),
            });
        }
    }
    if sale.total.minor_units < 0 {
        return Err(CoreError::Validation {
            field: "total",
            message: format!(
                "sale total must be non-negative, got {}",
                sale.total.minor_units
            ),
        });
    }
    if sale.subtotal.minor_units < 0 {
        return Err(CoreError::Validation {
            field: "subtotal",
            message: format!(
                "sale subtotal must be non-negative, got {}",
                sale.subtotal.minor_units
            ),
        });
    }
    if sale.tax_total.minor_units < 0 {
        return Err(CoreError::Validation {
            field: "tax_total",
            message: format!(
                "sale tax total must be non-negative, got {}",
                sale.tax_total.minor_units
            ),
        });
    }
    // TENDER-NEGATIVE-01: the tender sign is checked by `validate_sale_charges`
    // below, which this function calls last and every settlement door calls
    // directly. It used to be checked here as well; two copies of one rule is how
    // the settlement doors drifted away from it in the first place.
    validate_sale_charges(sale)?;
    Ok(())
}

/// NEGATIVE-CHARGE-UNDERCHARGE-01: the surcharge fields are ADDED to the sale
/// total on the way in (`compute_sale_tax_for_location`: `total + tip + service`),
/// so a negative value is not a quirk — it is a discount the cashier never
/// granted, applied to the amount the customer is asked to pay. Measured
/// before this guard: a USD 10.00 cart with `tip_minor = -500` and
/// `service_charge_minor = -300` settled at a stored total of 200. Both fields
/// are non-negative by definition, and `discount_percent` is documented 0-100;
/// the range check keeps a wrapped or hand-edited percentage out of reporting.
///
/// Shared by every settlement door: the legacy deduction door and the
/// shortfall-resolution door insert the sale row directly and never pass
/// through `validate_sale_money`, so each calls this at its entry.
pub fn validate_sale_charges(sale: &Sale) -> Result<(), CoreError> {
    // MONEY-BOUNDS: sane upper ceiling on every amount a crafted sale can
    // carry in (IPC/sync/import). Sign checks alone accepted i64::MAX,
    // which then poisoned every aggregate that summed the row (SQL SUM
    // overflow, wrapped Rust folds). This function is the one choke point
    // every settlement door and `validate_sale_money` share, so the
    // ceiling is enforced here once rather than per door. Refusal, never
    // saturation: a clamped total is a wrong ledger row that looks right.
    let ceiling = foundation::money::MAX_MINOR_UNITS;
    let over = |field: &'static str, minor: i64| -> Result<(), CoreError> {
        if foundation::money::minor_within_ceiling(minor) {
            Ok(())
        } else {
            Err(CoreError::Validation {
                field,
                message: format!(
                    "{field} amount {minor} exceeds the maximum of {ceiling} minor units"
                ),
            })
        }
    };
    over("total", sale.total.minor_units)?;
    over("subtotal", sale.subtotal.minor_units)?;
    over("tax_total", sale.tax_total.minor_units)?;
    over("tip_minor", sale.tip_minor)?;
    over("service_charge_minor", sale.service_charge_minor)?;
    if let Some(tendered) = sale.tendered_minor {
        over("tendered_minor", tendered)?;
    }
    if let Some(base_total) = sale.base_total_minor {
        over("base_total_minor", base_total)?;
    }
    for line in &sale.lines {
        // A negative unit price under a positive line_total is not a
        // discount; only the +/- ceiling checked it, so the import door
        // stored it verbatim. Guarded here, where every door passes.
        let unit_price = line.unit_price.minor_units;
        if unit_price < 0 {
            return Err(CoreError::Validation {
                field: "unit_price",
                message: format!("unit price must be non-negative, got {unit_price}"),
            });
        }
        over("unit_price", unit_price)?;
        over("line_total", line.line_total.minor_units)?;
        over("tax_amount", line.tax_amount.minor_units)?;
    }
    if sale.tip_minor < 0 {
        return Err(CoreError::Validation {
            field: "tip_minor",
            message: format!("tip must be non-negative, got {}", sale.tip_minor),
        });
    }
    if sale.service_charge_minor < 0 {
        return Err(CoreError::Validation {
            field: "service_charge_minor",
            message: format!(
                "service charge must be non-negative, got {}",
                sale.service_charge_minor
            ),
        });
    }
    if !(0..=100).contains(&sale.discount_percent) {
        return Err(CoreError::Validation {
            field: "discount_percent",
            message: format!(
                "discount percent must be between 0 and 100, got {}",
                sale.discount_percent
            ),
        });
    }
    // TENDER-NEGATIVE-01: `validate_sale_money` has refused a negative tender
    // since it was written, but the two SETTLEMENT doors deliberately call only
    // this function (their own comments say so), and `sales.tendered_minor` has
    // no CHECK — so a negative tender was persisted verbatim and read back by the
    // receipt and the sale history as if it were an observation. The tender is a
    // charge-side quantity like tip and service, so its guard belongs here, where
    // every settlement door passes.
    if let Some(tendered) = sale.tendered_minor
        && tendered < 0
    {
        return Err(CoreError::Validation {
            field: "tendered_minor",
            message: format!("tendered amount must be non-negative, got {tendered}"),
        });
    }
    validate_tender_currency_metadata(sale)?;
    Ok(())
}

/// CUR-02 consistency gate for the tender-currency metadata.
///
/// `base_currency`, `base_total_minor` and `tender_rate_millionths` are
/// CALLER-SUPPLIED (the shells pass the UI's conversion result through), and
/// until 2026-12-23 a COMPLETE triple was written verbatim: a sale could record
/// a base total its own rate does not produce, and base-currency reporting reads
/// that column — the stored base amount is what month-end sums, so such a row is
/// a wrong number nobody can audit later.
///
/// Deliberately narrow, so it does not relitigate the documented stances next to
/// it: a triple that claims to be a conversion must BE one, to within ONE base
/// minor unit — the shells' last digit rounds differently and that is not a
/// defect — and the loyalty spend fallback still bounds whatever value reaches
/// it (`a_negative_client_base_total_cannot_reduce_lifetime_spend`).
///
/// TENDER-CONVERSION-PARTIAL-01: a PARTIAL triple is refused outright. It is not
/// "no conversion"; it is a conversion claim whose proof is missing, and the
/// loyalty award reads `base_total_minor` on its own
/// (`sales_lifecycle.rs`: `earn_total = base_total_minor when > 0`), so an
/// unproven base total mints redeemable points. The shipped payment screen
/// always sends all three, and the sync appliers never replay these columns, so
/// refusing changes no working path.
///
/// Exponents matter: minor units are per-currency, so a USD base (exp 2) and an
/// IDR sale (exp 0) differ by 10^2. `rate` is millionths of sale units per base
/// unit, so `base = sale * 10^(exp_base - exp_sale) * 1e6 / rate`.
pub fn validate_tender_currency_metadata(sale: &Sale) -> Result<(), CoreError> {
    let present = u8::from(sale.base_currency.is_some())
        + u8::from(sale.base_total_minor.is_some())
        + u8::from(sale.tender_rate_millionths.is_some());
    if present != 0 && present != 3 {
        return Err(CoreError::Validation {
            field: "tender_rate_millionths",
            message: "a base-currency conversion must carry all three of base_currency, \
                      base_total_minor and tender_rate_millionths"
                .into(),
        });
    }
    let (Some(base_currency), Some(base_total), Some(rate)) = (
        sale.base_currency.as_deref(),
        sale.base_total_minor,
        sale.tender_rate_millionths,
    ) else {
        return Ok(());
    };

    let base: crate::Currency = base_currency.parse().map_err(|e| CoreError::Validation {
        field: "base_currency",
        message: format!("not an ISO-4217 code: {e}"),
    })?;
    if rate <= 0 {
        return Err(CoreError::Validation {
            field: "tender_rate_millionths",
            message: format!("rate must be strictly positive, got {rate}"),
        });
    }

    // Scale by the exponent gap in i128: a 10^3 gap times a 1e6 rate times a
    // large total would overflow i64 long before it overflowed i128.
    let exponent_gap =
        i64::from(base.minor_unit_exponent()) - i64::from(sale.currency.minor_unit_exponent());
    let mut numerator = i128::from(sale.total.minor_units) * 1_000_000;
    if exponent_gap >= 0 {
        numerator *= 10_i128.pow(u32::try_from(exponent_gap).unwrap_or(0));
    } else {
        numerator /= 10_i128.pow(u32::try_from(-exponent_gap).unwrap_or(0));
    }
    let denominator = i128::from(rate);
    let expected = (numerator + denominator / 2) / denominator;
    let diff = (i128::from(base_total) - expected).abs();
    if diff > 1 {
        return Err(CoreError::Validation {
            field: "base_total_minor",
            message: format!(
                "base total {base_total} does not match sale total {} minor in {} at rate {rate} (expected {expected})",
                sale.total.minor_units, sale.currency
            ),
        });
    }
    Ok(())
}

/// Insert the sale row plus its line rows inside the caller's transaction
/// (shared by `create_sale` and `create_sale_in_tx`).
///
/// `tenant_id` is bound, not defaulted: `20260814_sales_tenant.sql` gave
/// `sales` a real tenant column, and a caller that resolved one — the
/// kasirmu-api sales routes, from the token's tenant claim — must not have it
/// flattened to `'default'` at the write, which is what the literal this
/// parameter replaced did.
fn insert_sale_with_lines(
    tx: &rusqlite::Transaction<'_>,
    sale: &Sale,
    cur_str: &str,
    status_str: &str,
    tenant_id: &str,
) -> Result<(), CoreError> {
    tx.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, tendered_minor,
                            discount_percent, discount_label, user_id, created_at, updated_at,
                            subtotal_minor, tax_total_minor, customer_id, version, tenant_id,
                            base_currency, base_total_minor, tender_rate_millionths,
                            tip_minor, service_charge_minor)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 1, ?16,
                 ?17, ?18, ?19, ?20, ?21)",
        params![
            sale.id, sale.total.minor_units, cur_str, sale.line_count,
            status_str, sale.payment_method, sale.tendered_minor,
            sale.discount_percent, sale.discount_label, sale.user_id,
            sale.created_at, sale.updated_at,
            sale.subtotal.minor_units, sale.tax_total.minor_units,
            sale.customer_id, tenant_id,
            sale.base_currency, sale.base_total_minor, sale.tender_rate_millionths,
            sale.tip_minor, sale.service_charge_minor,
        ],
    )?;

    for line in &sale.lines {
        insert_sale_line(tx, line, &sale.id, tenant_id)?;
    }
    Ok(())
}

/// Who originated a sale written through `create_sale_for_tenant`
/// (ADR-89 D3). Explicit at every call site: there is no default,
/// capturing or otherwise, so a new caller must decide whether it
/// is an originator seat or a suppressed legacy/import door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaleOrigin {
    /// The Local API door: an originator, captures `sale.completed`
    /// inside the insert transaction.
    Api,
    /// Legacy/import-shaped callers: capture nothing.
    Legacy,
}

// ── Sale CRUD ────────────────────────────────────────────────────

impl Store<'_> {
    fn row_to_sale_line(row: &rusqlite::Row) -> rusqlite::Result<SaleLine> {
        let currency = row_currency(row)?;
        Ok(SaleLine {
            id: row.get("id")?,
            sale_id: row.get("sale_id")?,
            sku: row.get("sku")?,
            qty: row.get("qty")?,
            unit_price: Money {
                minor_units: row.get("unit_minor")?,
                currency,
            },
            line_total: Money {
                minor_units: row.get("line_minor")?,
                currency,
            },
            line_position: row.get("line_position")?,
            tax_amount: Money {
                minor_units: row.get("tax_minor")?,
                currency,
            },
            tax_rate_id: row.get("tax_rate_id")?,
            tax_breakdown_json: row.get("tax_breakdown_json")?,
            serial_number: row.get("serial_number")?,
            course: row.get("course")?,
            modifiers_json: row.get("modifiers_json")?,
        })
    }

    /// Map one row of the standard 21-column sale projection onto a [`Sale`]
    /// header with `lines` left empty. Four read paths (the shared
    /// `list_sales_sql`, `list_sales_for_store`, `list_sales_for_customer`
    /// and `get_sale`) mapped this row identically; they now share this
    /// mapper. `list_sales_by_user` deliberately keeps its own strict
    /// variant (propagating rather than defaulting a NULL discount/version).
    fn row_to_sale_header(row: &rusqlite::Row) -> rusqlite::Result<Sale> {
        let status_str: String = row.get("status")?;
        let currency = row_currency(row)?;
        let status = SaleStatus::from_stored_str(&status_str).unwrap_or(SaleStatus::Pending);
        Ok(Sale {
            id: row.get("id")?,
            status,
            total: Money {
                minor_units: row.get("total_minor")?,
                currency,
            },
            line_count: row.get("line_count")?,
            currency,
            payment_method: row.get("payment_method")?,
            tendered_minor: row.get("tendered_minor")?,
            discount_percent: row
                .get::<_, Option<i64>>("discount_percent")
                .ok()
                .flatten()
                .unwrap_or(0),
            discount_label: row.get("discount_label")?,
            user_id: row.get("user_id")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            lines: Vec::new(),
            subtotal: Money {
                minor_units: row.get("subtotal_minor")?,
                currency,
            },
            tax_total: Money {
                minor_units: row.get("tax_total_minor")?,
                currency,
            },
            customer_id: row.get("customer_id")?,
            base_currency: row.get("base_currency")?,
            base_total_minor: row.get("base_total_minor")?,
            tender_rate_millionths: row.get("tender_rate_millionths")?,
            tip_minor: row.get("tip_minor")?,
            service_charge_minor: row.get("service_charge_minor")?,
            version: row.get("version")?,
        })
    }

    /// Persist a [`Sale`] (header + all line items) inside a single
    /// transaction, under the `'default'` tenant.
    ///
    /// The `'default'` door for a single-tenant store database, which is what
    /// `20260814_sales_tenant.sql` records as the column default's purpose:
    /// "a desktop store database is scoped to one tenant by construction". A
    /// lane that carries a distinct tenant — a token claim on the HTTP surface
    /// — must call [`Self::create_sale_for_tenant`] instead, or its tenant is
    /// flattened away here.
    ///
    /// SYNC OUTBOX - lane one, deliberately unwired. Three doors produce a
    /// `SaleCompleted`; two of them (`sales_checkout.rs:903`,
    /// `sales_lifecycle.rs:845`) now write the `complete_sale` outbox row inside
    /// the settlement transaction. This one cannot: the legacy `complete_sale`
    /// command completes a sale across THREE separate transactions - `create_sale`
    /// here, then `update_sale_status(Active)`, then
    /// `update_sale_status(Completed)` (apps/mobile-tauri/src/commands/pos.rs
    /// :978-982) - so no transaction spans completion and there is no commit
    /// point to hang the row on. Restructuring it is a different change with a
    /// different risk, on the deprecated path. It keeps relying on
    /// `SaleSyncEnqueuer`, which still enqueues whenever no pending row exists for
    /// the sale id - the two mechanisms are per-lane, not one stale and one
    /// live. What this lane keeps is exactly the window the wired lanes closed:
    /// a crash, or a handler error the bus swallows (event_bus.rs:259-281),
    /// between the status commit and the handler INSERT loses the sync row
    /// permanently and invisibly.
    pub fn create_sale(&self, sale: &Sale) -> Result<(), CoreError> {
        // ADR-89 D3: the legacy wrapper is suppressed, never capturing.
        self.create_sale_for_tenant(sale, "default", SaleOrigin::Legacy)
    }

    /// Persist a [`Sale`] (header + all line items) inside a single
    /// transaction, under `tenant_id`.
    ///
    /// The tenant is bound onto the sale header AND every `sale_lines` row, so
    /// the two columns agree and a tenant-filtered read of either sees the same
    /// set. `get_sale_for_tenant` / `update_sale_status_for_tenant` are the
    /// matching read-and-transition doors.
    ///
    /// MONEY-07: this legacy global-db door deserializes a Sale straight from
    /// import/CLI JSON (kasirmu-cli) — `CartLine::new`'s qty > 0 assert never runs.
    /// Reject the same negative money/qty class MONEY-06 guards on the
    /// `complete_sale`* entry points, or a hostile import writes negative
    /// ledger rows. Zero-total (free) sales with empty lines stay legal.
    pub fn create_sale_for_tenant(
        &self,
        sale: &Sale,
        tenant_id: &str,
        origin: SaleOrigin,
    ) -> Result<(), CoreError> {
        validate_sale_money(sale)?;

        let cur_str = std::str::from_utf8(&sale.currency.0).map_err(|e| CoreError::Validation {
            field: "currency",
            message: format!("invalid UTF-8 in currency bytes: {e}"),
        })?;
        let status_str = sale.status.as_stored_str();

        let tx = self.conn.unchecked_transaction()?;

        insert_sale_with_lines(&tx, sale, cur_str, status_str, tenant_id)?;

        // ADR-89 D3: only the API origin captures, inside this same
        // transaction after the insert, with the stored status. The
        // PG arm never reaches here (cloud capture is suppressed).
        if origin == SaleOrigin::Api {
            super::super::webhook_capture::capture_sale_completed_in_tx(&tx, sale, status_str)?;
        }

        tx.commit()?;
        Ok(())
    }

    /// Tx-aware variant of [`Self::create_sale`] for callers already inside
    /// a transaction (CLI `.kasirpkg` import — CLI-1 fix).
    ///
    /// The caller's transaction wraps the sale insert plus its line rows,
    /// so a multi-type import commits atomically and the pre-fix nested
    /// "cannot start a transaction within a transaction" failure is
    /// impossible.
    ///
    /// The `'default'`-tenant door for the same reason `create_sale` is: both
    /// of this method's callers (the CLI `.kasirpkg` import and the bridge
    /// offline import) write into a store database, which is one tenant by
    /// construction. There is no `_for_tenant` twin because no import lane
    /// carries a foreign claim — the HTTP surface does not reach this door.
    ///
    /// # Invariant
    ///
    /// `tx` must be an open transaction on the same connection this `Store`
    /// wraps. (`self` is not dereferenced — it exists so the method stays on
    /// the Store facade alongside `create_sale`.)
    pub fn create_sale_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        sale: &Sale,
    ) -> Result<(), CoreError> {
        validate_sale_money(sale)?;

        let cur_str = std::str::from_utf8(&sale.currency.0).map_err(|e| CoreError::Validation {
            field: "currency",
            message: format!("invalid UTF-8 in currency bytes: {e}"),
        })?;
        let status_str = sale.status.as_stored_str();

        insert_sale_with_lines(tx, sale, cur_str, status_str, "default")
    }

    /// List all sales ordered by creation date (most recent first), without line items.
    pub fn list_sales(&self) -> Result<Vec<Sale>, CoreError> {
        self.list_sales_sql("FROM sales ORDER BY created_at DESC")
    }

    /// List sales, optionally restricted to the last `days` days (C1.2 Free-tier
    /// sales-history cap).
    ///
    /// Returns the sales plus whether the cap was applied (`days.is_some()`), so
    /// the caller can surface an upgrade teaser when history was truncated.
    /// `created_at` is stored as RFC-3339 text, so the lexicographic comparison
    /// `created_at >= date('now', '-N days')` keeps every sale on/after that
    /// day's midnight.
    pub fn list_sales_with_history_cap(
        &self,
        days: Option<i64>,
    ) -> Result<(Vec<Sale>, bool), CoreError> {
        self.list_sales_with_history_cap_bounded(days, None, None)
    }

    /// List sales restricted to `days` history cap, bounded by optional `limit`
    /// and `offset` pushed down to SQLite (Phase 3 unbounded query protection).
    pub fn list_sales_with_history_cap_bounded(
        &self,
        days: Option<i64>,
        limit: Option<u64>,
        offset: Option<u64>,
    ) -> Result<(Vec<Sale>, bool), CoreError> {
        let mut clause = String::from("FROM sales");
        if let Some(d) = days {
            clause.push_str(&format!(" WHERE created_at >= date('now', '-{d} days')"));
        }
        // SALES-HISTORY-PAGE-ORDER-01: the same total-order tiebreak the
        // customer history uses; without it a bounded page over tied
        // timestamps is not a partition of the result set.
        clause.push_str(" ORDER BY created_at DESC, id DESC");
        if let Some(lim) = limit {
            // 1001 rather than 1000: callers clamp their own page size to
            // 1000 and request one extra row to learn whether a next page
            // exists. The cap still bounds the query; it just leaves that
            // one row of probe headroom.
            let clamped = lim.clamp(1, 1001);
            clause.push_str(&format!(" LIMIT {clamped}"));
        }
        if let Some(off) = offset {
            if limit.is_none() {
                // SQLite reads a negative LIMIT as "no limit"; OFFSET alone
                // still skips rows, which matches the other bounded lists.
                clause.push_str(" LIMIT -1");
            }
            clause.push_str(&format!(" OFFSET {off}"));
        }
        Ok((self.list_sales_sql(&clause)?, days.is_some()))
    }

    /// Shared sale-list query: the given `FROM …` clause is appended to the
    /// standard sale column projection.
    fn list_sales_sql(&self, from_clause: &str) -> Result<Vec<Sale>, CoreError> {
        let sql = format!(
            "SELECT id, total_minor, currency, line_count, status,
                    payment_method, tendered_minor, discount_percent, discount_label,
                    user_id, created_at, updated_at,
                    subtotal_minor, tax_total_minor, customer_id, version,
                    base_currency, base_total_minor, tender_rate_millionths,
                    tip_minor, service_charge_minor
             {from_clause}"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], Self::row_to_sale_header)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// List sales visible to one store (soft-scoping layer, migration
    /// 069/117), most recent first, without line items.
    ///
    /// A store sees the shared global sales (`store_id IS NULL`) plus its
    /// own tagged rows — never another store's rows. In the per-store
    /// database model every row is NULL, so this degenerates to the global
    /// list; it is the enforcement surface for shared/cloud databases
    /// where `store_id` is the soft-scoping column.
    pub fn list_sales_for_store(&self, store_id: &str) -> Result<Vec<Sale>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, total_minor, currency, line_count, status,
                    payment_method, tendered_minor, discount_percent, discount_label,
                    user_id, created_at, updated_at,
                    subtotal_minor, tax_total_minor, customer_id, version,
                    base_currency, base_total_minor, tender_rate_millionths,
                    tip_minor, service_charge_minor
             FROM sales
             WHERE store_id IS NULL OR store_id = ?1
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![store_id], Self::row_to_sale_header)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// List sales filtered by `user_id` (most recent first).
    ///
    /// Multi-terminal: when combined with the shifts table (which maps
    /// `user_id` + `terminal_id`), this enables terminal-grouped reporting.
    /// Example: SELECT `terminal_id`, `SUM(total_minor)` FROM sales JOIN shifts
    /// ON `sales.user_id` = `shifts.user_id` WHERE shifts.status = 'closed'
    /// GROUP BY `terminal_id`;
    pub fn list_sales_by_user(&self, user_id: &str) -> Result<Vec<Sale>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, total_minor, currency, line_count, status,
                    payment_method, tendered_minor, discount_percent, discount_label,
                    user_id, created_at, updated_at,
                    subtotal_minor, tax_total_minor, customer_id, version,
                    base_currency, base_total_minor, tender_rate_millionths,
                    tip_minor, service_charge_minor
             FROM sales
             WHERE user_id = ?1
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![user_id], |row| {
            let status_str: String = row.get("status")?;
            let currency = row_currency(row)?;
            let status = SaleStatus::from_stored_str(&status_str).unwrap_or(SaleStatus::Pending);
            Ok(Sale {
                id: row.get("id")?,
                status,
                total: Money {
                    minor_units: row.get("total_minor")?,
                    currency,
                },
                line_count: row.get("line_count")?,
                currency,
                payment_method: row.get("payment_method")?,
                tendered_minor: row.get("tendered_minor")?,
                discount_percent: row.get("discount_percent")?,
                discount_label: row.get("discount_label")?,
                user_id: row.get("user_id")?,
                created_at: row.get("created_at")?,
                updated_at: row.get("updated_at")?,
                subtotal: Money {
                    minor_units: row.get("subtotal_minor")?,
                    currency,
                },
                tax_total: Money {
                    minor_units: row.get("tax_total_minor")?,
                    currency,
                },
                customer_id: row.get("customer_id")?,
                base_currency: row.get("base_currency")?,
                base_total_minor: row.get("base_total_minor")?,
                tender_rate_millionths: row.get("tender_rate_millionths")?,
                tip_minor: row.get("tip_minor")?,
                service_charge_minor: row.get("service_charge_minor")?,
                version: row.get("version")?,
                lines: vec![],
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// List sales for one customer (most recent first), without line items.
    ///
    /// CUST-05: powers the customer history view. The result is bounded and
    /// sorted explicitly; the total count lets the caller paginate. Returns
    /// an empty vector (and total 0) when the customer has no sales yet.
    pub fn list_sales_for_customer(
        &self,
        customer_id: &str,
        limit: u64,
        offset: u64,
    ) -> Result<(Vec<Sale>, u64), CoreError> {
        let bounded = i64::try_from(limit.clamp(1, 100)).unwrap_or(i64::MAX);
        let offset = i64::try_from(offset).unwrap_or(i64::MAX);
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM sales WHERE customer_id = ?1",
            params![customer_id],
            |row| row.get(0),
        )?;

        let mut stmt = self.conn.prepare(
            "SELECT id, total_minor, currency, line_count, status,
                    payment_method, tendered_minor, discount_percent, discount_label,
                    user_id, created_at, updated_at,
                    subtotal_minor, tax_total_minor, customer_id, version,
                    base_currency, base_total_minor, tender_rate_millionths,
                    tip_minor, service_charge_minor
             FROM sales WHERE customer_id = ?1
             -- SALES-HISTORY-PAGE-ORDER-01: `created_at DESC` alone is not a
             -- total order. Bulk imports and seeded tenants write many sales in
             -- the same millisecond, and SQLite may then return the tied rows
             -- in any physical order, so a page boundary can hand back the same
             -- sale twice and never show another. `id DESC` is the tiebreak that
             -- makes the order total and every page stable.
             ORDER BY created_at DESC, id DESC LIMIT ?2 OFFSET ?3",
        )?;
        let rows = stmt.query_map(
            params![customer_id, bounded, offset],
            Self::row_to_sale_header,
        )?;
        let items = rows
            .map(|r| Ok(r?))
            .collect::<Result<Vec<_>, CoreError>>()?;
        Ok((items, u64::try_from(total).unwrap_or(0)))
    }

    /// Look up a single sale by id, including all line items.
    /// Read one sale under the `'default'` tenant.
    ///
    /// The door for a store database, which is one tenant by construction. A
    /// lane holding a token claim must call [`Self::get_sale_for_tenant`], or
    /// an id from any other tenant resolves here.
    pub fn get_sale(&self, id: &str) -> Result<Option<Sale>, CoreError> {
        self.get_sale_for_tenant("default", id)
    }

    /// Read one sale and its line items, scoped to one tenant.
    ///
    /// The SQLite twin of `crate::pg::get_sale`, which is why the parameter
    /// order matches it. The tenant predicate is on the header read AND the
    /// line read: the header's `tenant_id` is what decides whether the sale
    /// exists for this caller, and the line predicate is the same guarantee
    /// applied to the child rows, so a line written under another tenant cannot
    /// ride along on a header that happens to match. Both `sales` and
    /// `sale_lines` carry the column (`20260814_sales_tenant.sql`,
    /// `20260814_sale_lines_tenant.sql`), so the predicate is answered by the
    /// schema rather than by a join.
    pub fn get_sale_for_tenant(
        &self,
        tenant_id: &str,
        id: &str,
    ) -> Result<Option<Sale>, CoreError> {
        let mut sale_stmt = self.conn.prepare(
            "SELECT id, total_minor, currency, line_count, status,
                    payment_method, tendered_minor, discount_percent, discount_label,
                    user_id, created_at, updated_at,
                    subtotal_minor, tax_total_minor, customer_id, version,
                    base_currency, base_total_minor, tender_rate_millionths,
                    tip_minor, service_charge_minor
             FROM sales WHERE id = ?1 AND tenant_id = ?2",
        )?;

        let sale_result = sale_stmt.query_row(params![id, tenant_id], Self::row_to_sale_header);

        let mut sale = match sale_result {
            Ok(s) => s,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.into()),
        };

        let mut line_stmt = self.conn.prepare(
            "SELECT id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position,
                    tax_minor, tax_rate_id, tax_breakdown_json, serial_number, course,
                    modifiers_json
             FROM sale_lines WHERE sale_id = ?1 AND tenant_id = ?2 ORDER BY line_position",
        )?;
        let line_rows = line_stmt.query_map(params![id, tenant_id], Self::row_to_sale_line)?;
        for line in line_rows {
            sale.lines.push(line?);
        }

        Ok(Some(sale))
    }

    /// The F2 audit stamp for one sale: the `tax_estimate_note` column core
    /// writes when the cart's tax was computed against a non-fresh estimate
    /// (client claim + core-verified delta, F2-5's JSON shape).
    ///
    /// A dedicated read accessor rather than a field on [`Sale`]: widening the
    /// domain struct would force `tax_estimate_note: None,` into every `Sale`
    /// literal across the kds/reports/tables/multi-terminal/promotions test
    /// corpora and the modules-sales mirror (~45 sites, 9 files) for a value
    /// only the history surface consumes — the same trade C2 made for
    /// `legal_entity_id` vs the location-profile struct. `None` = unstamped
    /// (legacy row, or the tax was computed live): absence is the honest
    /// answer and must never read as a claim.
    pub fn sale_tax_estimate_note(&self, sale_id: &str) -> Result<Option<String>, CoreError> {
        // Two independent absences to flatten: the OUTER Option is row
        // existence (no sale with that id — .optional()), the INNER is the
        // NULL column (an unstamped sale — rusqlite's Option<String> get).
        let note: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT tax_estimate_note FROM sales WHERE id = ?1",
                params![sale_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?;
        Ok(note.flatten())
    }

    /// Read the frozen 22-char receipt hierarchy code for one sale.
    ///
    /// Mirrors [`Store::sale_tax_estimate_note`]: a dedicated narrow accessor
    /// rather than a field on [`Sale`], so the history surface (the only
    /// consumer) does not force `display_code: None` into every `Sale` literal
    /// across the kds/reports/tables/multi-terminal/promotions test corpora and
    /// the modules-sales mirror. `None` = the sale predates the code (legacy
    /// row, or no terminal was known at checkout) — absence is the honest
    /// answer and must never read as a claim. The code is frozen at issue
    /// (plan §4.5), so reprinting six months later shows what the receipt
    /// showed then.
    pub fn sale_display_code(&self, sale_id: &str) -> Result<Option<String>, CoreError> {
        // Same two-absence flatten as sale_tax_estimate_note: OUTER = no such
        // sale row (.optional()), INNER = NULL display_code column.
        let code: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT display_code FROM sales WHERE id = ?1",
                params![sale_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?;
        Ok(code.flatten())
    }

    /// Batch read of [`Store::sale_display_code`] for a list of sale ids in a
    /// single statement. Returns `(id, display_code)` pairs only for rows that
    /// exist; a missing id simply yields no pair, so callers zip by id and
    /// fall back to `None` for any id absent from the result.
    pub fn sale_display_codes(
        &self,
        ids: &[String],
    ) -> Result<Vec<(String, Option<String>)>, CoreError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders: Vec<&str> = vec!["?"; ids.len()];
        let sql = format!(
            "SELECT id, display_code FROM sales WHERE id IN ({})",
            placeholders.join(",")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?;
        let mut out: Vec<(String, Option<String>)> = Vec::with_capacity(ids.len());
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Update the status of a sale, validating the state machine transition.
    ///
    /// C18 (P1.1): the write is a **compare-and-set**. The status is read
    /// first, the transition is validated against what was read, and the
    /// `UPDATE` then carries `AND status = ?observed` — so the write lands
    /// only if the row still holds the status this call decided against.
    ///
    /// The previous shape read the status and then issued an *unconditional*
    /// `UPDATE … WHERE id = ?` in autocommit, so a transition that landed in
    /// that window was silently overwritten — and the `rows == 0` conflict
    /// branch below was therefore unreachable for a status race, the one
    /// thing it existed to catch. The predicate is what makes that branch
    /// mean what it says; this is the `void_sale` shape
    /// (`sales_lifecycle.rs`), applied where the tablet's `complete_sale`
    /// lane reaches it (`create_sale` + two transitions).
    ///
    /// Why the read stays outside the transaction: it has to observe the
    /// status *before* a concurrent writer commits, or there is no race left
    /// to detect. A read taken inside the write transaction observes the
    /// already-serialized value instead — the predicate then always matches
    /// and a moved row surfaces as a `Validation` (invalid transition) or,
    /// under WAL, as `DatabaseBusy` when the deferred transaction loses the
    /// upgrade. Both were measured against
    /// `a_transition_that_lost_the_race_reports_the_conflict`; neither is
    /// the conflict. The transaction below is the file's own invariant
    /// ("all writes run in explicit transactions"), which the autocommit
    /// `execute` this replaces was violating.
    ///
    /// This is the `'default'`-tenant door. A lane holding a token claim must
    /// call [`Self::update_sale_status_for_tenant`], or the id it passes
    /// resolves against another tenant's row: the CAS below carries no tenant
    /// predicate of its own, so the door that omits it is the door that
    /// authorises the cross-tenant write.
    pub fn update_sale_status(&self, id: &str, to: SaleStatus) -> Result<Sale, CoreError> {
        self.update_sale_status_for_tenant("default", id, to)
    }

    /// Transition a sale's status, scoped to one tenant.
    ///
    /// The SQLite twin of `crate::pg::update_sale_status`, which is why the
    /// parameter order matches it. Everything the sibling above documents
    /// about the compare-and-set holds unchanged; what is added is the tenant
    /// predicate in both statements:
    ///
    /// - the **read** `WHERE id = ?2 AND tenant_id = ?1` decides whether the
    ///   sale exists *for this tenant*, so an id belonging to another tenant
    ///   answers `NotFound` rather than transitioning that row;
    /// - the **CAS** carries the same predicate, so the row another instance
    ///   moves and the row another tenant owns are both refused;
    /// - the final read goes through `get_sale_for_tenant`, so the returned
    ///   sale cannot be the other tenant's row.
    pub fn update_sale_status_for_tenant(
        &self,
        tenant_id: &str,
        id: &str,
        to: SaleStatus,
    ) -> Result<Sale, CoreError> {
        let current_str = match self.conn.query_row(
            "SELECT status FROM sales WHERE id = ?2 AND tenant_id = ?1",
            params![tenant_id, id],
            |row| row.get::<_, String>(0),
        ) {
            Ok(s) => s,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                return Err(CoreError::NotFound {
                    entity: "sale",
                    id: id.to_owned(),
                });
            }
            Err(e) => return Err(e.into()),
        };

        let current =
            SaleStatus::from_stored_str(&current_str).ok_or_else(|| CoreError::Validation {
                field: "status",
                message: format!("invalid stored status: {current_str}"),
            })?;

        if !SaleStatus::can_transition_to(current, to) {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "cannot transition from {} to {}",
                    current.as_stored_str(),
                    to.as_stored_str()
                ),
            });
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let status_str = to.as_stored_str();

        // One explicit transaction for the write, per this file's invariant.
        // The CAS is what closes the race: `status = ?4` is evaluated at
        // write time, so a row another transition moved between the read
        // above and this statement matches zero rows and is reported as a
        // conflict instead of being silently overwritten. `tenant_id = ?5` is
        // the same guarantee against another tenant's row.
        let tx = self.conn.unchecked_transaction()?;
        let rows = tx.execute(
            "UPDATE sales SET status = ?1, updated_at = ?2, version = version + 1
             WHERE id = ?3 AND status = ?4 AND tenant_id = ?5",
            params![status_str, now, id, current_str, tenant_id],
        )?;
        if rows == 0 {
            tx.rollback()?;
            return Err(CoreError::Conflict {
                entity: "sale",
                field: "version",
            });
        }
        tx.commit()?;

        self.get_sale_for_tenant(tenant_id, id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "sale",
                id: id.to_owned(),
            })
    }
}

#[cfg(test)]
#[path = "sales_crud_tests.rs"]
mod tests;
