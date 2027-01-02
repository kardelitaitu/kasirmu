/*
last audited 25-07-26 by RSA-Agent (kasirmu-reporting slice A: deep read)
crate: kasirmu-reporting | status: SAFE | lint: CLEAN
findings: R-1 INFO (menu_engineering merge_same_product_rows keeps the first-seen unit price/cost — the revenue-descending SQL order's first row, not the mode — so merged margin_per_unit can misrepresent; proposed: derive unit price as total_revenue/total_volume or document) | R-2 INFO (all reporting queries wrap DATE(s.created_at) in WHERE predicates — non-sargable, full table scans on large sales tables; fine today, propose sargable range predicates when volume grows)
next: none | perf: DATE() non-sargable (R-2, deliberately NOT scheduled —
  an INFO note to revisit if sales-table volume ever makes the full scan
  visible; there are no sargable rewrites pending, and the tz-aware
  DATE(created_at, tz) form is the current shape)
R-1 RESOLVED 2026-10-04 by documentation, the audit's second option:
  merge_same_product_rows (menu_engineering.rs) carries a `// REP-B:` comment
  stating the kept unit price/cost is the FIRST-SEEN row from the
  revenue-descending SQL — the highest-revenue price point, NOT the mode or
  an average — so merged margin_per_unit is representative of that price
  point; derive total_revenue/total_volume if an average is wanted.
  The former `next: cosmetic analytics polish in fix-order` named a phase
  that no longer exists in any live plan; R-2 was never a fix-order item.
*/
//! Per-sale-line margin reporting (HPP / cost exposure).
//!
//! Retail merchandising records the product cost (`products.cost_minor`, the
//! "HPP" — *harga pokok penjualan* / cost of goods) as a local attribute.
//! This module exposes it in the reporting layer: for a given sale, each line
//! is enriched with the unit cost, the line margin, and the margin
//! percentage, so a manager can review a transaction's profitability.
//!
//! # Cost semantics
//!
//! Costs are **snapshotted into `sale_lines.cost_minor` at checkout** (migration
//! 135): the product's HPP is frozen when the sale is written, so editing a
//! product's cost later never restates historical margins. The query prefers
//! the per-line snapshot and falls back to the product's current cost (and 0)
//! for legacy rows and lines whose product is missing/deleted — preferring
//! the sale tenant's own product when another tenant shares the SKU, the
//! core reports' rule, so a legacy line never books a foreign tenant's cost.
//! The legacy join keys on the trimmed SKU (ASCII whitespace, the doors' and
//! menu engineering's identity rule) on BOTH sides, so a padded stored
//! spelling — on the line or on the product row itself — still resolves
//! its product instead of booking cost 0. Exact spelling is tried before
//! the trimmed product side within each tenant scope, so trimming never
//! fuses an exact product with a padded twin that sorts first.
//! The display name follows the same rule (REP-05): the
//! `sale_lines.product_name` snapshot first, then the current product
//! name, then the SKU — so a rename
//! never rewrites a past margin report.

use rusqlite::params;
use serde::{Deserialize, Serialize};

use kasirmu_core::CoreError;

/// One enriched sale line with cost and margin figures.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct SaleLineMargin {
    /// `sale_lines.id` — join key back to the sale detail.
    pub sale_line_id: String,
    /// Product SKU at time of sale.
    pub sku: String,
    /// Product display name (falls back to the SKU when unknown).
    pub name: String,
    /// Quantity sold (≥ 1).
    pub qty: i64,
    /// Unit price in minor units at time of sale.
    pub unit_price_minor: i64,
    /// Line total in minor units (`unit_price × qty`, discounts are
    /// sale-level and do not change per-line totals).
    pub line_total_minor: i64,
    /// Current unit cost in minor units (HPP); 0 when unset or unknown.
    pub unit_cost_minor: i64,
    /// Line margin in minor units: `line_total − cost × qty`. Negative
    /// when the line sells below cost.
    ///
    /// MARGIN-PRICED-AT-LIST-01: priced from `line_minor`, not `unit_minor`,
    /// because a manager-approved price override writes the LIST price into
    /// `unit_minor` and the OVERRIDDEN total into `line_minor`
    /// (`foundation/src/cart.rs:154-166`, persisted by `db/sales.rs:309-310`).
    /// Pricing from the list price reported profit the shop never made, and
    /// `margin_percent` then divided that inflated margin by the reduced line
    /// total — a 20% discount read as a margin above 100% of revenue.
    pub margin_minor: i64,
    /// Normalised ISO-4217 code denominating every minor-unit figure
    /// on this row, from the line's stored currency. The row carried
    /// no code before, so consumers formatted the margin with the
    /// sale total's currency — wrong whenever the line's stored code
    /// differed, and unlabelled money when it was garbage.
    pub currency: String,
    /// Margin as a percentage of the line total (`margin / total × 100`).
    /// 0.0 when the line total is non-positive. Negative for loss-leader lines.
    pub margin_percent: f64,
}

/// Compute the margin percentage of a line.
///
/// `margin / line_total × 100`, guarded against a non-positive line
/// total: fully discounted lines report a 0% margin rather than ±∞,
/// and a negative stored total (override/discount past zero —
/// `sale_lines.line_minor` has no CHECK) must not flip the sign, or
/// a loss line whose margin is more negative than its total reports
/// a positive percent and reads as profitable. Same `> 0` guard the
/// revenue/shift margin twins use.
pub fn margin_percent(margin_minor: i64, line_total_minor: i64) -> f64 {
    if line_total_minor <= 0 {
        0.0
    } else {
        (margin_minor as f64) / (line_total_minor as f64) * 100.0
    }
}

