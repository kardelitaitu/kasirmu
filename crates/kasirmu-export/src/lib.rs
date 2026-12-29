//! Unified analytics export — collect all report data into a single JSON-bundle.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice D1: export/mod deep read)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: custom report builder injection-safe — per-dataset hardcoded tables + column whitelists (unknown columns silently dropped), parameterized dates, clamped u32 limit/offset; CSV escaping correct (quote doubling); bundle export aggregates db::reports queries; no findings
next: none | perf: direct report-query reuse, no N+1
*/
//!
//! Extracted from kasirmu-core on 2026-12-25 under core-ceiling policy E.
//! The pure + HTTP + SMTP cluster lives here; kasirmu-core re-exports it
//! as `kasirmu_core::export` with `CoreError`-surface wrappers, and keeps
//! the SQLite-bound halves: bundle assembly from the report queries, the
//! custom-report SQL builder, and the `Store` inherent methods, which
//! delegate to the generic functions here through two trait seams —
//! [`SettingsStore`] (settings-table persistence) and
//! [`AnalyticsBundleSource`] (bundle assembly) — plus an
//! [`OffsetResolver`] function pointer for the timezone table, which
//! stays in core. Credential sealing goes through the leaf
//! `kasirmu-crypto` crate directly, exactly as core's `crypto` shim did.

/// Cloud warehouse export destinations (BigQuery / Snowflake).
pub mod cloud_destination;
/// SMTP configuration and report email generation.
pub mod email_report;
/// Shared email scheduling & sending logic.
pub mod email_sender;
mod error;
/// Analytics report row types (re-exported by kasirmu-core's db layer).
pub mod rows;

#[cfg(test)]
pub(crate) mod test_support;

pub use error::ExportError;
pub use rows::{
    CategoryBreakdownRow, CategoryForecastRow, CategoryPopularityRow, CategoryTopProduct,
    DailyRevenueRow, HourlyHeatmapRow, LowStockAlert, MonthlyRevenueRow, StockAlertEvent,
    TopProductRow, WeeklyRevenueRow,
};

use serde::{Deserialize, Serialize};

/// Resolve an IANA timezone name to its fixed UTC offset, or `None` when
/// the name is unrecognised (callers fall back to UTC with a warning).
///
/// kasirmu-core passes its `timezone::resolve_offset`, the one table the
/// report bucketing queries also resolve through, so a saved zone string
/// means the same offset to the scheduler and to the queries.
pub type OffsetResolver = fn(&str) -> Option<chrono::FixedOffset>;

/// Settings-table persistence seam.
///
/// The export cluster persists its configuration and delivery ledger as
/// JSON / timestamp values under well-known settings keys. Production
/// implements this for kasirmu-core's SQLite `Store`; the error type is
/// the implementor's own so a database failure keeps its original
/// variant instead of being flattened into [`ExportError`].
pub trait SettingsStore {
    /// The implementor's error type; export-internal failures convert
    /// into it via `From<ExportError>`.
    type Error: From<ExportError>;

    /// Read a settings value by key.
    fn get_setting(&self, key: &str) -> Result<Option<String>, Self::Error>;
    /// Write a settings value by key.
    fn set_setting(&self, key: &str, value: &str) -> Result<(), Self::Error>;
    /// Delete every settings row whose key starts with `prefix` but not
    /// with `keep_prefix`; returns how many rows were deleted. The
    /// delivery-ledger prune is the one caller.
    fn delete_settings_with_prefix_except(
        &self,
        prefix: &str,
        keep_prefix: &str,
    ) -> Result<usize, Self::Error>;
}

/// Bundle-assembly seam: whoever owns the report queries produces the
/// [`AnalyticsBundle`] the email pipeline renders.
pub trait AnalyticsBundleSource {
    /// The implementor's error type.
    type Error: From<ExportError> + std::fmt::Display;

    /// Export a complete analytics bundle across all report types.
    fn export_analytics_bundle(
        &self,
        config: ExportConfig,
        tenant_id: &str,
        store_name: &str,
    ) -> Result<AnalyticsBundle, Self::Error>;
}

/// Custom-report execution seam.
///
/// The dataset whitelist, SQL construction and pagination logic live in
/// this crate ([`build_custom_report`]); whoever owns the database
/// executes the one constructed query. The SQL text is built only from
/// hardcoded table/column names that passed the whitelist, and every
/// value travels as a bound parameter.
pub trait CustomReportStore {
    /// The implementor's error type; export-internal failures convert
    /// into it via `From<ExportError>`.
    type Error: From<ExportError>;

