/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B2: sales deep read; CLI-1 support 25-07-26: new tx-aware create_sale_in_tx + shared validate_sale_money/insert_sale_with_lines helpers); COR-7 re-audited 31-08-26 by docs-auditor (idempotency_key now persisted on both sale paths)
crate: kasirmu-core | status: SAFE | lint: CLEAN
// findings: money paths exemplary (MONEY-01..04 + TAX-02..06 in-line, checked arithmetic at every IPC boundary, explicit rounding modes, TAX-06 exclusive-total correction); COR-7 RESOLVED (re-audited 31-08-26, corrected 31-08-26): persisting the idempotency_key column was never the fix — the column existed and was already written on both sale paths (sales_checkout.rs:466/478, sales_lifecycle.rs:463/475); the bug was that nothing populated it and nothing read it back, so a retried checkout inserted a second full payment set. What actually closed it: the desktop command layer derives one key per split as {attempt_id}:{n} from a mount-scoped attempt id (apps/desktop-tauri/src/commands/pos.rs, stamp_attempt_split_keys), and Store::find_sale_by_idempotency_key (db/payments.rs) resolves an attempt key back to its sale so a replay returns the original receipt instead of tripping UNIQUE idx_payments_idempotency_key. The per-split index is load-bearing — a shared key would make one multi-tender sale collide with itself (pinned by complete_sale_deduction_persists_every_split_keyed_to_one_attempt); COR-8 CLOSED 26-09-26 — and the original finding described code that no longer exists, so the closing note corrects it: the complaint was that void_sale 'increments version and guards status="pending" ... a state guard not the version CAS its comment claims, and the execute() row count is discarded so voiding an already-voided or completed sale returns Ok'. In sales_lifecycle.rs:847-858 the predicate is now `WHERE id = ?2 AND status = "active"` (the sale's own live state, matching the pre-check) and `rows == 0` rolls the transaction back and returns `Conflict { entity: "sale", field: "version" }` — the row count is checked, not discarded. The status='pending' guards the finding quoted belong to void_pending_sale and the stale-reap path, not to void_sale. What was ACTUALLY missing was a test: the branch was unreachable from the existing refusal test, which trips the out-of-transaction pre-check and reports `Validation { field: "status" }` instead. Now pinned by `void_sale_race_reports_the_conflict_rather_than_overwriting_a_completed_sale`, a two-connection race that fails if the `AND status = "active"` predicate is dropped; COR-9 CLOSED: receipt-barcode lookup surfaces DB errors via .optional()?; COR-10 INFO: PartialStockResult travels inside Validation.message JSON (documented tradeoff)
// next: none | perf: batch SKU lookup avoids N+1; popularity recompute outside tx
*/
//! Sale domain core — shared DTOs, cross-part helpers, small query APIs.
//!
//! F-011 split: the big impl-Store groups moved to sibling part files
//! (`sales_checkout`, `sales_lifecycle`, `sales_crud`, `sales_tax`),
//! declared as child modules below so the crate public API and every
//! downstream path are unchanged. This parent keeps
//! the shared types (`CartLineTaxInput`, `CartTaxResult`, export and
//! held-cart rows), the cross-part helpers (`insert_sale_line`,
//! `validate_payment_splits_cover_total`, `compute_line_tax`), and the
//! export / held-cart / receipt-barcode queries.
//!
//! Invariant: monetary math is i64 minor units with checked arithmetic;
//! every DB write runs inside an explicit rusqlite transaction.

use rusqlite::{OptionalExtension, params};

use crate::error::CoreError;
use crate::money::Currency;
use crate::tax_rate::RoundingMode;
use crate::{Money, Sale, SaleLine};

use super::Store;

// F-011 split: cohesive impl-Store groups moved to sibling part files;
// child-module wiring below keeps every downstream path unchanged. The
// parts hold inherent `impl Store` blocks + private fns, so no `pub use`
// re-exports are needed or wanted (globs would resolve to zero items and
// trip unused-import warnings).
#[path = "sales_checkout.rs"]
mod sales_checkout;

#[path = "sales_crud.rs"]
mod sales_crud;
pub use sales_crud::validate_sale_charges;

#[path = "sales_lifecycle.rs"]
mod sales_lifecycle;

#[path = "sales_tax.rs"]
mod sales_tax;

/// Input for cart-level tax computation (used by IPC command).
#[derive(Debug, Clone, serde::Deserialize, specta::Type)]
pub struct CartLineTaxInput {
    /// Product SKU for rate lookup.
    pub sku: String,
    /// Quantity in this line.
    pub qty: i64,
    /// Unit price in minor units.
    pub unit_price_minor: i64,
}

/// Result of cart-level tax computation, including whether any EXCLUSIVE
/// rate applied. The frontend must add `tax_minor` to the payable total
/// ONLY when `has_exclusive` is true — inclusive tax is already embedded
/// in the displayed price, so adding it again would double-charge.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CartTaxResult {
    /// Total tax across all lines/rates, in minor units.
    pub tax_minor: i64,
    /// True when at least one applied rate is exclusive (tax added on top
    /// of the price). When false, all rates were inclusive or none applied.
    pub has_exclusive: bool,
}

