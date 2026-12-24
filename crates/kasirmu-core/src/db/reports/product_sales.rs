//! Product- and category-level sales breakdowns, plus the stock
//! visibility queries that sit in the reporting module: top products,
//! category split, low-stock alerts and alert events, and the
//! inventory turnover/trend snapshots.
//!
//! The row shapes are REP-05 identity-snapshot aware (sale-line snapshot
//! first, `products` join as legacy fallback) and REP-06 per-currency.
//! Time-bucketed revenue aggregation is in [`super::revenue`]; the
//! operational rollups (voids, baskets, discounts, table activity) are in
//! [`super::sales_summary`].
//!
//! Split from `db/reports.rs` 13-09-26, behaviour unchanged — pure module
//! decomposition, no logic edits.

// P2-5: every cast here converts EXACT integer minor units to `f64` for one
// division whose result is a PERCENTAGE (`part as f64 / whole as f64 * 100.0`).
// A percentage is a ratio, not money — no monetary value is stored or summed in
// floating point, and the i64 minor-unit totals remain the source of truth that
// the ratio is derived FROM. `cast_precision_loss` is unactionable here for the
// same reason it exists: it is warning that a 53-bit mantissa cannot hold every
// i64, which is true and irrelevant to a two-significant-figure display value.
#![allow(clippy::cast_precision_loss)]

use rusqlite::params;

use crate::db::Store;
use crate::error::CoreError;

use super::check_date_bound;

// ── Hoisted SQL ───────────────────────────────────────────────────────
//
// `sale_lines` grows with every completed sale and `sales` with every order,
// so a lost index seek in these breakdowns is paid on every analytics refresh
// for the life of the install. The static text of the three readers below is
// hoisted to `pub` constants for the same reason as `DAILY_REVENUE_SQL`
// (`db/reports/revenue.rs`): the query-plan probe
// (`tests/integration/query_plan_probe.rs`) is a SEPARATE crate, so it can
// only import `pub` items, and a probe that holds its own COPY of a query
// stays green when the real one is reshaped back into the scanning form.
// `db/reports.rs` re-exports each constant next to the revenue triple, which
// is the path the probe imports.
//
// `TOP_PRODUCTS_SQL` is a BASE: `top_products` appends the caller's ranking
// (`{order_clause}`) and the fixed `sl.sku` tiebreak, and the probe builds the
// same string from the same base.
//
// Purely textual: each method prepares exactly the string it did before, and
// the continuation indentation inside each literal is the original one - the
// text is relocated, not re-indented. Each literal is multi-line, so every
// constant carries `#[rustfmt::skip]`: rustfmt re-indents a multi-line
// literal's continuation lines, which would silently rewrite the text under
// test (see the note on `LIST_AUDIT_ENTRIES_SQL` in `db/audit.rs`).

/// Base of `Store::top_products`: the REP-05 identity-resolved product
/// ranking, before the `{order_clause}` ranking and the `sl.sku` tiebreak.
///
/// TOP-PRODUCTS-IGNORES-REFUNDS-01: the figures are NET of refunds. The ranking used
/// to sum sale lines as sold while the shift report and menu engineering subtracted
/// returned units, so "best seller" disagreed with the money one screen over. Each
/// sale line is joined to its refunded quantity and goods value (`refund_lines` keyed
/// by `sale_line_id`) and the difference is what the report counts.
///
/// `#[rustfmt::skip]` is load-bearing: rustfmt would re-indent the literal's
/// continuation lines and change the text the product prepares.
#[rustfmt::skip]
pub const TOP_PRODUCTS_SQL: &str = "SELECT COALESCE(sl.product_id, p.id, sl.sku) AS product_id,
                    sl.sku AS sku,
                    COALESCE(sl.product_name, p.name, sl.sku) AS name,
                    sl.currency AS currency,
                    SUM(sl.qty - COALESCE(rq.q, 0)) AS total_qty,
                    SUM(sl.line_minor - COALESCE(rq.m, 0)) AS total_minor,
                    SUM(COALESCE(sl.cost_minor, p.cost_minor, 0) * (sl.qty - COALESCE(rq.q, 0))) AS cogs_minor,
                    (SUM(sl.line_minor - COALESCE(rq.m, 0))
                     - SUM(COALESCE(sl.cost_minor, p.cost_minor, 0) * (sl.qty - COALESCE(rq.q, 0)))) AS gross_profit_minor
             FROM sale_lines sl
             JOIN sales s ON sl.sale_id = s.id
             LEFT JOIN products p ON p.id = COALESCE(sl.product_id, (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = sl.sku AND p2.tenant_id = s.tenant_id), (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = sl.sku))
             LEFT JOIN (
                 SELECT rl.sale_line_id AS sl_id,
                        SUM(rl.qty) AS q,
                        SUM(rl.line_minor) AS m
                   FROM refund_lines rl
                  GROUP BY rl.sale_line_id
             ) rq ON rq.sl_id = sl.id
             WHERE s.status = 'completed' AND DATE(s.created_at, ?4) BETWEEN ?1 AND ?2
             GROUP BY sl.sku, sl.currency,
                      COALESCE(sl.product_id, p.id, sl.sku),
                      COALESCE(sl.product_name, p.name, sl.sku)";