    /// The store-local UTC offset modifier (`±HH:MM`) date filters
    /// bucket by — the REP-03 resolver's output.
    fn tz_modifier(&self) -> String;
    /// Validate a `YYYY-MM-DD` date bound at the door (REP-03).
    fn check_date_bound(&self, field: &'static str, value: &str) -> Result<(), Self::Error>;
    /// Execute the constructed custom-report query, returning rows as
    /// string cells in column order.
    fn query_custom_report(
        &self,
        sql: &str,
        params: &[String],
    ) -> Result<Vec<Vec<String>>, Self::Error>;
}

/// Column whitelist entries for custom report datasets.
type ColumnWhitelist = &'static [(&'static str, &'static str)];

/// Dataset definition for the custom report builder.
struct DatasetDef {
    table: &'static str,
    columns: ColumnWhitelist,
    has_date_filter: bool,
    /// Column name to use for date filtering (e.g. "created_at", "opened_at").
    /// Only meaningful when `has_date_filter` is true.
    date_column: &'static str,
    /// Column that makes the row order TOTAL, so `LIMIT/OFFSET` pages are a
    /// partition of the result set (REPORT-PAGINATOR-NO-ORDER-01). Every
    /// dataset table has a `TEXT PRIMARY KEY id`, so this is always `id` —
    /// a column the caller need not select.
    sort_key: &'static str,
}

/// Request payload for the custom report builder.
///
/// The backend validates `columns` against a per-dataset whitelist to prevent
/// SQL injection — only columns listed in the whitelist are included in the query.
#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct CustomReportRequest {
    /// Dataset key ("sales" or "inventory").
    pub dataset: String,
    /// Column names the user wants to see (whitelist-filtered).
    pub columns: Vec<String>,
    /// Optional ISO-8601 start date for date-filterable datasets.
    pub start_date: Option<String>,
    /// Optional ISO-8601 end date for date-filterable datasets.
    pub end_date: Option<String>,
    /// Maximum number of rows to return (clamped to MAX_LIMIT). None = no limit.
    pub limit: Option<u32>,
    /// Number of rows to skip before returning results.
    pub offset: Option<u32>,
}

/// Response from the custom report builder — a generic grid suitable for
/// table rendering and CSV export.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct CustomReportResponse {
    /// Column headers in display order.
    pub columns: Vec<String>,
    /// Row data — each inner vec matches the length of `columns`.
    pub rows: Vec<Vec<String>>,
    /// Whether the result was truncated due to a limit.
    pub truncated: bool,
}

/// Metadata stamped onto every analytics export.
#[derive(Debug, Clone, Serialize)]
pub struct ExportMetadata {
    /// ISO-8601 timestamp of the export generation.
    pub exported_at: String,
    /// Tenant ID (empty string for single-tenant deployments).
    pub tenant_id: String,
    /// Store profile name.
    pub store_name: String,
    /// Version of kasir.mu that generated this export.
    pub version: String,
}

/// A complete analytics bundle containing every report type plus metadata.
///
/// Assembled by kasirmu-core's `Store::export_analytics_bundle` from its
/// report queries. Serialize to
/// JSON for consumption by external analytics platforms (BigQuery,
/// Snowflake, custom BI tools) or to NDJSON for streaming ingestion.
#[derive(Debug, Clone, Serialize)]
pub struct AnalyticsBundle {
    /// Export metadata (timestamp, tenant, store, version).
    pub metadata: ExportMetadata,
    /// Daily revenue rows for the requested date range.
    pub daily_revenue: Vec<DailyRevenueRow>,
    /// Weekly revenue rows for the requested date range.
    pub weekly_revenue: Vec<WeeklyRevenueRow>,
    /// Monthly revenue rows for the requested date range.
    pub monthly_revenue: Vec<MonthlyRevenueRow>,
    /// Top products ranked by revenue (default limit: 25).
    pub top_products: Vec<TopProductRow>,
    /// Hourly heatmap — day-of-week × hour cross-tab of revenue and sale count.
    pub hourly_heatmap: Vec<HourlyHeatmapRow>,
    /// Revenue breakdown by product category with percentage.
    pub category_breakdown: Vec<CategoryBreakdownRow>,
    /// Products at or below threshold at the default location.
    pub low_stock_alerts: Vec<LowStockAlert>,
    /// Active (non-resolved) stock alert events at the default location.
    pub active_stock_alerts: Vec<StockAlertEvent>,
    /// Per-category popularity standings (ADR #37): each category's count,
    /// mean score, catalog ratio, and top-3 products with rank/percentile.
    pub category_popularity: Vec<CategoryPopularityRow>,
    /// Next-period demand forecast per category (ADR #37 prototype): weekly
    /// granularity over the export's date range, linear-fit projection.
    pub category_forecast: Vec<CategoryForecastRow>,
}

