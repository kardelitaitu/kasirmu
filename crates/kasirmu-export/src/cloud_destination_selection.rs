//! Report selection for cloud warehouse export: which sections of an
//! analytics bundle the operator's configuration allows to leave.
//!
//! Split out of `cloud_destination.rs` when honouring the selection
//! pushed that file over the per-file production line budget.

use super::{CloudExportConfig, bundle_to_ndjson};
use crate::ExportError;

/// Report types a cloud export can carry, in bundle order: the
/// `report_type` stamps `bundle_to_ndjson` writes, so the selection
/// vocabulary and the wire vocabulary cannot drift apart.
pub(super) const CLOUD_REPORT_TYPES: [&str; 10] = [
    "daily_revenue",
    "weekly_revenue",
    "monthly_revenue",
    "top_products",
    "hourly_heatmap",
    "category_breakdown",
    "low_stock_alerts",
    "active_stock_alerts",
    "category_popularity",
    "category_forecast",
];

/// Rows the configured selection allows to leave for the warehouse.
///
/// `include_all_reports` carries every report and `report_types` is
/// then inert, as documented on `CloudExportConfig`. Otherwise the
/// selection must name at least one known report: an empty or unknown
/// selection refuses before any login, rather than silently exporting
/// everything (the pre-fix behaviour, which never read either field)
/// or nothing. Unselected sections are cleared from a clone, so the
/// caller's bundle is untouched.
pub(super) fn selected_report_rows(
    bundle: &crate::AnalyticsBundle,
    config: &CloudExportConfig,
) -> Result<Vec<serde_json::Value>, ExportError> {
    if config.include_all_reports {
        return bundle_to_ndjson(bundle);
    }
    if config.report_types.is_empty() {
        return Err(ExportError::Validation {
            field: "report_types",
            message: "select at least one report type, or include all reports".into(),
        });
    }
    for requested in &config.report_types {
        if !CLOUD_REPORT_TYPES.contains(&requested.as_str()) {
            return Err(ExportError::Validation {
                field: "report_types",
                message: format!(
                    "{requested:?} is not a report type; supported: {}",
                    CLOUD_REPORT_TYPES.join(", ")
                ),
            });
        }
    }
    let mut filtered = bundle.clone();
    for report_type in CLOUD_REPORT_TYPES {
        if config.report_types.iter().any(|t| t == report_type) {
            continue;
        }
        match report_type {
            "daily_revenue" => filtered.daily_revenue.clear(),
            "weekly_revenue" => filtered.weekly_revenue.clear(),
            "monthly_revenue" => filtered.monthly_revenue.clear(),
            "top_products" => filtered.top_products.clear(),
            "hourly_heatmap" => filtered.hourly_heatmap.clear(),
            "category_breakdown" => filtered.category_breakdown.clear(),
            "low_stock_alerts" => filtered.low_stock_alerts.clear(),
            "active_stock_alerts" => filtered.active_stock_alerts.clear(),
            "category_popularity" => filtered.category_popularity.clear(),
            _ => filtered.category_forecast.clear(),
        }
    }
    bundle_to_ndjson(&filtered)
}
