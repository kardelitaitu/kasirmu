//! Analytics report row types — the shapes the report queries produce and
//! the export bundle, CSV writer, email builder and cloud destinations
//! consume.
//!
//! These definitions lived in kasirmu-core's `db::reports` / `db::popularity`
//! until the 2026-12-25 core-ceiling policy-E extraction; the queries that
//! fill them stay in core, which re-exports every name here from its old
//! path, so type identity and serde wire shape are unchanged.

/// Revenue aggregated by date.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct DailyRevenueRow {
    /// ISO date YYYY-MM-DD
    pub date: String,
    /// Total revenue in minor units.
    pub total_minor: i64,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Number of completed sales on this date.
    pub sale_count: i64,
    /// Cost of goods sold in minor units (Σ current cost × qty over the
    /// date's completed-sale lines; 0 when no costs are recorded).
    pub cogs_minor: i64,
    /// Gross profit in minor units: revenue − COGS.
    pub gross_profit_minor: i64,
    /// Gross margin as a percentage of revenue; 0.0 when revenue is 0.
    pub gross_margin_percent: f64,
    /// Refunds processed on this date (minor units, same currency).
    /// REP-04: refunds are attributed to the REFUND's own day, not the
    /// original sale's — accounting convention, and the refund ledger is
    /// otherwise invisible in reports.
    pub refund_minor: i64,
    /// Net revenue in minor units: gross revenue − refunds. Can be
    /// negative on a day with only refunds (the row still appears).
    pub net_revenue_minor: i64,
}

/// Weekly revenue aggregation.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct WeeklyRevenueRow {
    /// ISO date of the week's Monday (Monday-first buckets, matching the UI's
    /// `weekStartKey`).
    pub week_start: String,
    /// Total revenue in minor units.
    pub total_minor: i64,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Number of completed sales in this week.
    pub sale_count: i64,
    /// Cost of goods sold in minor units (Σ current cost × qty over the
    /// week's completed-sale lines; 0 when no costs are recorded).
    pub cogs_minor: i64,
    /// Gross profit in minor units: revenue − COGS.
    pub gross_profit_minor: i64,
    /// Gross margin as a percentage of revenue; 0.0 when revenue is 0.
    pub gross_margin_percent: f64,
    /// Refunds processed in this week (minor units, same currency; REP-04).
    pub refund_minor: i64,
    /// Net revenue in minor units: gross revenue − refunds (REP-04).
    pub net_revenue_minor: i64,
}

/// Monthly revenue aggregation.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct MonthlyRevenueRow {
    /// YYYY-MM
    pub month: String,
    /// Total revenue in minor units.
    pub total_minor: i64,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Number of completed sales in this month.
    pub sale_count: i64,
    /// Cost of goods sold in minor units (Σ current cost × qty over the
    /// month's completed-sale lines; 0 when no costs are recorded).
    pub cogs_minor: i64,
    /// Gross profit in minor units: revenue − COGS.
    pub gross_profit_minor: i64,
    /// Gross margin as a percentage of revenue; 0.0 when revenue is 0.
    pub gross_margin_percent: f64,
    /// Refunds processed in this month (minor units, same currency; REP-04).
    pub refund_minor: i64,
    /// Net revenue in minor units: gross revenue − refunds (REP-04).
    pub net_revenue_minor: i64,
}

/// Top product ranking.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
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
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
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
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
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
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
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

/// Hourly sales heatmap entry.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct HourlyHeatmapRow {
    /// ISO-4217 currency code (REP-06: one row per cell AND currency).
    pub currency: String,
    /// Day of week (0=Sunday, 1=Monday, ...).
    pub day_of_week: i64,
    /// Hour of day (0–23).
    pub hour: i64,
    /// Total revenue in minor units.
    pub total_minor: i64,
    /// Number of completed sales in this time slot.
    pub sale_count: i64,
}

/// One product inside a category's popularity leaderboard.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct CategoryTopProduct {
    /// Product SKU.
    pub sku: String,
    /// Product display name.
    pub name: String,
    /// Materialized popularity score (category-smoothed, ADR #37 D6).
    pub popularity_score: f64,
    /// 1-based rank within the category by score (descending, SKU tiebreak).
    pub rank: i64,
    /// Category-relative standing: 1.0 = most popular in the category,
    /// 0.0 = least, evenly spaced; 1.0 for single-product categories.
    pub percentile: f64,
}

/// A per-category next-period demand forecast derived from the trend series.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct CategoryForecastRow {
    /// Category id; empty string for uncategorized products.
    pub category_id: String,
    /// Category name; `None` for uncategorized (the UI localizes the label).
    pub category_name: Option<String>,
    /// Predicted units sold in the next period (never negative).
    pub forecast_units: i64,
    /// Fitted trend — units per period; 0 when fewer than 2 points.
    pub trend_per_period: f64,
    /// Baseline — mean units per period over the recent series.
    pub recent_avg_units: f64,
}

/// Per-category popularity summary (ADR #37 — the per-category evolution:
/// the smoothing means are used for scoring, and this query surfaces the
/// resulting category standings for the reporting layer).
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct CategoryPopularityRow {
    /// Category id; empty string for uncategorized products.
    pub category_id: String,
    /// Category name; `None` for uncategorized (the UI localizes the label).
    pub category_name: Option<String>,
    /// Number of products in the category.
    pub product_count: i64,
    /// Mean popularity score across the category's products.
    pub mean_score: f64,
    /// `mean_score` relative to the catalog-wide mean (1.0 = average,
    /// 2.0 = twice as popular as the catalog average; 0.0 when no scores).
    pub catalog_ratio: f64,
    /// The category's most popular products, ranked by score.
    pub top_products: Vec<CategoryTopProduct>,
}