/// `Store::category_breakdown`: revenue per category and currency, with the
/// category resolved from the REP-05 sale-line snapshot first.
///
/// CATEGORY-BREAKDOWN-IGNORES-REFUNDS-01: revenue here is NET of refunds, matching
/// the revenue report. It summed sale lines gross, so the category donut labelled a
/// sale 3,000 while the revenue card beside it labelled it 2,000 after one return.
/// `sale_count` stays a count of sales — a refunded sale is still a sale.
///
/// `#[rustfmt::skip]` for the same reason as [`TOP_PRODUCTS_SQL`].
#[rustfmt::skip]
pub const CATEGORY_BREAKDOWN_SQL: &str = "SELECT COALESCE(sl.category_id, p.category_id) AS category_id,
                    COALESCE(c.name, 'Uncategorised') AS category_name,
                    sl.currency AS currency,
                    SUM(sl.line_minor - COALESCE(rq.m, 0)) AS total_minor,
                    COUNT(DISTINCT s.id) AS sale_count
             FROM sale_lines sl
             JOIN sales s ON sl.sale_id = s.id
             LEFT JOIN products p ON p.id = COALESCE(sl.product_id, (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = sl.sku AND p2.tenant_id = s.tenant_id), (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = sl.sku))
             LEFT JOIN categories c ON c.id = COALESCE(sl.category_id, p.category_id)
             LEFT JOIN (
                 SELECT rl.sale_line_id AS sl_id,
                        SUM(rl.line_minor) AS m
                   FROM refund_lines rl
                  GROUP BY rl.sale_line_id
             ) rq ON rq.sl_id = sl.id
             WHERE s.status = 'completed' AND DATE(s.created_at, ?3) BETWEEN ?1 AND ?2
             GROUP BY COALESCE(sl.category_id, p.category_id), sl.currency
             ORDER BY sl.currency, total_minor DESC";

/// `Store::inventory_trend`: units sold per store-local day, NET of refunded units —
/// a returned unit went back on the shelf, so counting it as sold overstates
/// consumption on the same report the stock planner reads.
///
/// `#[rustfmt::skip]` for the same reason as [`TOP_PRODUCTS_SQL`].
#[rustfmt::skip]
pub const INVENTORY_TREND_SQL: &str = "SELECT DATE(s.created_at, ?3) AS date,
                    COALESCE(SUM(sl.qty - COALESCE(rq.q, 0)), 0) AS units_sold
             FROM sale_lines sl
             JOIN sales s ON sl.sale_id = s.id
             LEFT JOIN (
                 SELECT rl.sale_line_id AS sl_id,
                        SUM(rl.qty) AS q
                   FROM refund_lines rl
                  GROUP BY rl.sale_line_id
             ) rq ON rq.sl_id = sl.id
             WHERE s.status = 'completed' AND DATE(s.created_at, ?3) BETWEEN ?1 AND ?2
             GROUP BY DATE(s.created_at, ?3)
             ORDER BY date ASC";

