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
mod csv;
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

use csv::write_csv_row;
#[cfg(test)]
pub(crate) use csv::{csv_cell, csv_row, write_csv_cell};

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

/// Every file a bundle may contain: the metadata completeness marker
/// plus one CSV per report section. Names outside this set in the
/// destination directory are not the bundle's and survive a re-export.
const BUNDLE_FILE_NAMES: [&str; 11] = [
    "metadata.json",
    "daily_revenue.csv",
    "weekly_revenue.csv",
    "monthly_revenue.csv",
    "top_products.csv",
    "hourly_heatmap.csv",
    "category_breakdown.csv",
    "low_stock_alerts.csv",
    "category_popularity.csv",
    "category_forecast.csv",
    "active_stock_alerts.csv",
];

/// Whether `entry_name` names the same directory entry as the bundle
/// file `bundle_name` on a case-insensitive filesystem: ASCII case
/// variants, plus the two non-ASCII characters that Unicode
/// case-fold onto letters the bundle names use — U+017F (long s)
/// folds to `s` and U+212A (Kelvin sign) folds to `k`. Every other
/// non-ASCII character stays distinct from the ASCII bundle names,
/// so an unrelated entry carrying one is not refused.
fn bundle_file_name_collides(entry_name: &str, bundle_name: &str) -> bool {
    fn fold(c: char) -> char {
        match c {
            '\u{17f}' => 's',
            '\u{212a}' => 'k',
            c if c.is_ascii() => c.to_ascii_lowercase(),
            c => c,
        }
    }
    entry_name.chars().count() == bundle_name.len()
        && entry_name
            .chars()
            .zip(bundle_name.chars())
            .all(|(entry, bundle)| fold(entry) == bundle)
}