/// Configuration knobs for the analytics export.
#[derive(Debug, Clone)]
pub struct ExportConfig {
    /// Start of the date range (inclusive, ISO-8601 YYYY-MM-DD).
    pub start_date: String,
    /// End of the date range (inclusive, ISO-8601 YYYY-MM-DD).
    pub end_date: String,
    /// Maximum number of top products to include.
    pub top_product_limit: i64,
    /// Low-stock threshold for the default location.
    pub low_stock_threshold: i64,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            start_date: "2000-01-01".to_string(),
            end_date: "2099-12-31".to_string(),
            top_product_limit: 25,
            low_stock_threshold: 10,
        }
    }
}

/// Scheduled report delivery configuration.
///
/// Persisted in the `settings` table under key `report_schedule` as JSON.
/// When email/SMTP infrastructure is wired in, a background task reads
/// this config and sends analytics bundles on the configured cadence.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ReportScheduleConfig {
    /// Whether scheduled delivery is enabled.
    pub enabled: bool,
    /// Cron-style cadence: "daily", "weekly", "monthly", or a cron expression.
    pub cadence: String,
    /// Report types to include in the delivery.
    pub report_types: Vec<String>,
    /// Recipient email addresses.
    pub recipients: Vec<String>,
    /// ISO-8601 time of day to send (e.g. "08:00" for 8 AM).
    pub send_at_time: String,
    /// Timezone for scheduling (e.g. "Asia/Jakarta").
    pub timezone: String,
    /// Date range window in days (e.g. 7 for last week's data).
    pub lookback_days: u32,
}

impl Default for ReportScheduleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            cadence: "daily".to_string(),
            report_types: vec!["daily_revenue".to_string(), "top_products".to_string()],
            recipients: Vec::new(),
            send_at_time: "08:00".to_string(),
            timezone: "UTC".to_string(),
            lookback_days: 1,
        }
    }
}

/// Settings key used to persist the report schedule.
pub const REPORT_SCHEDULE_SETTINGS_KEY: &str = "report_schedule";

/// Settings key used to persist the cloud export config.
pub const CLOUD_EXPORT_SETTINGS_KEY: &str = "cloud_export_config";

/// Neutralising prefix for a cell a spreadsheet would evaluate as a
/// formula. The rule matches the CLI writer and the UI escapers
/// (CLI-EXPORT-CSV-FORMULA-01): a cell beginning with `=`, `+`, `-`,
/// `@`, TAB or CR gets a leading `'`, so the CSV surfaces cannot
/// disagree about a cell — negative totals included, deliberately.
///
/// Spreadsheets also trim leading whitespace/control characters before
/// the formula check, so the trigger scan skips that padding (` =2+5`
/// evaluates like `=2+5`) and `|`/`%` triggers are covered too — the
/// same rule the bridge audit export and the CLI writer apply.
fn csv_formula_prefix(value: &str) -> &'static str {
    let formula = value.chars().next().is_some_and(char::is_control)
        || matches!(
            value
                .trim_start_matches(|c: char| c.is_whitespace() || c.is_control())
                .chars()
                .next(),
            Some('=' | '+' | '-' | '@' | '|' | '%')
        );
    if formula { "'" } else { "" }
}

/// Whether a cell must be quoted: it contains the delimiter, a quote,
/// or a line break. A bare CR counts — record-splitting parsers read
/// an unquoted CR as a row break, tearing the field across rows.
fn csv_needs_quotes(value: &str) -> bool {
    value.contains([',', '"', '\n', '\r'])
}

/// CSV escape — neutralises a formula-leading cell, then wraps it in
/// quotes (escaping internal quotes) when it needs them.
fn csv_cell(value: &str) -> String {
    let prefix = csv_formula_prefix(value);
    if csv_needs_quotes(value) {
        format!("\"{prefix}{}\"", value.replace('"', "\"\""))
    } else {
        format!("{prefix}{value}")
    }
}

/// Write a CSV row from an iterator of cells.
#[allow(dead_code)]
fn csv_row(cells: impl Iterator<Item = String>) -> String {
    cells.map(|c| csv_cell(&c)).collect::<Vec<_>>().join(",")
}