/// Top product ranking.
#[derive(Debug, Clone, serde::Serialize)]
pub struct TopProductRow {
    /// ISO-4217 currency code (REP-06: rows are per product AND currency —
    /// minor units must never be summed across currencies).
    pub currency: String,
    /// Product unique identifier.
    pub product_id: String,
    /// Product SKU.
    pub sku: String,
    /// Product display name.
    pub name: String,
    /// Total quantity sold.
    pub total_qty: i64,
    /// Total revenue in minor units.
    pub total_minor: i64,
    /// Cost of goods sold in minor units (snapshotted sale-line cost,
    /// falling back to the product's current cost).
    pub cogs_minor: i64,
    /// Gross profit in minor units: revenue − COGS.
    pub gross_profit_minor: i64,
    /// Gross margin as a percentage of revenue; 0.0 when revenue is 0.
    pub gross_margin_percent: f64,
}

/// Low-stock alert.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LowStockAlert {
    /// Product unique identifier.
    pub product_id: String,
    /// Product SKU.
    pub sku: String,
    /// Product display name.
    pub name: String,
    /// Current inventory quantity.
    pub current_qty: i64,
    /// Low-stock threshold that triggered the alert.
    pub threshold: i64,
    /// Product currency code.
    pub currency: String,
    /// Product selling price per unit in minor units.
    pub price_minor: i64,
    /// Product cost (HPP) per unit in minor units.
    pub cost_minor: i64,
}

/// A row from the `stock_alert_events` table (ADR-18 §9e).
#[derive(Debug, Clone, serde::Serialize)]
pub struct StockAlertEvent {
    /// Unique event ID.
    pub id: String,
    /// FK to `stock_thresholds.id`.
    pub threshold_id: String,
    /// The affected product ID.
    pub product_id: String,
    /// The affected location ID.
    pub location_id: String,
    /// Current stock at time of event.
    pub current_qty: i64,
    /// Threshold that was breached.
    pub threshold: i64,
    /// One of 'active', 'acknowledged', 'resolved'.
    pub status: String,
    /// ISO-8601 timestamp when the alert was triggered.
    pub triggered_at: String,
    /// ISO-8601 timestamp when the alert was acknowledged (nullable).
    pub acknowledged_at: Option<String>,
    /// ISO-8601 timestamp when the alert was resolved (nullable).
    pub resolved_at: Option<String>,
    /// User ID who acknowledged the alert (nullable).
    pub acknowledged_by: Option<String>,
    /// Product SKU (empty string if product deleted).
    pub product_sku: String,
    /// Product display name (empty string if product deleted).
    pub product_name: String,
}

/// Category sales breakdown.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CategoryBreakdownRow {
    /// ISO-4217 currency code (REP-06: one row per category AND currency;
    /// `percentage` normalizes within the currency).
    pub currency: String,
    /// Category id (None for uncategorised products).
    pub category_id: Option<String>,
    /// Category display name.
    pub category_name: String,
    /// Total revenue in minor units.
    pub total_minor: i64,
    /// Number of distinct sales that included this category.
    pub sale_count: i64,
    /// Percentage of grand total revenue (0.0–100.0).
    pub percentage: f64,
}

/// Stock-turnover snapshot for a date range at one location.
#[derive(Debug, Clone, serde::Serialize)]
pub struct InventoryTurnoverRow {
    /// Units sold across completed sales in the range.
    pub units_sold: i64,
    /// Units on hand at the queried location, or at every location when the
    /// query named none (from `stock_summary`).
    pub stock_on_hand: i64,
    /// Number of catalog products.
    pub sku_count: i64,
    /// Length of the queried range in days (inclusive).
    pub range_days: i64,
}

/// Units sold per day for a date range (inventory trend line).
#[derive(Debug, Clone, serde::Serialize)]
pub struct InventoryTrendRow {
    /// ISO date `YYYY-MM-DD`.
    pub date: String,
    /// Units sold that day.
    pub units_sold: i64,
}