/// Write analytics data as CSV files and a metadata.json to the given directory.
///
/// Creates one `.csv` file per report type plus a `metadata.json` file.
/// Returns the list of file paths written. Existing bundle files are
/// overwritten; unrelated files in the directory are preserved.
///
/// The bundle is staged complete in a temporary sibling directory
/// (metadata.json last, as the completeness marker) and swapped into
/// place by rename, so a failure while writing leaves the previous
/// bundle at the destination untouched instead of a partial mix of
/// old and new sections. A destination that is a file, that holds
/// a directory squatting on a bundle file name, or that holds a
/// case variant of a bundle file name (`Metadata.json`, or a
/// Unicode case-fold variant like `metadata.jſon` — the same
/// directory entry as `metadata.json` on a case-insensitive
/// filesystem, so installing would clobber or strand a file that
/// is not the bundle's) is refused before anything is touched.
/// A symlinked destination (or one with no file
/// name, like `.`) cannot be swapped without replacing the link
/// itself, so it is staged inside the destination and installed file
/// by file, marker last; the same in-place install is the fallback
/// when the destination is writable but its parent is not.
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
    use std::path::Path;

    // Blank is a missing field, not the cwd the in-place install writes to.
    let dir = (!dir.trim().is_empty())
        .then_some(dir)
        .ok_or_else(|| ExportError::Validation {
            field: "dir",
            message: "blank export directory".into(),
        })?;
    let requested = Path::new(dir);
    // Normalize away a trailing separator (and `.` components before
    // the final name): rename semantics for a trailing slash on a
    // not-yet-existing destination differ across platforms.
    let file_name = requested
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let normalized;
    let root = match &file_name {
        Some(name) => {
            normalized = match requested.parent() {
                Some(parent) => parent.join(name),
                None => Path::new(name).to_path_buf(),
            };
            &normalized
        }
        None => requested,
    };

    // Preflight, before touching anything: refuse a destination that
    // is not a directory, and a directory squatting on a bundle file
    // name (replacing it would delete a tree this export does not own).
    let mut dest_exists = false;
    let mut dest_is_symlink = false;
    match fs::symlink_metadata(root) {
        Ok(md) if md.file_type().is_symlink() => {
            dest_exists = true;
            dest_is_symlink = true;
        }
        Ok(md) if md.is_dir() => dest_exists = true,
        Ok(_) => {
            return Err(ExportError::Internal(format!(
                "failed to create export directory {dir}: path exists and is not a directory"
            )));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(ExportError::Internal(format!(
                "failed to create export directory {dir}: {e}"
            )));
        }
    }
    if dest_exists {
        for name in BUNDLE_FILE_NAMES {
            if let Ok(md) = fs::symlink_metadata(root.join(name))
                && md.is_dir()
            {
                return Err(ExportError::Internal(format!(
                    "export path {name} in {dir} is a directory; refusing to replace it"
                )));
            }
        }
        // A case variant of a bundle file name is not a bundle file,
        // so it must survive like any unrelated entry — but on a
        // case-insensitive filesystem (default macOS/Windows) it IS
        // the bundle file's directory entry: the in-place install
        // renames over it and reports success, the swap installs the
        // new bundle and then strands the previous directory aside
        // at carry-over, and a now-empty section's variant is
        // deleted as stale. Windows additionally strips trailing
        // dots/spaces, so `metadata.json.` conflates the same way,
        // and ASCII case is not the whole fold: U+017F (long s)
        // case-folds to `s` and U+212A (Kelvin sign) to `k`, so
        // `metadata.jſon` and `low_stocK_alerts.csv`
        // collide with bundle names on APFS exactly as
        // `Metadata.json` does (probed: EEXIST beside the bundle
        // name). Those are the only non-ASCII characters that
        // case-fold onto letters the bundle names use.
        // Refuse before touching anything, on every filesystem, so
        // a bundle directory also stays safe to copy onto a
        // case-insensitive one. Failing to list the destination
        // refuses too: without the listing, no variant can be
        // ruled out.
        let entries = fs::read_dir(root).map_err(|e| {
            ExportError::Internal(format!("failed to read export directory {dir}: {e}"))
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                ExportError::Internal(format!("failed to read export directory {dir}: {e}"))
            })?;
            let entry_name = entry.file_name().to_string_lossy().into_owned();
            let folded = entry_name.trim_end_matches(['.', ' ']);
            if let Some(bundle_name) = BUNDLE_FILE_NAMES
                .iter()
                .find(|name| bundle_file_name_collides(folded, name))
                && entry_name != *bundle_name
            {
                return Err(ExportError::Internal(format!(
                    "export directory {dir} holds {entry_name}, which collides with                      bundle file {bundle_name} on a case-insensitive filesystem;                      refusing to replace it"
                )));
            }
        }
    }

    let Some(file_name) = file_name else {
        return install_bundle_in_place(bundle, root, dir);
    };
    if dest_is_symlink {
        return install_bundle_in_place(bundle, root, dir);
    }

    let parent = match root.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent).map_err(|e| {
        ExportError::Internal(format!("failed to create export directory {dir}: {e}"))
    })?;
    // Stage beside the destination so the swap renames stay on one
    // filesystem. If the parent refuses staging but the destination
    // itself is writable, fall back to staging inside it.
    let staging = match create_unique_bundle_dir(parent, &file_name, "staging") {
        Ok(path) => path,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            return install_bundle_in_place(bundle, root, dir);
        }
        Err(e) => {
            return Err(ExportError::Internal(format!(
                "failed to create export staging directory in {}: {e}",
                parent.display()
            )));
        }
    };
    let names = match write_bundle_into(bundle, &staging) {
        Ok(names) => names,
        Err(e) => {
            let _ = remove_bundle_dir_all(&staging);
            return Err(e);
        }
    };
    // Preserve the destination directory's permissions across the
    // swap. The staging directory additionally gets owner-write so
    // unrelated entries can be carried into it even when the
    // destination directory itself is read-only; the exact mode is
    // restored once the swap completes.
    #[cfg(unix)]
    let dest_permissions = match fs::metadata(root) {
        Ok(md) => {
            use std::os::unix::fs::PermissionsExt;
            let permissions = md.permissions();
            let staging_permissions = fs::Permissions::from_mode(permissions.mode() | 0o200);
            if let Err(e) = fs::set_permissions(&staging, staging_permissions) {
                let _ = remove_bundle_dir_all(&staging);
                return Err(ExportError::Internal(format!(
                    "failed to set export directory permissions for {dir}: {e}"
                )));
            }
            Some(permissions)
        }
        Err(_) => None,
    };
    swap_staged_bundle(&staging, root, parent, &file_name)?;
    #[cfg(unix)]
    if let Some(permissions) = dest_permissions {
        fs::set_permissions(root, permissions).map_err(|e| {
            ExportError::Internal(format!(
                "export bundle installed in {dir}; failed to restore                  destination directory permissions: {e}"
            ))
        })?;
    }
    Ok(names
        .iter()
        .map(|name| root.join(name).to_string_lossy().into_owned())
        .collect())
}