fn write_csv_cell<W: std::io::Write>(w: &mut W, value: &str) -> std::io::Result<()> {
    // Streaming twin of `csv_cell` — same neutralisation, same quoting.
    let prefix = csv_formula_prefix(value);
    if csv_needs_quotes(value) {
        w.write_all(b"\"")?;
        w.write_all(prefix.as_bytes())?;
        for byte in value.bytes() {
            if byte == b'"' {
                w.write_all(b"\"\"")?;
            } else {
                w.write_all(&[byte])?;
            }
        }
        w.write_all(b"\"")?;
    } else {
        w.write_all(prefix.as_bytes())?;
        w.write_all(value.as_bytes())?;
    }
    Ok(())
}

fn write_csv_row<W: std::io::Write, I>(w: &mut W, cells: I) -> std::io::Result<()>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let mut first = true;
    for c in cells {
        if !first {
            w.write_all(b",")?;
        }
        first = false;
        write_csv_cell(w, c.as_ref())?;
    }
    w.write_all(b"\n")
}

/// Write analytics data as CSV files and a metadata.json to the given directory.
///
/// Creates one `.csv` file per report type plus a `metadata.json` file.
/// Returns the list of file paths written. Existing files are overwritten.
///
/// # Example output
///
/// ```text
/// exports/2026-07-20/
///   metadata.json
///   daily_revenue.csv
///   weekly_revenue.csv
///   monthly_revenue.csv
///   top_products.csv
///   hourly_heatmap.csv
///   category_breakdown.csv
///   low_stock_alerts.csv
///   active_stock_alerts.csv
/// ```
pub fn write_analytics_bundle_csv(
    bundle: &AnalyticsBundle,
    dir: &str,
) -> Result<Vec<String>, ExportError> {
    use std::fs;
    use std::io::BufWriter;
    use std::path::Path;

    let root = Path::new(dir);
    fs::create_dir_all(root).map_err(|e| {
        ExportError::Internal(format!("failed to create export directory {dir}: {e}"))
    })?;

    let mut files: Vec<String> = Vec::new();

    let create_writer = |name: &str| -> Result<(BufWriter<fs::File>, String), ExportError> {
        let path = root.join(name);
        let file = fs::File::create(&path)
            .map_err(|e| ExportError::Internal(format!("failed to create {name}: {e}")))?;
        let writer = BufWriter::new(file);
        let path_str = path.to_string_lossy().to_string();
        Ok((writer, path_str))
    };

    // metadata.json is the bundle's completeness marker, so it is
    // written LAST: a directory holding metadata.json beside the
    // section CSVs is a complete export. Remove any previous marker
    // up front, so a refused export leaves no marker a directory
    // reader could trust beside partial or stale sections.
    let meta_json = serde_json::to_string_pretty(&bundle.metadata)
        .map_err(|e| ExportError::Internal(format!("failed to serialize metadata: {e}")))?;
    let meta_path = root.join("metadata.json");
    remove_stale_bundle_file(&meta_path, "metadata.json")?;

    // A re-export into the same directory overwrites non-empty
    // sections in place, but an empty section writes nothing — so
    // remove the previous export's file for every empty section, or
    // its stale rows would sit beside the fresh metadata.json and
    // read as part of this bundle.
    for (name, is_empty) in [
        ("daily_revenue.csv", bundle.daily_revenue.is_empty()),
        ("weekly_revenue.csv", bundle.weekly_revenue.is_empty()),
        ("monthly_revenue.csv", bundle.monthly_revenue.is_empty()),
        ("top_products.csv", bundle.top_products.is_empty()),
        ("hourly_heatmap.csv", bundle.hourly_heatmap.is_empty()),
        (
            "category_breakdown.csv",
            bundle.category_breakdown.is_empty(),
        ),
        ("low_stock_alerts.csv", bundle.low_stock_alerts.is_empty()),
        (
            "category_popularity.csv",
            bundle.category_popularity.is_empty(),
        ),
        ("category_forecast.csv", bundle.category_forecast.is_empty()),
        (
            "active_stock_alerts.csv",
            bundle.active_stock_alerts.is_empty(),
        ),
    ] {
        if is_empty {
            remove_stale_bundle_file(&root.join(name), name)?;
        }
    }

    // One CSV per non-empty report section. Rows stream into the
    // BufWriter one at a time (O-L04: no unbounded accumulation);
    // `write_csv_section` owns the header/row/flush error mapping so
    // a failed write in any section refuses the whole export instead
    // of listing a truncated file as complete.
    if !bundle.daily_revenue.is_empty() {
        let (mut w, path_str) = create_writer("daily_revenue.csv")?;
        write_csv_section(
            &mut w,
            b"date,total_minor,currency,sale_count\n",
            bundle.daily_revenue.iter().map(|r| {
                vec![
                    r.date.clone(),
                    r.total_minor.to_string(),
                    r.currency.clone(),
                    r.sale_count.to_string(),
                ]
            }),
        )?;
        files.push(path_str);
    }

    if !bundle.weekly_revenue.is_empty() {
        let (mut w, path_str) = create_writer("weekly_revenue.csv")?;
        write_csv_section(
            &mut w,
            b"week_start,total_minor,currency,sale_count\n",
            bundle.weekly_revenue.iter().map(|r| {
                vec![
                    r.week_start.clone(),
                    r.total_minor.to_string(),
                    r.currency.clone(),
                    r.sale_count.to_string(),
                ]
            }),
        )?;
        files.push(path_str);
    }

    if !bundle.monthly_revenue.is_empty() {
        let (mut w, path_str) = create_writer("monthly_revenue.csv")?;
        write_csv_section(
            &mut w,
            b"month,total_minor,currency,sale_count\n",
            bundle.monthly_revenue.iter().map(|r| {
                vec![
                    r.month.clone(),
                    r.total_minor.to_string(),
                    r.currency.clone(),
                    r.sale_count.to_string(),
                ]
            }),
        )?;
        files.push(path_str);
    }

    if !bundle.top_products.is_empty() {
        let (mut w, path_str) = create_writer("top_products.csv")?;
        write_csv_section(
            &mut w,
            b"currency,sku,name,total_qty,total_minor\n",
            bundle.top_products.iter().map(|r| {
                vec![
                    r.currency.clone(),
                    r.sku.clone(),
                    r.name.clone(),
                    r.total_qty.to_string(),
                    r.total_minor.to_string(),
                ]
            }),
        )?;
        files.push(path_str);
    }

    if !bundle.hourly_heatmap.is_empty() {
        let (mut w, path_str) = create_writer("hourly_heatmap.csv")?;
        write_csv_section(
            &mut w,
            b"currency,day_of_week,hour,total_minor,sale_count\n",
            bundle.hourly_heatmap.iter().map(|r| {
                vec![
                    r.currency.clone(),
                    r.day_of_week.to_string(),
                    r.hour.to_string(),
                    r.total_minor.to_string(),
                    r.sale_count.to_string(),
                ]
            }),
        )?;
        files.push(path_str);
    }

    if !bundle.category_breakdown.is_empty() {
        let (mut w, path_str) = create_writer("category_breakdown.csv")?;
        write_csv_section(
            &mut w,
            b"currency,category_name,total_minor,sale_count,percentage\n",
            bundle.category_breakdown.iter().map(|r| {
                vec![
                    r.currency.clone(),
                    r.category_name.clone(),
                    r.total_minor.to_string(),
                    r.sale_count.to_string(),
                    format!("{:.1}", r.percentage),
                ]
            }),
        )?;
        files.push(path_str);
    }

    if !bundle.low_stock_alerts.is_empty() {
        let (mut w, path_str) = create_writer("low_stock_alerts.csv")?;
        write_csv_section(
            &mut w,
            b"product_id,sku,name,current_qty,threshold\n",
            bundle.low_stock_alerts.iter().map(|r| {
                vec![
                    r.product_id.clone(),
                    r.sku.clone(),
                    r.name.clone(),
                    r.current_qty.to_string(),
                    r.threshold.to_string(),
                ]
            }),
        )?;
        files.push(path_str);
    }

    // Category popularity (one row per top product, category context repeated)
    if !bundle.category_popularity.is_empty() {
        let (mut w, path_str) = create_writer("category_popularity.csv")?;
        let rows: Vec<Vec<String>> = bundle
            .category_popularity
            .iter()
            .flat_map(|cat| {
                cat.top_products.iter().map(move |prod| {
                    vec![
                        cat.category_id.clone(),
                        cat.category_name.clone().unwrap_or_default(),
                        cat.product_count.to_string(),
                        format!("{:.4}", cat.mean_score),
                        format!("{:.4}", cat.catalog_ratio),
                        prod.rank.to_string(),
                        prod.sku.clone(),
                        prod.name.clone(),
                        format!("{:.4}", prod.popularity_score),
                        format!("{:.4}", prod.percentile),
                    ]
                })
            })
            .collect();
        write_csv_section(
            &mut w,
            b"category_id,category_name,product_count,mean_score,catalog_ratio,rank,sku,product_name,popularity_score,percentile\n",
            rows,
        )?;
        files.push(path_str);
    }

    // Category demand forecast
    if !bundle.category_forecast.is_empty() {
        let (mut w, path_str) = create_writer("category_forecast.csv")?;
        write_csv_section(
            &mut w,
            b"category_id,category_name,forecast_units,trend_per_period,recent_avg_units\n",
            bundle.category_forecast.iter().map(|r| {
                vec![
                    r.category_id.clone(),
                    r.category_name.clone().unwrap_or_default(),
                    r.forecast_units.to_string(),
                    format!("{:.2}", r.trend_per_period),
                    format!("{:.2}", r.recent_avg_units),
                ]
            }),
        )?;
        files.push(path_str);
    }

    if !bundle.active_stock_alerts.is_empty() {
        let (mut w, path_str) = create_writer("active_stock_alerts.csv")?;
        write_csv_section(
            &mut w,
            b"id,threshold_id,product_id,location_id,current_qty,threshold,status,triggered_at,product_sku,product_name\n",
            bundle.active_stock_alerts.iter().map(|r| {
                vec![
                    r.id.clone(),
                    r.threshold_id.clone(),
                    r.product_id.clone(),
                    r.location_id.clone(),
                    r.current_qty.to_string(),
                    r.threshold.to_string(),
                    r.status.clone(),
                    r.triggered_at.clone(),
                    r.product_sku.clone(),
                    r.product_name.clone(),
                ]
            }),
        )?;
        files.push(path_str);
    }

    // Completeness marker last (see above); returned first to keep
    // the established file-list order.
    fs::write(&meta_path, meta_json)
        .map_err(|e| ExportError::Internal(format!("failed to write metadata.json: {e}")))?;
    files.insert(0, meta_path.to_string_lossy().to_string());

    Ok(files)
}