impl Store<'_> {
    /// Top products ranked by `order_by` (`"revenue"` or `"profit"`) for a
    /// date range. Unknown values fall back to revenue ranking.
    pub fn top_products(
        &self,
        start_date: &str,
        end_date: &str,
        limit: i64,
        order_by: &str,
    ) -> Result<Vec<TopProductRow>, CoreError> {
        // REP-03: the range filter is evaluated in store-local dates.
        check_date_bound("start_date", start_date)?;
        check_date_bound("end_date", end_date)?;
        let limit = limit.clamp(1, 1000);
        let tz = self.tz_modifier();
        let order_clause = if order_by == "profit" {
            "gross_profit_minor DESC"
        } else {
            "total_minor DESC"
        };
        // REP-05: identity comes from the sale-line snapshot first; the
        // products join is only a fallback for legacy NULL rows. Grouping
        // by the resolved id/name keeps each sale era of a reused sku on
        // its own correctly-labelled row instead of relabelling history.
        let mut stmt = self.conn.prepare(&format!(
            "{TOP_PRODUCTS_SQL}
             ORDER BY {order_clause}, sl.sku
             LIMIT ?3"
        ))?;
        let rows = stmt.query_map(params![start_date, end_date, limit, tz], |row| {
            let total_minor = row.get::<_, i64>("total_minor")?;
            let cogs_minor = row.get::<_, i64>("cogs_minor")?;
            let gross_profit_minor = row.get::<_, i64>("gross_profit_minor")?;
            Ok(TopProductRow {
                currency: row.get("currency")?,
                product_id: row.get("product_id")?,
                sku: row.get("sku")?,
                name: row.get("name")?,
                total_qty: row.get("total_qty")?,
                total_minor,
                cogs_minor,
                gross_profit_minor,
                gross_margin_percent: if total_minor > 0 {
                    (gross_profit_minor as f64 / total_minor as f64) * 100.0
                } else {
                    0.0
                },
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Products whose current stock is at or below `threshold`.
    ///
    /// **Deprecated in favour of `low_stock_alerts_at_location`
    /// (Self::low_stock_alerts_at_location)**, which respects the
    /// per-location stock from `stock_summary`.
    #[deprecated(note = "use low_stock_alerts_at_location instead")]
    pub fn low_stock_alerts(&self, threshold: i64) -> Result<Vec<LowStockAlert>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id AS product_id, p.sku, p.name, p.currency,
                    p.price_minor, p.cost_minor,
                    COALESCE(i.qty, 0) AS current_qty,
                    ?1 AS threshold
             FROM products p
             LEFT JOIN inventory i ON p.id = i.product_id
             WHERE COALESCE(i.qty, 0) <= ?1
             ORDER BY current_qty ASC",
        )?;
        let rows = stmt.query_map(params![threshold], |row| {
            Ok(LowStockAlert {
                product_id: row.get("product_id")?,
                sku: row.get("sku")?,
                name: row.get("name")?,
                current_qty: row.get("current_qty")?,
                threshold: row.get("threshold")?,
                currency: row.get("currency")?,
                price_minor: row.get("price_minor")?,
                cost_minor: row.get("cost_minor")?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Per-location low-stock alerts using `stock_summary`.
    ///
    /// For each product at the given location, if the current qty from
    /// `stock_summary` is ≤ `default_threshold` AND no custom threshold
    /// (product+location or product+global) is configured, the row appears
    /// with the `default_threshold` value. If a custom threshold is
    /// configured, that threshold is used instead.
    ///
    /// The filter compares against that RESOLVED threshold — the same
    /// `COALESCE(...)` the `threshold` column reports — so an enabled custom
    /// threshold replaces the default for the decision as well as the value.
    /// Testing the default first would return rows whose own fields
    /// contradict them (`current_qty` above the reported `threshold`).
    pub fn low_stock_alerts_at_location(
        &self,
        location_id: &str,
        default_threshold: i64,
    ) -> Result<Vec<LowStockAlert>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id AS product_id, p.sku, p.name, p.currency,
                    p.price_minor, p.cost_minor,
                    COALESCE(ss.qty, 0) AS current_qty,
                    COALESCE(
                        (SELECT st.threshold FROM stock_thresholds st
                         WHERE st.product_id = p.id
                           AND st.location_id = ?1 AND st.enabled = 1
                         LIMIT 1),
                        (SELECT st.threshold FROM stock_thresholds st
                         WHERE st.product_id = p.id
                           AND st.location_id IS NULL AND st.enabled = 1
                         LIMIT 1),
                        ?2
                    ) AS threshold
             FROM products p
             LEFT JOIN stock_summary ss
                ON ss.item_id = p.id AND ss.location_id = ?1
             WHERE COALESCE(ss.qty, 0) <= COALESCE(
                        (SELECT st.threshold FROM stock_thresholds st
                         WHERE st.product_id = p.id
                           AND st.location_id = ?1 AND st.enabled = 1
                         LIMIT 1),
                        (SELECT st.threshold FROM stock_thresholds st
                         WHERE st.product_id = p.id
                           AND st.location_id IS NULL AND st.enabled = 1
                         LIMIT 1),
                        ?2)
             ORDER BY current_qty ASC",
        )?;
        let rows = stmt.query_map(params![location_id, default_threshold], |row| {
            Ok(LowStockAlert {
                product_id: row.get("product_id")?,
                sku: row.get("sku")?,
                name: row.get("name")?,
                current_qty: row.get("current_qty")?,
                threshold: row.get("threshold")?,
                currency: row.get("currency")?,
                price_minor: row.get("price_minor")?,
                cost_minor: row.get("cost_minor")?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Active (non-resolved) stock alert events for a location, enriched
    /// with product SKU and name.
    ///
    /// Returns rows from `stock_alert_events` LEFT JOINed with `products`,
    /// where `status` is 'active' or 'acknowledged', filtered by
    /// `location_id`, ordered by `triggered_at DESC`.
    pub fn active_stock_alerts(
        &self,
        location_id: &str,
    ) -> Result<Vec<StockAlertEvent>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT sae.id, sae.threshold_id, sae.product_id, sae.location_id,
                    sae.current_qty, sae.threshold, sae.status,
                    sae.triggered_at, sae.acknowledged_at, sae.resolved_at,
                    sae.acknowledged_by,
                    COALESCE(p.sku, '') AS product_sku,
                    COALESCE(p.name, '') AS product_name
             FROM stock_alert_events sae
             LEFT JOIN products p ON sae.product_id = p.id
             WHERE sae.location_id = ?1 AND sae.status IN ('active', 'acknowledged')
             ORDER BY sae.triggered_at DESC",
        )?;
        let rows = stmt.query_map(params![location_id], |row| {
            Ok(StockAlertEvent {
                id: row.get("id")?,
                threshold_id: row.get("threshold_id")?,
                product_id: row.get("product_id")?,
                location_id: row.get("location_id")?,
                current_qty: row.get("current_qty")?,
                threshold: row.get("threshold")?,
                status: row.get("status")?,
                triggered_at: row.get("triggered_at")?,
                acknowledged_at: row.get("acknowledged_at")?,
                resolved_at: row.get("resolved_at")?,
                acknowledged_by: row.get("acknowledged_by")?,
                product_sku: row.get("product_sku")?,
                product_name: row.get("product_name")?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Acknowledge a stock alert event — records who acknowledged it and
    /// transitions the status from `active` to `acknowledged`.
    ///
    /// Only `active` alerts can be acknowledged; already-`acknowledged` or
    /// `resolved` alerts are left unchanged silently.
    pub fn acknowledge_stock_alert(&self, alert_id: &str, user_id: &str) -> Result<(), CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let affected = self.conn.execute(
            "UPDATE stock_alert_events
             SET status = 'acknowledged', acknowledged_at = ?1, acknowledged_by = ?2
             WHERE id = ?3 AND status = 'active'",
            params![now, user_id, alert_id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound {
                entity: "active_stock_alert",
                id: alert_id.to_owned(),
            });
        }
        Ok(())
    }

    /// Revenue breakdown by product category for a date range.
    ///
    /// Each row includes a `percentage` field relative to the grand total
    /// across all categories in the queried period.
    pub fn category_breakdown(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<CategoryBreakdownRow>, CoreError> {
        // REP-03: range filter in store-local dates.
        check_date_bound("start_date", start_date)?;
        check_date_bound("end_date", end_date)?;
        let tz = self.tz_modifier();
        // REP-05: the category is resolved from the sale-line snapshot
        // first, so moving a product between categories after the sale
        // no longer relabels (or moves) historical revenue. Legacy NULL
        // rows fall back to the products join.
        let mut stmt = self.conn.prepare(CATEGORY_BREAKDOWN_SQL)?;
        let mut rows: Vec<CategoryBreakdownRow> = stmt
            .query_map(params![start_date, end_date, tz], |row| {
                Ok(CategoryBreakdownRow {
                    currency: row.get("currency")?,
                    category_id: row.get("category_id")?,
                    category_name: row.get("category_name")?,
                    total_minor: row.get("total_minor")?,
                    sale_count: row.get("sale_count")?,
                    percentage: 0.0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        // REP-06: percentages normalize WITHIN each currency — a share of
        // the grand total summed across currencies is meaningless.
        let mut totals: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
        for row in &rows {
            *totals.entry(row.currency.clone()).or_insert(0) += row.total_minor;
        }
        for row in &mut rows {
            let grand = totals.get(&row.currency).copied().unwrap_or(0);
            if grand > 0 {
                row.percentage = (row.total_minor as f64 / grand as f64) * 100.0;
            }
        }

        Ok(rows)
    }

    /// Stock-turnover snapshot for a date range: units sold over the period vs
    /// stock on hand, plus the catalog size.
    ///
    /// `location_id` narrows the stock half to one inventory location. An EMPTY
    /// id means every location, which is what the analytics Inventory card asks
    /// for: its units-sold numerator counts every sale line in the store, so a
    /// single-location denominator would divide store-wide sales by one shelf
    /// (TURNOVER-01).
    pub fn inventory_turnover(
        &self,
        start_date: &str,
        end_date: &str,
        location_id: &str,
    ) -> Result<InventoryTurnoverRow, CoreError> {
        // REP-03: units-sold window is store-local; `?3` stays the location.
        check_date_bound("start_date", start_date)?;
        check_date_bound("end_date", end_date)?;
        let tz = self.tz_modifier();
        let row = self.conn.query_row(
            "SELECT
                (SELECT COALESCE(SUM(sl.qty), 0) FROM sale_lines sl
                 JOIN sales s ON sl.sale_id = s.id
                 WHERE s.status = 'completed' AND DATE(s.created_at, ?4) BETWEEN ?1 AND ?2)
                    AS units_sold,
                (SELECT COALESCE(SUM(COALESCE(qty, 0)), 0) FROM stock_summary
                 WHERE ?3 = '' OR location_id = ?3) AS stock_on_hand,
                (SELECT COUNT(*) FROM products) AS sku_count",
            params![start_date, end_date, location_id, tz],
            |row| {
                Ok(InventoryTurnoverRow {
                    units_sold: row.get("units_sold")?,
                    stock_on_hand: row.get("stock_on_hand")?,
                    sku_count: row.get("sku_count")?,
                    range_days: 0,
                })
            },
        )?;
        Ok(InventoryTurnoverRow {
            range_days: Self::inclusive_range_days(start_date, end_date),
            ..row
        })
    }

    /// Units sold per day for a date range (the inventory trend line).
    pub fn inventory_trend(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<InventoryTrendRow>, CoreError> {
        // REP-03: day buckets in store-local dates.
        check_date_bound("start_date", start_date)?;
        check_date_bound("end_date", end_date)?;
        let tz = self.tz_modifier();
        let mut stmt = self.conn.prepare(INVENTORY_TREND_SQL)?;
        let rows = stmt.query_map(params![start_date, end_date, tz], |row| {
            Ok(InventoryTrendRow {
                date: row.get("date")?,
                units_sold: row.get("units_sold")?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Inclusive day count of a `YYYY-MM-DD` range (0 when unparseable).
    fn inclusive_range_days(start_date: &str, end_date: &str) -> i64 {
        let (Ok(start), Ok(end)) = (
            chrono::NaiveDate::parse_from_str(start_date, "%Y-%m-%d"),
            chrono::NaiveDate::parse_from_str(end_date, "%Y-%m-%d"),
        ) else {
            return 0;
        };
        (end - start).num_days() + 1
    }
}