/// Swap a staged bundle into place: previous destination aside,
/// staged bundle in, unrelated entries carried over, old bundle
/// deleted. The crash window is the gap between the two renames —
/// the destination is briefly absent and the previous bundle sits at
/// the aside path — after the second rename the new bundle is
/// complete at the destination. No fsync is performed, so power-loss
/// durability is unchanged from the previous in-place writer.
fn swap_staged_bundle(
    staging: &std::path::Path,
    root: &std::path::Path,
    parent: &std::path::Path,
    file_name: &str,
) -> Result<(), ExportError> {
    use std::fs;

    match fs::symlink_metadata(root) {
        // Fresh destination: one rename, the bundle appears complete.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return fs::rename(staging, root).map_err(|e| {
                let _ = remove_bundle_dir_all(staging);
                ExportError::Internal(format!(
                    "failed to install export bundle at {}: {e}",
                    root.display()
                ))
            });
        }
        Ok(_) => {}
        Err(e) => {
            let _ = remove_bundle_dir_all(staging);
            return Err(ExportError::Internal(format!(
                "failed to install export bundle at {}: {e}",
                root.display()
            )));
        }
    }

    let aside = unique_bundle_path(parent, file_name, "previous");
    if let Err(e) = fs::rename(root, &aside) {
        let _ = remove_bundle_dir_all(staging);
        return Err(ExportError::Internal(format!(
            "failed to move previous export directory {} aside: {e}",
            root.display()
        )));
    }
    if let Err(e) = fs::rename(staging, root) {
        // Roll the previous bundle back into place.
        return Err(match fs::rename(&aside, root) {
            Ok(()) => {
                let _ = remove_bundle_dir_all(staging);
                ExportError::Internal(format!(
                    "failed to install export bundle at {}: {e}",
                    root.display()
                ))
            }
            Err(rollback) => ExportError::Internal(format!(
                "failed to install export bundle at {}: {e}; previous bundle \
                 preserved at {} (rollback failed: {rollback})",
                root.display(),
                aside.display()
            )),
        });
    }

    // The new bundle is installed. Carry over entries that are not
    // bundle files, then delete the old bundle. Any failure here
    // leaves the aside directory in place and names it, so nothing
    // is silently lost. Renaming entries out of the aside directory
    // needs owner-write on it even when the destination directory
    // mode was read-only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(md) = fs::metadata(&aside) {
            let _ = fs::set_permissions(
                &aside,
                fs::Permissions::from_mode(md.permissions().mode() | 0o200),
            );
        }
    }
    let preserved = |detail: String| {
        ExportError::Internal(format!(
            "export bundle installed at {}; {detail}; previous directory \
             preserved at {}",
            root.display(),
            aside.display()
        ))
    };
    match fs::symlink_metadata(&aside) {
        Ok(md) if md.is_dir() => {
            let entries = fs::read_dir(&aside)
                .map_err(|e| preserved(format!("failed to read previous directory: {e}")))?;
            for entry in entries {
                let entry = entry
                    .map_err(|e| preserved(format!("failed to read previous directory: {e}")))?;
                let name = entry.file_name();
                if BUNDLE_FILE_NAMES
                    .iter()
                    .any(|bundle_name| *bundle_name == name.to_string_lossy())
                {
                    continue;
                }
                let target = root.join(&name);
                if fs::symlink_metadata(&target).is_ok() {
                    return Err(preserved(format!(
                        "unrelated entry {} also exists in the new bundle",
                        name.to_string_lossy()
                    )));
                }
                fs::rename(entry.path(), &target).map_err(|e| {
                    preserved(format!(
                        "failed to preserve unrelated entry {}: {e}",
                        name.to_string_lossy()
                    ))
                })?;
            }
            remove_bundle_dir_all(&aside)
                .map_err(|e| preserved(format!("failed to remove previous bundle: {e}")))
        }
        // The destination changed under us into a file or symlink:
        // remove the link/file itself, never follow it.
        Ok(_) => fs::remove_file(&aside)
            .map_err(|e| preserved(format!("failed to remove previous bundle: {e}"))),
        Err(e) => Err(preserved(format!(
            "previous directory vanished before cleanup: {e}"
        ))),
    }
}