/// Remove a previous bundle file (`metadata.json` marker or a stale
/// section CSV) from the export directory. Absence is fine; any other
/// failure (e.g. a directory squatting on the name) refuses the
/// export rather than leaving a stale file to be read as fresh.
fn remove_stale_bundle_file(path: &std::path::Path, name: &str) -> Result<(), ExportError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(ExportError::Internal(format!(
            "failed to remove stale {name}: {e}"
        ))),
    }
}

/// Write one bundle CSV section: header, rows, flush.
///
/// Every stage maps its I/O error to [`ExportError::Internal`], so a
/// section that fails mid-write (disk full, broken pipe) refuses the
/// export rather than being listed among the written files truncated.
fn write_csv_section<W: std::io::Write, I>(
    w: &mut W,
    header: &[u8],
    rows: I,
) -> Result<(), ExportError>
where
    I: IntoIterator<Item = Vec<String>>,
{
    w.write_all(header)
        .map_err(|e| ExportError::Internal(e.to_string()))?;
    for row in rows {
        write_csv_row(w, &row).map_err(|e| ExportError::Internal(e.to_string()))?;
    }
    w.flush().map_err(|e| ExportError::Internal(e.to_string()))
}

/// Save the report schedule configuration to the settings table.
pub fn save_report_schedule<S: SettingsStore>(
    store: &S,
    config: &ReportScheduleConfig,
) -> Result<(), S::Error> {
    let json = serde_json::to_string(config)
        .map_err(|e| ExportError::Internal(format!("failed to serialize report schedule: {e}")))?;
    store.set_setting(REPORT_SCHEDULE_SETTINGS_KEY, &json)
}