// ── Export types ─────────────────────────────────────────────────────

/// Row returned by [`Store::export_daily_summary`].
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct DailySummaryRow {
    /// Sale unique identifier.
    pub sale_id: String,
    /// Total sale amount in minor units (e.g. cents).
    pub total_minor: i64,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Number of line items in the sale.
    pub line_count: i64,
    /// Sale status (e.g. "active", "completed", "voided").
    pub status: String,
    /// RFC-3339 timestamp of when the sale was created.
    pub created_at: String,
}

/// One product's aggregated margin over an inclusive store-local date window.
///
/// A row is per `(sku, currency)`: a store that took two currencies sells under
/// two rows rather than summing unlike money. `cost_minor` uses the per-line
/// checkout snapshot first (migration 135), then the product's current cost,
/// then 0 — the same fallback the per-sale margin report documents.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProductMarginRow {
    /// Product SKU at time of sale.
    pub sku: String,
    /// Product display name (the sale-line snapshot first, then the current name).
    pub name: String,
    /// ISO-4217 currency code of the sales in this row.
    pub currency: String,
    /// Units sold in the window.
    pub qty: i64,
    /// Revenue in minor units (`sale_lines.line_minor`, discounts already applied).
    pub revenue_minor: i64,
    /// Cost of goods in minor units (`unit_cost × qty`).
    pub cost_minor: i64,
    /// Revenue minus cost; negative when the product sold below cost.
    pub margin_minor: i64,
    /// `margin / revenue × 100`; 0.0 when revenue is zero.
    pub margin_percent: f64,
}

/// Row returned by [`Store::export_sales_by_hour`].
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct SalesByHourRow {
    /// Hour of day (0–23).
    pub hour: i64,
    /// ISO-4217 code these takings are denominated in.
    ///
    /// HOURLY-EXPORT-MIXED-CURRENCY-01: `sales.currency` is per sale, so one hour
    /// can hold two denominations. Rows are one per `(hour, currency)`; a consumer
    /// that sums across them is adding rupiah to dollars (REP-06).
    pub currency: String,
    /// Total value of all sales in this hour AND currency, in minor units.
    pub total_minor: i64,
    /// Number of sales transacted in this hour AND currency.
    pub sale_count: i64,
}

/// One completed-sale aggregation, bucketed by payment method and currency.
///
/// The EOD sheet's body (C5): every figure the sheet reports is derived from
/// this one query, so the body cannot describe a different day than the
/// header it is printed under.
#[derive(Debug, Clone, serde::Serialize)]
pub struct EodBreakdownRow {
    /// Payment method key, or `other` when the sale carries none.
    pub payment_method: String,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Number of completed sales paid this way.
    pub sale_count: i64,
    /// Sum of those sales' totals in minor units.
    pub total_minor: i64,
    /// How many of them applied a discount.
    pub discount_count: i64,
    /// Sum of those discounted sales' totals in minor units.
    pub discount_total_minor: i64,
}

/// Voided sales for one store-local business day.
#[derive(Debug, Clone, serde::Serialize)]
pub struct EodVoidRow {
    /// ISO-4217 currency of the voided sales in this row.
    ///
    /// Voids are grouped by currency for the same reason completed sales are:
    /// a voided USD sale and a voided IDR sale cannot be added, so the sheet
    /// picks the currency's own line instead of a cross-currency sum
    /// (EOD-MIXED-CURRENCY-SUM-01 family).
    pub currency: String,
    /// Number of voided sales in this currency.
    pub void_count: i64,
    /// Sum of their totals in minor units — a void keeps `total_minor`.
    pub void_total_minor: i64,
}

/// One receivable (piutang) collection aggregation for one store-local business day.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EodReceivableCollectionRow {
    /// Tender method used for the repayment ('cash', 'card', 'bank_transfer', etc.).
    pub method: String,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Number of receivable payments collected this way today.
    pub collection_count: i64,
    /// Sum of repayment amounts in minor units.
    pub total_minor: i64,
}

/// Summary row for a held (parked) cart.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct HeldCartRow {
    /// Held cart unique identifier.
    pub id: String,
    /// User-assigned label for the cart.
    pub label: String,
    /// Number of line items in the cart.
    pub item_count: i64,
    /// Cart total in minor units.
    pub total_minor: i64,
    /// ISO-4217 currency code.
    pub currency: String,
    /// RFC-3339 timestamp of when the cart was parked.
    pub created_at: String,
    /// Type of cart: 'hold' or 'open_bill'.
    pub bill_type: String,
    /// Customer name (set when bill_type = 'open_bill').
    pub customer_name: Option<String>,
}