/// Stage inside the destination and install file by file, for
/// destinations that cannot be directory-swapped (symlink, no file
/// name, unwritable parent). A failure while staging still leaves
/// the previous bundle untouched; a failure mid-install leaves
/// partial sections with no metadata marker, as the previous
/// in-place writer did.
fn install_bundle_in_place(
    bundle: &AnalyticsBundle,
    root: &std::path::Path,
    dir: &str,
) -> Result<Vec<String>, ExportError> {
    use std::fs;

    fs::create_dir_all(root).map_err(|e| {
        ExportError::Internal(format!("failed to create export directory {dir}: {e}"))
    })?;
    let staging = create_unique_bundle_dir(root, "bundle", "staging").map_err(|e| {
        ExportError::Internal(format!(
            "failed to create export staging directory in {dir}: {e}"
        ))
    })?;
    let names = match write_bundle_into(bundle, &staging) {
        Ok(names) => names,
        Err(e) => {
            let _ = remove_bundle_dir_all(&staging);
            return Err(e);
        }
    };
    // Marker last; remove the previous marker first so a refused
    // install leaves no completeness marker beside partial sections.
    let install = (|| -> Result<(), ExportError> {
        remove_stale_bundle_file(&root.join("metadata.json"), "metadata.json")?;
        for name in names.iter().skip(1) {
            fs::rename(staging.join(name), root.join(name)).map_err(|e| {
                ExportError::Internal(format!("failed to install {name} in {dir}: {e}"))
            })?;
        }
        for name in BUNDLE_FILE_NAMES.iter().skip(1) {
            if !names.iter().any(|written| written == name) {
                remove_stale_bundle_file(&root.join(name), name)?;
            }
        }
        fs::rename(staging.join("metadata.json"), root.join("metadata.json"))
            .map_err(|e| ExportError::Internal(format!("failed to write metadata.json: {e}")))?;
        Ok(())
    })();
    let cleanup = remove_bundle_dir_all(&staging);
    match (install, cleanup) {
        (Ok(()), Ok(())) => Ok(names
            .iter()
            .map(|name| root.join(name).to_string_lossy().into_owned())
            .collect()),
        (Ok(()), Err(e)) => Err(ExportError::Internal(format!(
            "export bundle installed in {dir}; failed to remove staging \
             directory {}: {e}",
            staging.display()
        ))),
        (Err(e), _) => Err(e),
    }
}

/// A collision-resistant sibling path for staging/aside directories.
fn unique_bundle_path(parent: &std::path::Path, base: &str, kind: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    // Keep the component well under filename length limits even when
    // the destination directory name is long.
    let base: String = base.chars().take(64).collect();
    let mut candidate = parent.to_path_buf();
    for _ in 0..64 {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        candidate = parent.join(format!(
            ".{base}.kasirmu-export-{kind}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        if matches!(
            std::fs::symlink_metadata(&candidate),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound
        ) {
            break;
        }
    }
    candidate
}

/// Create a unique staging directory under `parent`.
fn create_unique_bundle_dir(
    parent: &std::path::Path,
    base: &str,
    kind: &str,
) -> std::io::Result<std::path::PathBuf> {
    for _ in 0..16 {
        let candidate = unique_bundle_path(parent, base, kind);
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate a unique export staging directory",
    ))
}

/// Remove a staging/aside directory tree. The top directory may
/// carry a read-only destination mode, so owner-write is restored
/// first (unix); nested entries are bundle files or carried-over
/// entries' remains, never followed symlinks.
fn remove_bundle_dir_all(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(md) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(
                path,
                std::fs::Permissions::from_mode(md.permissions().mode() | 0o200),
            );
        }
    }
    std::fs::remove_dir_all(path)
}