/// Load the report schedule configuration from the settings table.
/// Returns `None` if no schedule has been saved yet.
pub fn get_report_schedule<S: SettingsStore>(
    store: &S,
) -> Result<Option<ReportScheduleConfig>, S::Error> {
    let Some(raw) = store.get_setting(REPORT_SCHEDULE_SETTINGS_KEY)? else {
        return Ok(None);
    };
    let config: ReportScheduleConfig = serde_json::from_str(&raw).map_err(|e| {
        ExportError::Internal(format!("failed to deserialize report schedule: {e}"))
    })?;
    Ok(Some(config))
}

/// Build a custom report from user-selected columns and filters.
///
/// Column names are validated against a per-dataset whitelist — unrecognized
/// columns are silently dropped. This prevents SQL injection while allowing
/// flexible column selection from predefined options.
///
/// # Supported datasets
///
/// | Key | Table | Date filter |
/// |-----|-------|-------------|
/// | `sales` | `sales` | `created_at` |
/// | `inventory` | `products` | none |
/// | `customers` | `customers` | `created_at` |
/// | `staff` | `users` | none |
/// | `tax_rates` | `tax_rates` | none |
/// | `shifts` | `shifts` | `opened_at` |
///
/// # Limits
///
/// The request may specify `limit` (clamped to 1000) and `offset`.
/// The response includes a `truncated` flag indicating whether results
/// were limited.
pub fn build_custom_report<S: CustomReportStore>(
    store: &S,
    req: CustomReportRequest,
) -> Result<CustomReportResponse, S::Error> {
    // Maximum rows per custom report request
    const MAX_LIMIT: u32 = 1000;

    let dataset = get_dataset_def(&req.dataset)?;

    // Filter requested columns through the whitelist — and REFUSE a name
    // the dataset does not have instead of dropping it.
    //
    // COLUMN-WHITELIST-SILENT-DROP-01: this used `filter_map`, so an
    // unknown column simply vanished from the response. A caller asking for
    // `currency` on the `sales` dataset got `Ok` with `columns: ["id"]` —
    // a report that reads as complete while missing a field it names. That
    // is the same shape `CSV-EXPORT-SUMS-MIXED-CURRENCIES-01` shipped: a
    // money column that is present in the data and absent from the file.
    // A request naming a column the dataset lacks is a caller error; naming
    // it in the refusal is what lets the caller fix the call.
    let mut safe_cols: Vec<&str> = Vec::with_capacity(req.columns.len());
    let mut unknown: Vec<&str> = Vec::new();
    for requested in &req.columns {
        match dataset
            .columns
            .iter()
            .find(|(col_name, _)| col_name == requested)
        {
            // A repeated column would otherwise be selected twice.
            Some((col_name, _)) if !safe_cols.contains(col_name) => safe_cols.push(col_name),
            Some(_) => {}
            None => unknown.push(requested.as_str()),
        }
    }
    if !unknown.is_empty() {
        let allowed: Vec<&str> = dataset.columns.iter().map(|(c, _)| *c).collect();
        return Err(ExportError::Validation {
            field: "columns",
            message: format!(
                "unknown column(s) for dataset '{}': {}; supported: {}",
                req.dataset,
                unknown.join(", "),
                allowed.join(", ")
            ),
        }
        .into());
    }

    if safe_cols.is_empty() {
        return Ok(CustomReportResponse {
            columns: Vec::new(),
            rows: Vec::new(),
            truncated: false,
        });
    }

    // Apply limit and offset (clamped to MAX_LIMIT)
    let limit = req.limit.map_or(MAX_LIMIT, |l| l.min(MAX_LIMIT));
    let offset = req.offset.unwrap_or(0);

    // Build safe SQL — column names come from our whitelist, table name
    // from our dataset definitions, both hardcoded and validated above.
    // Date values are parameterized to prevent SQL injection.
    let cols_sql = safe_cols.join(", ");
    let mut sql = format!("SELECT {} FROM {}", cols_sql, dataset.table);
    let mut params: Vec<String> = Vec::new();

    if dataset.has_date_filter {
        let date_col = dataset.date_column;
        // Validate the bounds at the door, as every other date-bounded
        // report does (REP-03). `DATE(col, tz) BETWEEN ?2 AND ?3` compares
        // the converted day as a plain string, so a mistyped bound matches
        // nothing: the report would come back empty with no error, which
        // is precisely why `check_date_bound` exists.
        if let Some(start) = req.start_date.as_deref() {
            store.check_date_bound("start_date", start)?;
        }
        if let Some(end) = req.end_date.as_deref() {
            store.check_date_bound("end_date", end)?;
        }
        let start = req
            .start_date
            .clone()
            .unwrap_or_else(|| "0000-01-01".into());
        let end = req.end_date.clone().unwrap_or_else(|| "9999-12-31".into());
        // REP-03: the range is in STORE-LOCAL days, exactly as every
        // date-bucketed report is, and this is that idiom —
        // `DATE(col, tz) BETWEEN start AND end`, the same shape
        // `db/reports/` uses at all 37 of its range predicates.
        //
        // It replaced a raw comparison against the column (`created_at >=
        // ?1`, and an exclusive next-day bound for the end). Two things
        // were wrong with that. The bound was once
        // `"{date} 23:59:59"` — a SPACE at index 10 where the column
        // (`strftime('%Y-%m-%dT%H:%M:%fZ', 'now')`) has `T`, and
        // `' '` (0x20) sorts BELOW `'T'` (0x54), so a row stamped on the
        // end date itself compared GREATER than the bound and a single-day
        // report came back empty while its rows plainly existed.
        //
        // Fixing that left the deeper half: the column was still compared in
        // UTC while the user picks a LOCAL day. Measured on an
        // `Asia/Jakarta` store, a sale at `2026-07-31T20:00:00.000Z` is
        // 1 August locally — the reports path says August, this filter said
        // July. `DATE(col, tz)` removes both problems at once: the column is
        // converted to the store day before comparison, so the sub-second
        // shape stops mattering and the day means the operator's day.
        //
        // `tz` is `±HH:MM` from the single REP-03 resolver and is embedded
        // after that validation, so it can inject nothing beyond a date
        // modifier. An absent bound widens to an open end rather than
        // narrowing the range.
        let tz = store.tz_modifier();
        let param_idx = params.len() + 1;
        sql.push_str(&format!(
            " WHERE DATE({date_col}, ?{param_idx}) BETWEEN ?{} AND ?{}",
            param_idx + 1,
            param_idx + 2
        ));
        params.push(tz);
        params.push(start);
        params.push(end);
    }

    // Ask for one row past the page: with only `limit` rows fetched,
    // "everything was returned" and "there is more" are the same
    // observation, so `truncated` could not be decided from the result.
    // REPORT-PAGINATOR-NO-ORDER-01: an OFFSET page is only a partition of
    // the result set when the query has a TOTAL order. Without an ORDER BY
    // the rows arrive in whatever order the planner emits, which is stable
    // within one plan and not across a filter, an index or a rewrite — so
    // page 2 can repeat a row page 1 already returned and skip another.
    // The dataset key is the tiebreak; it is always a table column, and the
    // caller need not select it.
    sql.push_str(&format!(" ORDER BY {}", dataset.sort_key));

    let fetch = limit.saturating_add(1);
    sql.push_str(&format!(" LIMIT {fetch} OFFSET {offset}"));

    let mut rows = store.query_custom_report(&sql, &params)?;

    // The extra row exists only to answer the flag; it is not part of the
    // page, and a page that exactly fills the limit withheld nothing.
    let truncated = rows.len() > limit as usize;
    rows.truncate(limit as usize);

    Ok(CustomReportResponse {
        columns: safe_cols.iter().map(|&s| s.to_string()).collect(),
        rows,
        truncated,
    })
}

