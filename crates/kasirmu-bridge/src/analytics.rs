//! Analytics bridge module (Wave E).
//!
//! Bodies extracted verbatim from
//! apps/desktop-tauri/src/commands/analytics.rs (Wave E slice E8). The
//! only rewrites are mechanical: `state.*` → `ctx.*` and `AppError::` →
//! `BridgeError::`. Gate order (session resolve → scope-aware gate →
//! global name-map block → store open) and SQL are byte-identical.

use std::collections::HashMap;

use serde::Serialize;

use kasirmu_core::db::Store;
use kasirmu_core::db::analytics::SaleCurrencyTotal;
use kasirmu_core::permissions;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Completed-sale totals for one currency.
///
/// `sale_total_minor` is in `currency` minor units, so entries with different
/// currencies are not addable (ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01).
#[derive(Debug, Serialize, specta::Type)]
pub struct SaleCurrencyTotalDto {
    /// ISO-4217 code of the sales folded into this entry.
    pub currency: String,
    /// Completed sales in this currency.
    pub sale_count: i64,
    /// Sum of `sales.total_minor` for those sales.
    pub sale_total_minor: i64,
}

/// Per-staff analytics row as seen by the front-end.
#[derive(Debug, Serialize, specta::Type)]
pub struct StaffAnalyticsDto {
    /// Staff member id (cashier).
    pub user_id: String,
    /// Display name resolved from the global identity DB.
    pub display_name: String,
    /// Number of shifts opened in the range.
    pub shift_count: i64,
    /// Number of those shifts closed.
    pub closed_shift_count: i64,
    /// Sum of shift `total_sales_minor` in the range.
    pub shift_sales_minor: i64,
    /// Number of completed sales in the range.
    pub sale_count: i64,
    /// Completed-sale totals, one entry per currency, sorted by currency.
    ///
    /// A list, not a scalar: `sales.total_minor` lives in each sale's own
    /// currency, so a single sum across currencies would be a unit error.
    pub sale_totals_by_currency: Vec<SaleCurrencyTotalDto>,
}

/// Per-day series row for one staff member.
#[derive(Debug, Serialize, specta::Type)]
pub struct StaffAnalyticsDailyDto {
    /// `YYYY-MM-DD`.
    pub day: String,
    /// Completed sales attributed to the staff member that day.
    pub sale_count: i64,
    /// Completed-sale totals for the day, one entry per currency.
    pub sale_totals_by_currency: Vec<SaleCurrencyTotalDto>,
    /// Shifts opened that day.
    pub shift_count: i64,
    /// Sum of `shifts.total_sales_minor` for those shifts.
    pub shift_sales_minor: i64,
}

/// Map core currency totals onto the wire DTO (order preserved: sorted by
/// currency by the core query layer).
fn map_currency_totals(totals: Vec<SaleCurrencyTotal>) -> Vec<SaleCurrencyTotalDto> {
    totals
        .into_iter()
        .map(|t| SaleCurrencyTotalDto {
            currency: t.currency,
            sale_count: t.sale_count,
            sale_total_minor: t.sale_total_minor,
        })
        .collect()
}

/// Per-staff shift + sales summary for the session's store over `[from, to]`.
pub async fn get_staff_analytics_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    from: String,
    to: String,
) -> Result<Vec<StaffAnalyticsDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::ANALYTICS_VIEW)
        .await?;

    let rows = {
        let conn = ctx
            .db_manager
            .open_store(&session.store_id)
            .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        let store = Store::new(&db);
        store.staff_analytics_summary(&from, &to)?
    };

    // O-M19: Resolve staff display names for ONLY the user IDs present in the summary
    // instead of loading the full global user table into memory.
    let user_ids: Vec<&str> = rows.iter().map(|r| r.user_id.as_str()).collect();
    let display_names: HashMap<String, String> = if user_ids.is_empty() {
        HashMap::new()
    } else {
        let global_db = ctx.lock_global().await;
        let global_store = Store::new(&global_db);
        global_store.get_user_display_names_batch(&user_ids)?
    };

    Ok(rows
        .into_iter()
        .map(|r| StaffAnalyticsDto {
            user_id: r.user_id.clone(),
            display_name: display_names.get(&r.user_id).cloned().unwrap_or_else(|| {
                // A user row can be deleted while shifts/sales survive; show
                // the id rather than leaking a fabricated name.
                r.user_id.clone()
            }),
            shift_count: r.shift_count,
            closed_shift_count: r.closed_shift_count,
            shift_sales_minor: r.shift_sales_minor,
            sale_count: r.sale_count,
            sale_totals_by_currency: map_currency_totals(r.sale_totals_by_currency),
        })
        .collect())
}

/// Per-day shift + sales series for one staff member over `[from, to]`.
pub async fn get_staff_analytics_daily_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    user_id: String,
    from: String,
    to: String,
) -> Result<Vec<StaffAnalyticsDailyDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::ANALYTICS_VIEW)
        .await?;

    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let rows = store.staff_analytics_daily(&user_id, &from, &to)?;
    drop(db);

    Ok(rows
        .into_iter()
        .map(|r| StaffAnalyticsDailyDto {
            day: r.day,
            sale_count: r.sale_count,
            sale_totals_by_currency: map_currency_totals(r.sale_totals_by_currency),
            shift_count: r.shift_count,
            shift_sales_minor: r.shift_sales_minor,
        })
        .collect())
}

#[cfg(test)]
#[path = "analytics_tests.rs"]
mod analytics_tests;