/// Stage a complete bundle in an existing empty directory, returning
/// the file names written, metadata first. metadata.json is written
/// last: it is the bundle's completeness marker, so a staged
/// directory holding it beside the section CSVs is a complete export.
fn write_bundle_into(
    bundle: &AnalyticsBundle,
    root: &std::path::Path,
) -> Result<Vec<String>, ExportError> {
    use std::fs;
    use std::io::BufWriter;

    let mut files: Vec<String> = Vec::new();

    let create_writer = |name: &str| -> Result<(BufWriter<fs::File>, String), ExportError> {
        let path = root.join(name);
        let file = fs::File::create(&path)
            .map_err(|e| ExportError::Internal(format!("failed to create {name}: {e}")))?;
        let writer = BufWriter::new(file);
        Ok((writer, name.to_string()))
    };

    // Serialize the marker up front so a serialization failure
    // refuses before any section is staged; it is written last,
    // after every section (see below).
    let meta_json = serde_json::to_string_pretty(&bundle.metadata)
        .map_err(|e| ExportError::Internal(format!("failed to serialize metadata: {e}")))?;
    let meta_path = root.join("metadata.json");

    // One CSV per non-empty report section. Rows stream into the
    // BufWriter one at a time (O-L04: no unbounded accumulation);
    // `write_csv_section` owns the header/row/flush error mapping so
    // a failed write in any section refuses the whole export instead
    // of listing a truncated file as complete.
    if !bundle.daily_revenue.is_empty() {
        let (mut w, file_name) = create_writer("daily_revenue.csv")?;
        write_csv_section(
            &mut w,
            b"date,total_minor,currency,sale_count,cogs_minor,gross_profit_minor,gross_margin_percent,refund_minor,net_revenue_minor\n",
            bundle.daily_revenue.iter().map(|r| {
                vec![
                    r.date.clone(),
                    r.total_minor.to_string(),
                    r.currency.clone(),
                    r.sale_count.to_string(),
                    r.cogs_minor.to_string(),
                    r.gross_profit_minor.to_string(),
                    format!("{:.2}", r.gross_margin_percent),
                    r.refund_minor.to_string(),
                    r.net_revenue_minor.to_string(),
                ]
            }),
        )?;
        files.push(file_name);
    }

    if !bundle.weekly_revenue.is_empty() {
        let (mut w, file_name) = create_writer("weekly_revenue.csv")?;
        write_csv_section(
            &mut w,
            b"week_start,total_minor,currency,sale_count,cogs_minor,gross_profit_minor,gross_margin_percent,refund_minor,net_revenue_minor\n",
            bundle.weekly_revenue.iter().map(|r| {
                vec![
                    r.week_start.clone(),
                    r.total_minor.to_string(),
                    r.currency.clone(),
                    r.sale_count.to_string(),
                    r.cogs_minor.to_string(),
                    r.gross_profit_minor.to_string(),
                    format!("{:.2}", r.gross_margin_percent),
                    r.refund_minor.to_string(),
                    r.net_revenue_minor.to_string(),
                ]
            }),
        )?;
        files.push(file_name);
    }

    if !bundle.monthly_revenue.is_empty() {
        let (mut w, file_name) = create_writer("monthly_revenue.csv")?;
        write_csv_section(
            &mut w,
            b"month,total_minor,currency,sale_count,cogs_minor,gross_profit_minor,gross_margin_percent,refund_minor,net_revenue_minor\n",
            bundle.monthly_revenue.iter().map(|r| {
                vec![
                    r.month.clone(),
                    r.total_minor.to_string(),
                    r.currency.clone(),
                    r.sale_count.to_string(),
                    r.cogs_minor.to_string(),
                    r.gross_profit_minor.to_string(),
                    format!("{:.2}", r.gross_margin_percent),
                    r.refund_minor.to_string(),
                    r.net_revenue_minor.to_string(),
                ]
            }),
        )?;
        files.push(file_name);
    }

    if !bundle.top_products.is_empty() {
        let (mut w, file_name) = create_writer("top_products.csv")?;
        write_csv_section(
            &mut w,
            b"currency,sku,name,total_qty,total_minor,product_id,cogs_minor,gross_profit_minor,gross_margin_percent\n",
            bundle.top_products.iter().map(|r| {
                vec![
                    r.currency.clone(),
                    r.sku.clone(),
                    r.name.clone(),
                    r.total_qty.to_string(),
                    r.total_minor.to_string(),
                    r.product_id.clone(),
                    r.cogs_minor.to_string(),
                    r.gross_profit_minor.to_string(),
                    format!("{:.2}", r.gross_margin_percent),
                ]
            }),
        )?;
        files.push(file_name);
    }

    if !bundle.hourly_heatmap.is_empty() {
        let (mut w, file_name) = create_writer("hourly_heatmap.csv")?;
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
        files.push(file_name);
    }

    if !bundle.category_breakdown.is_empty() {
        let (mut w, file_name) = create_writer("category_breakdown.csv")?;
        write_csv_section(
            &mut w,
            b"currency,category_name,total_minor,sale_count,percentage,category_id\n",
            bundle.category_breakdown.iter().map(|r| {
                vec![
                    r.currency.clone(),
                    r.category_name.clone(),
                    r.total_minor.to_string(),
                    r.sale_count.to_string(),
                    format!("{:.1}", r.percentage),
                    r.category_id.clone().unwrap_or_default(),
                ]
            }),
        )?;
        files.push(file_name);
    }

    if !bundle.low_stock_alerts.is_empty() {
        let (mut w, file_name) = create_writer("low_stock_alerts.csv")?;
        write_csv_section(
            &mut w,
            b"product_id,sku,name,current_qty,threshold,currency,price_minor,cost_minor\n",
            bundle.low_stock_alerts.iter().map(|r| {
                vec![
                    r.product_id.clone(),
                    r.sku.clone(),
                    r.name.clone(),
                    r.current_qty.to_string(),
                    r.threshold.to_string(),
                    r.currency.clone(),
                    r.price_minor.to_string(),
                    r.cost_minor.to_string(),
                ]
            }),
        )?;
        files.push(file_name);
    }

    // Category popularity (one row per top product, category context repeated)
    if !bundle.category_popularity.is_empty() {
        let (mut w, file_name) = create_writer("category_popularity.csv")?;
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
        files.push(file_name);
    }

    // Category demand forecast
    if !bundle.category_forecast.is_empty() {
        let (mut w, file_name) = create_writer("category_forecast.csv")?;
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
        files.push(file_name);
    }

    if !bundle.active_stock_alerts.is_empty() {
        let (mut w, file_name) = create_writer("active_stock_alerts.csv")?;
        write_csv_section(
            &mut w,
            b"id,threshold_id,product_id,location_id,current_qty,threshold,status,triggered_at,product_sku,product_name,acknowledged_at,resolved_at,acknowledged_by\n",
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
                    r.acknowledged_at.clone().unwrap_or_default(),
                    r.resolved_at.clone().unwrap_or_default(),
                    r.acknowledged_by.clone().unwrap_or_default(),
                ]
            }),
        )?;
        files.push(file_name);
    }

    // Completeness marker last; returned first to keep the
    // established file-list order.
    fs::write(&meta_path, meta_json)
        .map_err(|e| ExportError::Internal(format!("failed to write metadata.json: {e}")))?;
    files.insert(0, "metadata.json".to_string());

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
/// Column names are validated against a per-dataset whitelist — an
/// unrecognized column refuses the request. This prevents SQL injection
/// while allowing flexible column selection from predefined options. A
/// date bound on a dataset with no date filter likewise refuses, rather
/// than returning the whole table under a date-scoped request.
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
    // a column the dataset lacks got `Ok` with `columns: ["id"]` —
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

    // A bound this dataset cannot apply must refuse, not vanish:
    // inventory/staff/tax_rates have no date filter, so honouring
    // neither bound returned the whole table under a request that
    // reads as date-scoped -- silent widening, the BR-C3 shape, and
    // the opposite of the unknown-column refusal above. The UI sends
    // null bounds for these datasets, so only a caller naming a
    // window it cannot get is refused, with the bound named.
    if !dataset.has_date_filter
        && let Some(field) = if req.start_date.is_some() {
            Some("start_date")
        } else if req.end_date.is_some() {
            Some("end_date")
        } else {
            None
        }
    {
        return Err(ExportError::Validation {
            field,
            message: format!(
                "dataset '{}' has no date filter; remove {field} instead of                  exporting the whole table as if it were date-scoped",
                req.dataset
            ),
        }
        .into());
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
        // An inverted range matches nothing by construction, so it
        // would return an empty report that reads as "no rows in
        // range" rather than naming the caller's typo — the CLI and
        // API report doors refuse it, and this door must not be the
        // twin that silently empties. Both bounds just passed
        // `check_date_bound`, so they are `YYYY-MM-DD` and compare
        // correctly as strings; equal bounds stay a single-day report.
        if let (Some(start), Some(end)) = (req.start_date.as_deref(), req.end_date.as_deref())
            && start > end
        {
            return Err(ExportError::Validation {
                field: "start_date",
                message: format!("start_date {start} is after end_date {end}"),
            }
            .into());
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
                // Adjacent to the total it denominates: sales are
                // per-currency (REP-06), so total_minor without its
                // currency mixes denominations in one report.
                ("currency", "Currency"),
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
                // Adjacent to the price it denominates: products carry
                // their own currency, so price_minor alone mixes
                // denominations in one report (twin of the sales fix).
                ("currency", "Currency"),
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
                // Adjacent to the total it denominates: customers carry
                // their own currency, so total_spent_minor alone mixes
                // denominations in one report (twin of the sales fix).
                ("currency", "Currency"),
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