/// Look up a dataset definition by key.
fn get_dataset_def(key: &str) -> Result<DatasetDef, ExportError> {
    match key {
        "sales" => Ok(DatasetDef {
            table: "sales",
            columns: &[
                ("id", "Sale ID"),
                ("total_minor", "Total (minor)"),
                ("created_at", "Created"),
                ("status", "Status"),
                ("customer_id", "Customer ID"),
            ],
            has_date_filter: true,
            date_column: "created_at",
            sort_key: "id",
        }),
        "inventory" => Ok(DatasetDef {
            table: "products",
            columns: &[
                ("sku", "SKU"),
                ("name", "Name"),
                ("price_minor", "Price (minor)"),
                ("category_id", "Category ID"),
                ("barcode", "Barcode"),
                ("product_type", "Type"),
            ],
            has_date_filter: false,
            date_column: "",
            sort_key: "id",
        }),
        "customers" => Ok(DatasetDef {
            table: "customers",
            columns: &[
                ("id", "Customer ID"),
                ("name", "Name"),
                ("email", "Email"),
                ("phone", "Phone"),
                ("loyalty_points", "Loyalty Points"),
                ("total_spent_minor", "Total Spent (minor)"),
                ("created_at", "Created"),
            ],
            has_date_filter: true,
            date_column: "created_at",
            sort_key: "id",
        }),
        "staff" => Ok(DatasetDef {
            table: "users",
            columns: &[
                ("id", "User ID"),
                ("username", "Username"),
                ("display_name", "Display Name"),
                ("is_active", "Active"),
                ("created_at", "Created"),
            ],
            has_date_filter: false,
            date_column: "",
            sort_key: "id",
        }),
        "tax_rates" => Ok(DatasetDef {
            table: "tax_rates",
            columns: &[
                ("id", "Rate ID"),
                ("name", "Name"),
                ("rate_bps", "Rate (bps)"),
                ("is_default", "Default"),
                ("created_at", "Created"),
            ],
            has_date_filter: false,
            date_column: "",
            sort_key: "id",
        }),
        "shifts" => Ok(DatasetDef {
            table: "shifts",
            columns: &[
                ("id", "Shift ID"),
                ("user_id", "User ID"),
                ("opened_at", "Opened"),
                ("closed_at", "Closed"),
                ("status", "Status"),
                ("total_sales_minor", "Total Sales (minor)"),
                ("opening_balance_minor", "Opening Balance"),
                ("closing_balance_minor", "Closing Balance"),
            ],
            has_date_filter: true,
            date_column: "opened_at",
            sort_key: "id",
        }),
        _ => Err(ExportError::Validation {
            field: "dataset",
            message: format!(
                "unknown dataset '{key}'. Supported: sales, inventory, customers, staff, tax_rates, shifts"
            ),
        }),
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