/// Full held cart data including the JSON cart_data blob.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct HeldCartFull {
    /// Held cart unique identifier.
    pub id: String,
    /// User-assigned label for the cart.
    pub label: String,
    /// JSON-encoded cart state (line items, discounts, etc.).
    pub cart_data: String,
    /// Number of line items in the cart.
    pub item_count: i64,
    /// Cart total in minor units.
    pub total_minor: i64,
    /// ISO-4217 currency code.
    pub currency: String,
    /// RFC-3339 timestamp of when the cart was parked.
    pub created_at: String,
    /// Type of cart: 'hold' or 'open_bill'.
    pub bill_type: String,
    /// Customer name (set when bill_type = 'open_bill').
    pub customer_name: Option<String>,
    /// ADR-19 §6.3: deduction location UUID locked at cart-start time.
    /// `None` for pre-095 held carts or legacy single-location deployments.
    pub deduction_location_id: Option<String>,
}

// ── Sale Deduction (ADR-19) ────────────────────────────────────────

/// MONEY-04: payment splits must cover the recorded sale total before a
/// sale may be persisted.
///
/// Over-tender is allowed (the difference becomes change back to the
/// customer); under-payment is rejected so a hostile IPC caller (or a buggy
/// front-end) cannot complete a sale for less than the ledger total. A
/// negative split is never legitimate and is rejected even when the sum
/// happens to cover the total. Summing uses checked arithmetic so a huge
/// split list cannot overflow past the total.
/// Insert one sale line with the HPP cost snapshot (ADR #36 reporting)
/// and the product-identity snapshot (REP-05).
///
/// The product's cost is frozen at write time so historical margins never
/// change when `products.cost_minor` is edited later. The product id, name
/// and category are frozen too, so renaming a product, moving it between
/// categories, or reusing a deleted product's sku cannot relabel historical
/// revenue in reports. NULL snapshots (missing product, or rows written
/// before the snapshot migration) fall back to the products join via
/// COALESCE in the reporting layer.
/// Insert one `sale_lines` row, carrying the tenant of the sale it belongs to.
///
/// The tenant is a parameter rather than the column default because
/// `20260814_sale_lines_tenant.sql` denormalized it onto the child table for
/// exactly the reason `20260910_memo_child_tenant_id.sql` records repo-wide:
/// isolation that rests on every read joining back to the parent is not
/// isolation. A line row written with the header's tenant keeps the two
/// columns agreeing, which is the only state a tenant-filtered line read (and
/// the PG generator's tenant-coverage tracker, which keys on the column's
/// presence) can be reasoned about.
fn insert_sale_line(
    tx: &rusqlite::Transaction<'_>,
    line: &SaleLine,
    tenant_id: &str,
) -> Result<(), CoreError> {
    let unit_cur =
        std::str::from_utf8(&line.unit_price.currency.0).map_err(|e| CoreError::Validation {
            field: "currency",
            message: format!("invalid UTF-8 in currency bytes: {e}"),
        })?;
    // `products.cost_minor` is `NOT NULL DEFAULT 0` — 0 means "cost not
    // set". Normalize it to NULL so an unset snapshot can never shadow a
    // later-set product cost in the reporting COALESCE fallback.
    // Tenant-scoped, like the PG writer (`crates/kasirmu-api/src/pg/sales.rs`):
    // `UNIQUE (tenant_id, sku)` lets two tenants hold the same SKU in one file,
    // and a sku-only lookup froze whichever row the planner returned first — no
    // ORDER BY, so the wrong tenant's cost could be snapshotted for good. The
    // ordering keeps a file written before tenancy working (a same-tenant row
    // always wins; a legacy file with only a foreign-tenant row still resolves
    // rather than losing its cost) while making the choice deterministic.
    let (cost_minor, product_id, product_name, category_id) = match tx.query_row(
        "SELECT cost_minor, id, name, category_id FROM products \
          WHERE sku = ?1 \
          ORDER BY (tenant_id = ?2) DESC, id \
          LIMIT 1",
        params![line.sku, tenant_id],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        },
    ) {
        Ok((c, pid, pname, cid)) => (if c > 0 { Some(c) } else { None }, pid, pname, cid),
        Err(rusqlite::Error::QueryReturnedNoRows) => (None, None, None, None),
        Err(e) => return Err(CoreError::Db(e)),
    };
    // Q5: If dish cost_minor is unset, compute and snapshot BOM ingredient cost
    // from product_recipes to freeze historical profit margins.
    let cost_minor = if let Some(c) = cost_minor {
        Some(c)
    } else if let Some(ref pid) = product_id {
        // COR-25 residue: an aggregate always returns exactly one row, so
        // `.unwrap_or(0)` here did not absorb "no recipe" -- it turned every
        // read failure into a zero BOM cost, and the caller then snapshotted
        // `cost_minor = NULL` onto the line. COGS read that as zero and the
        // reported profit for the line was inflated permanently. Propagate.
        let bom_cost: i64 = tx.query_row(
            "SELECT COALESCE(SUM(pr.quantity_required * p.cost_minor), 0) \
             FROM product_recipes pr \
             JOIN products p ON p.id = pr.ingredient_product_id \
             WHERE pr.parent_product_id = ?1",
            params![pid],
            |row| row.get(0),
        )?;
        if bom_cost > 0 { Some(bom_cost) } else { None }
    } else {
        None
    };
    tx.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position,
                                 tax_minor, tax_rate_id, tax_breakdown_json,
                                 serial_number, course, modifiers_json, cost_minor,
                                 product_id, product_name, category_id, tenant_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
        params![
            line.id,
            line.sale_id,
            line.sku,
            line.qty,
            line.unit_price.minor_units,
            line.line_total.minor_units,
            unit_cur,
            line.line_position,
            line.tax_amount.minor_units,
            line.tax_rate_id,
            line.tax_breakdown_json,
            line.serial_number,
            line.course,
            line.modifiers_json,
            cost_minor,
            product_id,
            product_name,
            category_id,
            tenant_id,
        ],
    )?;
    Ok(())
}