/// Enrich every line of one sale with its cost and margin.
///
/// Returns the lines in `line_position` order. The sale's status is not
/// filtered here — the caller decides which sale to open; only its lines are
/// reported.
pub fn query_sale_lines_with_margin(
    conn: &rusqlite::Connection,
    sale_id: &str,
) -> Result<Vec<SaleLineMargin>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT sl.id, sl.sku,
                COALESCE(sl.product_name, p.name, sl.sku) AS name,
                sl.qty,
                sl.unit_minor,
                sl.line_minor,
                COALESCE(sl.cost_minor, p.cost_minor, 0) AS unit_cost_minor,
                sl.currency AS currency
         FROM sale_lines sl
         LEFT JOIN sales s ON s.id = sl.sale_id
         LEFT JOIN products p
                ON p.id = COALESCE(sl.product_id,
                                   (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = TRIM(sl.sku, char(9, 10, 11, 12, 13, 32)) AND p2.tenant_id = s.tenant_id),
                                   (SELECT MIN(p2.id) FROM products p2 WHERE TRIM(p2.sku, char(9, 10, 11, 12, 13, 32)) = TRIM(sl.sku, char(9, 10, 11, 12, 13, 32)) AND p2.tenant_id = s.tenant_id),
                                   (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = TRIM(sl.sku, char(9, 10, 11, 12, 13, 32))),
                                   (SELECT MIN(p2.id) FROM products p2 WHERE TRIM(p2.sku, char(9, 10, 11, 12, 13, 32)) = TRIM(sl.sku, char(9, 10, 11, 12, 13, 32))))
         WHERE sl.sale_id = ?1
         ORDER BY sl.line_position",
    )?;

    let rows = stmt.query_map(params![sale_id], |row| {
        Ok((
            row.get::<_, String>("id")?,
            row.get::<_, String>("sku")?,
            row.get::<_, String>("name")?,
            row.get::<_, i64>("qty")?,
            row.get::<_, i64>("unit_minor")?,
            row.get::<_, i64>("line_minor")?,
            row.get::<_, i64>("unit_cost_minor")?,
            row.get::<_, String>("currency")?,
        ))
    })?;

    rows.map(|row| {
        let (
            sale_line_id,
            sku,
            name,
            qty,
            unit_price_minor,
            line_total_minor,
            unit_cost_minor,
            stored_currency,
        ) = row?;
        // The cost basis must meet the bound every write door
        // enforces: a product cost is non-negative (COST-SIGN-01),
        // and the inventory read door refuses a stored negative
        // cost for the same reason. Neither `sale_lines.cost_minor`
        // nor `products.cost_minor` carries a CHECK, and this query
        // reads the stored rows directly, so a row a raw import,
        // restore, or sync replay planted past those doors would
        // otherwise project here -- a negative cost (snapshot or
        // legacy product row) turns the cost term into profit,
        // reporting a margin above the line total. Refuse by
        // field name instead.
        if unit_cost_minor < 0 {
            return Err(CoreError::Validation {
                field: "cost_minor",
                message: format!(
                    "sale line {sale_line_id} cost must be non-negative, got {unit_cost_minor}"
                ),
            });
        }
        // MONEY-BOUNDS: the margin is computed here, not in SQL.
        // SQLite turns an overflowing integer product into a REAL,
        // so `line_minor - cost * qty` in the query made a line
        // whose exact margin fits i64 (total `i64::MAX`, cost
        // `2^62` x qty 2, margin -1) fail to read back as a
        // database error, and a margin past i64 surfaced the same
        // way instead of refusing by field name. A wider
        // intermediate keeps every representable margin exact;
        // only a margin that itself leaves i64 refuses.
        let margin_minor = i64::try_from(
            i128::from(line_total_minor) - i128::from(unit_cost_minor) * i128::from(qty),
        )
        .map_err(|_| CoreError::Validation {
            field: "margin_minor",
            message: format!(
                "sale line {sale_line_id} margin overflow: line total {line_total_minor} \
                 minus unit cost {unit_cost_minor} x qty {qty} leaves i64"
            ),
        })?;
        // Currency identity is case/trim-insensitive (`Currency::from_str`
        // normalises to uppercase), so an unambiguous legacy spelling
        // canonicalises; a blank or garbage code must not project beside
        // the margin figures it denominates — refuse by field name, the
        // CRM stored-currency classification.
        let currency = stored_currency
            .trim()
            .parse::<kasirmu_core::Currency>()
            .map(|parsed| parsed.to_string())
            .map_err(|_| CoreError::Validation {
                field: "currency",
                message: format!(
                    "sale line {sale_line_id} carries invalid stored currency code {stored_currency:?}"
                ),
            })?;
        Ok(SaleLineMargin {
            sale_line_id,
            sku,
            name,
            qty,
            unit_price_minor,
            line_total_minor,
            unit_cost_minor,
            margin_minor,
            currency,
            margin_percent: margin_percent(margin_minor, line_total_minor),
        })
    })
    .collect()
}

#[cfg(test)]
#[path = "margin_tests.rs"]
mod tests;