fn validate_payment_splits_cover_total(
    splits: &[crate::PaymentSplitArg],
    total_minor: i64,
) -> Result<(), CoreError> {
    let mut sum: i64 = 0;
    // PAYMENT-SPLIT-NON-CASH-OVERAGE-01: how much of the tender is CASH, because that is
    // the only leg whose overage is legitimate — the change handed back. Every other
    // tender that exceeds the bill is money taken twice: nothing in this schema records
    // a refund of the difference, so the shift close counts it as takings and the
    // cashier's drawer reads short by the overage.
    let mut cash: i64 = 0;
    for split in splits {
        if split.amount_minor < 0 {
            return Err(CoreError::Validation {
                field: "payments",
                message: format!(
                    "payment split amount must be non-negative, got {}",
                    split.amount_minor
                ),
            });
        }
        // MONEY-BOUNDS: one tender leg above the ceiling is a crafted
        // amount, not a payment (see foundation::money::MAX_MINOR_UNITS).
        if !foundation::money::minor_within_ceiling(split.amount_minor) {
            return Err(CoreError::Validation {
                field: "payments",
                message: format!(
                    "payment split amount {} exceeds the maximum of {} minor units",
                    split.amount_minor,
                    foundation::money::MAX_MINOR_UNITS
                ),
            });
        }
        sum = sum
            .checked_add(split.amount_minor)
            .ok_or_else(|| CoreError::Validation {
                field: "payments",
                message: "payment split total overflow".into(),
            })?;
        if split.method.trim().eq_ignore_ascii_case("cash") {
            cash = cash
                .checked_add(split.amount_minor)
                .ok_or_else(|| CoreError::Validation {
                    field: "payments",
                    message: "payment split total overflow".into(),
                })?;
        }
    }
    if sum < total_minor {
        return Err(CoreError::Validation {
            field: "payments",
            message: format!("payment splits ({sum}) do not cover the sale total ({total_minor})"),
        });
    }
    let excess = sum - total_minor;
    if excess > cash {
        return Err(CoreError::Validation {
            field: "payments",
            message: format!(
                "non-cash tenders exceed the sale total by {} minor units; only cash change may exceed the bill",
                excess - cash
            ),
        });
    }
    Ok(())
}

// ── Export / Report queries ─────────────────────────────────────────

impl Store<'_> {
    /// Query today's completed sales, ordered chronologically.
    ///
    /// "Today" is the store's business day (REP-03): both sides of the
    /// comparison use the store's UTC offset, so a UTC+7 store's day ends
    /// at 23:00Z, not midnightZ.
    ///
    /// C5: `status = 'completed'` is the whole point of this query — its
    /// callers sum and count the rows as revenue, and a pending (still open)
    /// or voided (cancelled, and `void_sale` never clears `total_minor`)
    /// row is not revenue. Every sibling report filters the same way
    /// (`reports::sales_summary`, `reports::revenue`, `shifts`), so this
    /// predicate is what makes the EOD header agree with the payment
    /// breakdown printed under it. Voided money is reported separately, by
    /// `void_sale` + `reports::sales_summary::voided_sales_summary`.
    pub fn export_daily_summary(&self) -> Result<Vec<DailySummaryRow>, CoreError> {
        let tz = self.tz_modifier();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, total_minor, currency, line_count, status, created_at
             FROM sales
             WHERE status = 'completed' AND DATE(created_at, '{tz}') = DATE('now', '{tz}')
             ORDER BY created_at"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(DailySummaryRow {
                sale_id: row.get("id")?,
                total_minor: row.get("total_minor")?,
                currency: row.get("currency")?,
                line_count: row.get("line_count")?,
                status: row.get("status")?,
                created_at: row.get("created_at")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Query sales volume grouped by hour of day (for the store's today,
    /// REP-03 — hours are store-local).
    ///
    /// C5 applies here too, and the omission was a real disagreement on the
    /// printed page: `export_daily_summary` above filters `status = 'completed'`
    /// so the EOD header counts only real takings, while this query fed the
    /// HOURLY BREAKDOWN bars from an unfiltered SUM — and `void_sale` leaves
    /// `total_minor` intact, so a cancelled sale was reported as revenue in the
    /// bars while the total printed directly above them excluded it (measured:
    /// one completed + one voided + one pending sale all in the same hour gave
    /// `sale_count` 3, `total_minor` 3450 against a header of 1150).
    ///
    /// One row per `(hour, currency)` (HOURLY-EXPORT-MIXED-CURRENCY-01): the
    /// sales table stores a currency per sale, so an hour that took two
    /// denominations produces two rows rather than one mixed sum. Counts are
    /// per row, i.e. the orders paid in that currency during that hour.
    pub fn export_sales_by_hour(&self) -> Result<Vec<SalesByHourRow>, CoreError> {
        let tz = self.tz_modifier();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT CAST(strftime('%H', created_at, '{tz}') AS INTEGER) AS hour,
                    currency,
                    SUM(total_minor) AS total_minor, COUNT(*) AS sale_count
             FROM sales
             WHERE status = 'completed'
               AND DATE(created_at, '{tz}') = DATE('now', '{tz}')
             GROUP BY hour, currency ORDER BY hour, currency",
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(SalesByHourRow {
                hour: row.get("hour")?,
                currency: row.get("currency")?,
                total_minor: row.get("total_minor")?,
                sale_count: row.get("sale_count")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Completed-sale rows for an inclusive store-local date window.
    ///
    /// Same shape and `status = 'completed'` filter as
    /// [`Self::export_daily_summary`], but bounded by `from`/`to` (inclusive
    /// `YYYY-MM-DD`), so an operator can re-export a past period instead of
    /// only today. The dates are interpreted in the store's timezone exactly
    /// like the today-only query; the caller validates the shape (the CLI
    /// parses them with chrono first).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the query or row mapping fails.
    pub fn export_daily_summary_between(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<DailySummaryRow>, CoreError> {
        let tz = self.tz_modifier();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, total_minor, currency, line_count, status, created_at
             FROM sales
             WHERE status = 'completed'
               AND DATE(created_at, '{tz}') BETWEEN DATE(?1, '{tz}') AND DATE(?2, '{tz}')
             ORDER BY created_at"
        ))?;
        let rows = stmt.query_map(rusqlite::params![from, to], |row| {
            Ok(DailySummaryRow {
                sale_id: row.get("id")?,
                total_minor: row.get("total_minor")?,
                currency: row.get("currency")?,
                line_count: row.get("line_count")?,
                status: row.get("status")?,
                created_at: row.get("created_at")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Hourly completed-sale buckets for an inclusive store-local date window.
    ///
    /// The bounded sibling of [`Self::export_sales_by_hour`], keeping its
    /// `status = 'completed'` filter and one-row-per-`(hour, currency)`
    /// contract; only the day restriction changes from "today" to the given
    /// inclusive window.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the query or row mapping fails.
    pub fn export_sales_by_hour_between(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<SalesByHourRow>, CoreError> {
        let tz = self.tz_modifier();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT CAST(strftime('%H', created_at, '{tz}') AS INTEGER) AS hour,
                    currency,
                    SUM(total_minor) AS total_minor, COUNT(*) AS sale_count
             FROM sales
             WHERE status = 'completed'
               AND DATE(created_at, '{tz}') BETWEEN DATE(?1, '{tz}') AND DATE(?2, '{tz}')
             GROUP BY hour, currency ORDER BY hour, currency"
        ))?;
        let rows = stmt.query_map(rusqlite::params![from, to], |row| {
            Ok(SalesByHourRow {
                hour: row.get("hour")?,
                currency: row.get("currency")?,
                total_minor: row.get("total_minor")?,
                sale_count: row.get("sale_count")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Aggregated per-product margin for the inclusive store-local window.
    ///
    /// The window is the same store-local day definition as
    /// [`Self::export_daily_summary_between`] (REP-03), so a margin report and
    /// the EOD sheet for the same dates describe the same completed sales.
    /// Grouping by `(sku, currency)` keeps mixed-currency stores from adding
    /// unlike money; `ORDER BY margin_minor DESC` puts the most profitable
    /// product first, with the SKU as a stable tie-break.
    pub fn product_margins_between(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<ProductMarginRow>, CoreError> {
        let tz = self.tz_modifier();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT sl.sku,
                    COALESCE(MAX(sl.product_name), MAX(p.name), sl.sku) AS name,
                    s.currency,
                    SUM(sl.qty) AS qty,
                    SUM(sl.line_minor) AS revenue_minor,
                    SUM(COALESCE(sl.cost_minor, p.cost_minor, 0) * sl.qty) AS cost_minor,
                    SUM(sl.line_minor - COALESCE(sl.cost_minor, p.cost_minor, 0) * sl.qty)
                        AS margin_minor,
                    CASE WHEN SUM(sl.line_minor) = 0 THEN 0.0
                         ELSE SUM(sl.line_minor - COALESCE(sl.cost_minor, p.cost_minor, 0) * sl.qty)
                              * 100.0 / SUM(sl.line_minor)
                    END AS margin_percent
             FROM sale_lines sl
             JOIN sales s ON s.id = sl.sale_id
             LEFT JOIN products p
                    ON p.id = COALESCE(
                        sl.product_id,
                        (SELECT p2.id FROM products p2 WHERE p2.sku = sl.sku ORDER BY p2.id LIMIT 1))
             WHERE s.status = 'completed'
               AND DATE(s.created_at, '{tz}') BETWEEN DATE(?1, '{tz}') AND DATE(?2, '{tz}')
             GROUP BY sl.sku, s.currency
             ORDER BY margin_minor DESC, sl.sku"
        ))?;
        let rows = stmt.query_map(rusqlite::params![from, to], |row| {
            let revenue_minor: i64 = row.get("revenue_minor")?;
            let margin_minor: i64 = row.get("margin_minor")?;
            // Derived in SQL, not here: the percentage is a ratio of two i64
            // minor-unit sums, and computing it in Rust needs an `as f64` cast
            // per operand (`clippy::cast_precision_loss`, which this crate keeps
            // ratcheted). SQLite's REAL arithmetic does the same division at the
            // display edge and the money columns stay integer on both sides.
            let margin_percent: f64 = row.get("margin_percent")?;
            Ok(ProductMarginRow {
                sku: row.get("sku")?,
                name: row.get("name")?,
                currency: row.get("currency")?,
                qty: row.get("qty")?,
                revenue_minor,
                cost_minor: row.get("cost_minor")?,
                margin_minor,
                margin_percent,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Today's completed-sale aggregation, bucketed by payment method and
    /// currency — the money breakdown printed under an EOD header.
    ///
    /// C5: this is the sibling of [`Self::export_daily_summary`] and uses the
    /// SAME day definition (REP-03 store-local date, completed sales only),
    /// so the header and the body of one EOD sheet cannot describe two
    /// different days. Before this existed the bridge built its body from
    /// bare `date(created_at) = date('now')` clauses, which is the UTC day
    /// even for a +07:00 store.
    ///
    /// `discount_count` / `discount_total_minor` count the subset of the
    /// same completed sales that applied a discount, so the sheet's discount
    /// line is a slice of `total_minor` rather than a fourth number from a
    /// fourth query.
    pub fn export_eod_breakdown(&self) -> Result<Vec<EodBreakdownRow>, CoreError> {
        let tz = self.tz_modifier();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT COALESCE(payment_method, 'other') AS payment_method,
                    currency,
                    COUNT(*) AS sale_count,
                    SUM(total_minor) AS total_minor,
                    COALESCE(SUM(CASE WHEN discount_percent > 0 THEN 1 ELSE 0 END), 0)
                        AS discount_count,
                    COALESCE(SUM(CASE WHEN discount_percent > 0 THEN total_minor ELSE 0 END), 0)
                        AS discount_total_minor
             FROM sales
             WHERE status = 'completed' AND DATE(created_at, '{tz}') = DATE('now', '{tz}')
             GROUP BY payment_method, currency
             ORDER BY currency, total_minor DESC"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(EodBreakdownRow {
                payment_method: row.get("payment_method")?,
                currency: row.get("currency")?,
                sale_count: row.get("sale_count")?,
                total_minor: row.get("total_minor")?,
                discount_count: row.get("discount_count")?,
                discount_total_minor: row.get("discount_total_minor")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Voided sales for the store's business day (C5).
    ///
    /// The same day definition as [`Self::export_daily_summary`] and
    /// [`Self::export_eod_breakdown`] — store-local date — so the void line
    /// on an EOD sheet cannot fall on a different day than the revenue line
    /// it is read against. This is where a voided sale's money appears: a
    /// completed-only revenue total excludes it, and `void_sale` leaves
    /// `total_minor` untouched, so the money has to be shown somewhere or
    /// it vanishes from the sheet.
    pub fn export_eod_voids(&self) -> Result<Vec<EodVoidRow>, CoreError> {
        let tz = self.tz_modifier();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT currency,
                    COUNT(*) AS void_count,
                    COALESCE(SUM(total_minor), 0) AS void_total_minor
             FROM sales
             WHERE status = 'voided' AND DATE(created_at, '{tz}') = DATE('now', '{tz}')
             GROUP BY currency
             ORDER BY void_total_minor DESC, currency"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(EodVoidRow {
                currency: row.get("currency")?,
                void_count: row.get("void_count")?,
                void_total_minor: row.get("void_total_minor")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Today's customer receivable (piutang) collection aggregation, bucketed by
    /// settlement method and currency — the collections breakdown printed under an EOD header.
    ///
    /// Shares the SAME store-local day definition (REP-03) with [`Self::export_daily_summary`]
    /// and [`Self::export_eod_breakdown`].
    pub fn export_eod_receivable_collections(
        &self,
    ) -> Result<Vec<EodReceivableCollectionRow>, CoreError> {
        let tz = self.tz_modifier();
        let has_table: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='receivable_payments')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_table {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT COALESCE(method, 'cash') AS method,
                    currency,
                    COUNT(*) AS collection_count,
                    COALESCE(SUM(amount_minor), 0) AS total_minor
             FROM receivable_payments
             WHERE DATE(paid_at, '{tz}') = DATE('now', '{tz}')
             GROUP BY method, currency
             ORDER BY currency, total_minor DESC"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(EodReceivableCollectionRow {
                method: row.get("method")?,
                currency: row.get("currency")?,
                collection_count: row.get("collection_count")?,
                total_minor: row.get("total_minor")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }
}

// ── Held Carts ──────────────────────────────────────────────────────

impl Store<'_> {
    /// Persist a cart as a held (parked) order or open bill.
    ///
    /// `bill_type` should be `"hold"` or `"open_bill"`. When `customer_name`
    /// is set, it is stored alongside the cart for open-bill listing.
    ///
    /// `deduction_location_id` — ADR-19 §5.3 / §6.3: the deduction location
    /// locked on the active cart at cart-start time. Pass `None` for legacy
    /// single-location deployments. When restoring a held cart, the caller
    /// should set this value on the new active cart via `save_active_cart`.
    #[allow(clippy::too_many_arguments)]
    pub fn hold_cart(
        &self,
        label: &str,
        cart_data: &str,
        item_count: i64,
        total_minor: i64,
        currency: &str,
        bill_type: &str,
        customer_name: Option<&str>,
        deduction_location_id: Option<&str>,
    ) -> Result<String, CoreError> {
        // HELD-CART-HEADER-01: every one of these arrives from the IPC payload
        // (bridge `hold_orders.rs:150-157` forwards them unchanged) and
        // `held_carts` has NO CHECK on any of them (`20260813_init.sql:159-165`).
        // A parked order is a queue entry the shop reads a figure from, so a
        // negative total or an unparseable currency is a wrong promise, not an
        // inert row. `bill_type` is deliberately free-form: the retail and
        // restaurant screens park orders as "hold", "dine_in" and "takeaway"
        // today, and only `open_bill` has a special meaning in the list doors.
        if total_minor < 0 {
            return Err(CoreError::Validation {
                field: "total_minor",
                message: format!("held total must be non-negative, got {total_minor}"),
            });
        }
        if item_count < 0 {
            return Err(CoreError::Validation {
                field: "item_count",
                message: format!("held item count must be non-negative, got {item_count}"),
            });
        }
        if currency.parse::<crate::Currency>().is_err() {
            return Err(CoreError::Validation {
                field: "currency",
                message: format!("not an ISO-4217 code: {currency}"),
            });
        }
        let id = uuid::Uuid::now_v7().to_string();
        self.conn.execute(
            "INSERT INTO held_carts (id, label, cart_data, item_count, total_minor, currency, bill_type, customer_name, deduction_location_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                label.trim(),
                cart_data,
                item_count,
                total_minor,
                currency,
                bill_type,
                customer_name,
                deduction_location_id,
            ],
        )?;
        Ok(id)
    }

    /// `held_carts` columns for [`HeldCartRow`], in one place: three listing doors
    /// repeated this list (and the eight-field row mapper below) verbatim.
    const HELD_CART_COLUMNS: &'static str =
        "id, label, item_count, total_minor, currency, created_at, bill_type, customer_name";

    fn row_to_held_cart(row: &rusqlite::Row<'_>) -> rusqlite::Result<HeldCartRow> {
        Ok(HeldCartRow {
            id: row.get("id")?,
            label: row.get("label")?,
            item_count: row.get("item_count")?,
            total_minor: row.get("total_minor")?,
            currency: row.get("currency")?,
            created_at: row.get("created_at")?,
            bill_type: row.get("bill_type")?,
            customer_name: row.get("customer_name")?,
        })
    }

    /// One listing door for the three predicates below. `predicate` is a literal
    /// SQL fragment chosen by the caller in this file, never caller input.
    fn list_held_carts_where(&self, predicate: &str) -> Result<Vec<HeldCartRow>, CoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {} FROM held_carts WHERE {predicate} ORDER BY created_at DESC",
            Self::HELD_CART_COLUMNS
        ))?;
        let rows = stmt.query_map([], Self::row_to_held_cart)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// List all held (parked) orders, most recent first.
    pub fn list_held_carts(&self) -> Result<Vec<HeldCartRow>, CoreError> {
        self.list_held_carts_where("1 = 1")
    }

    /// List held carts that are NOT open bills, most recent first.
    ///
    /// The complement of [`Self::list_open_bills`], and the shape a non-restaurant
    /// caller needs: an open bill belongs to the Restaurant POS vertical, so a
    /// store-pos (or kds, or warehouse) terminal asking for "my held carts" must not
    /// be served the restaurant's open tabs.
    ///
    /// Filtered in SQL rather than by the caller so the exclusion cannot be lost by a
    /// future caller that reads the full list and forgets to filter. The retail screen
    /// used to do exactly that in JS (retail POS filters `bill_type ===
    /// 'hold'`), which is a UI convenience and not a boundary.
    ///
    /// NB: rows written before `bill_type` existed default to `'hold'`
    /// (`20260813_init.sql:158`), so they are correctly included here.
    pub fn list_held_carts_excluding_open_bills(&self) -> Result<Vec<HeldCartRow>, CoreError> {
        self.list_held_carts_where("bill_type != 'open_bill'")
    }

    /// List only open bills (bill_type = 'open_bill'), most recent first.
    pub fn list_open_bills(&self) -> Result<Vec<HeldCartRow>, CoreError> {
        self.list_held_carts_where("bill_type = 'open_bill'")
    }

    /// Look up a held cart by id.
    pub fn get_held_cart(&self, id: &str) -> Result<Option<HeldCartFull>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, label, cart_data, item_count, total_minor, currency, created_at, bill_type, customer_name, deduction_location_id
             FROM held_carts WHERE id = ?1",
        )?;
        let result = stmt.query_row(params![id], |row| {
            Ok(HeldCartFull {
                id: row.get("id")?,
                label: row.get("label")?,
                cart_data: row.get("cart_data")?,
                item_count: row.get("item_count")?,
                total_minor: row.get("total_minor")?,
                currency: row.get("currency")?,
                created_at: row.get("created_at")?,
                bill_type: row.get("bill_type")?,
                customer_name: row.get("customer_name")?,
                deduction_location_id: row.get("deduction_location_id")?,
            })
        });
        match result {
            Ok(c) => Ok(Some(c)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Delete a held cart by id.
    pub fn delete_held_cart(&self, id: &str) -> Result<(), CoreError> {
        let rows = self
            .conn
            .execute("DELETE FROM held_carts WHERE id = ?1", params![id])?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "held_cart",
                id: id.to_owned(),
            });
        }
        Ok(())
    }
}

// ── Receipt Barcodes ──────────────────────────────────────────────────

impl Store<'_> {
    /// Store a receipt barcode mapping for a sale.
    pub fn save_receipt_barcode(&self, sale_id: &str, barcode: &str) -> Result<(), CoreError> {
        let id = uuid::Uuid::now_v7().to_string();
        self.conn.execute(
            "INSERT INTO receipt_barcodes (id, sale_id, barcode) VALUES (?1, ?2, ?3)",
            params![id, sale_id, barcode],
        )?;
        Ok(())
    }

    /// Look up a sale by its receipt barcode.
    pub fn lookup_sale_by_receipt_barcode(&self, barcode: &str) -> Result<Option<Sale>, CoreError> {
        let sale_id: Option<String> = self
            .conn
            .query_row(
                "SELECT sale_id FROM receipt_barcodes WHERE barcode = ?1",
                params![barcode],
                |row| row.get(0),
            )
            .optional()?;

        match sale_id {
            Some(id) => self.get_sale(&id),
            None => Ok(None),
        }
    }
}

// ── Tax Computation ───────────────────────────────────────────────────

/// Compute the tax contribution for one line/rate pair with integer-safe
/// arithmetic (TAX-04) and an explicit rounding policy (TAX-05).
///
/// Exclusive tax: `base * bps / 10_000`; inclusive tax:
/// `base * bps / (10_000 + bps)`. Uses checked multiplication and
/// division so an extreme (bounded) rate or large amount cannot panic
/// or silently truncate through overflow. The fractional result is then
/// reduced per `mode` ([`RoundingMode::Truncate`] for legacy behavior,
/// [`RoundingMode::HalfUp`] as the recommended default).
fn compute_line_tax(
    base_minor: i64,
    rate_bps: i64,
    is_inclusive: bool,
    currency: Currency,
    mode: RoundingMode,
) -> Result<Money, CoreError> {
    let numerator = base_minor
        .checked_mul(rate_bps)
        .ok_or_else(|| CoreError::Validation {
            field: "tax",
            message: "tax multiplication overflow".into(),
        })?;
    let divisor = if is_inclusive {
        10_000i64
            .checked_add(rate_bps)
            .ok_or_else(|| CoreError::Validation {
                field: "rate_bps",
                message: "inclusive divisor overflow".into(),
            })?
    } else {
        10_000i64
    };
    let tax_minor = mode
        .divide(numerator, divisor)
        .ok_or_else(|| CoreError::Validation {
            field: "tax",
            message: "tax rounding overflow".into(),
        })?;
    Ok(Money {
        minor_units: tax_minor,
        currency,
    })
}

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "sales_tests.rs"]
mod tests;
