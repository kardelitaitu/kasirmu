//! Sales history and report commands: list, get, export summaries.
//!
//! These commands provide read-only access to completed sales and
//! aggregate report data for the dashboard, history screens, and
//! end-of-day reporting.
//!
//! The bodies live in the headless `kasirmu_bridge::history` module,
//! exactly as on desktop. This shell used to carry tablet-native
//! copies of the list, export and e-Faktur doors, and the copies had
//! drifted: the list door read its tier window from the wall clock
//! (`effective_tier`) where the bridge reads the monotonic licence
//! ledger (`effective_tier_for_connection`, MSL-36), so a clock
//! rollback could re-open a lapsed paid history window on the tablet
//! alone; and its local `SaleListItem` DTO carried neither the frozen
//! receipt hierarchy code nor the DJP e-Faktur string the bridge
//! batch-attaches to every row, so a stamped sale listed on the
//! tablet showed neither. Delegating closes both drifts and banks
//! the duplicated bodies against the shell ceiling.
//!
//! Each door still names its permission locally before delegating
//! (the bridge re-checks it): the tablet gate census and the UI
//! export-permission drift pin read the gate from this file, the
//! same reason `export_eod_report_scoped` already named its gate
//! here while delegating.

use tauri::{State, command};

use kasirmu_core::db::faktur_pajak::FakturPajakInfo;
use kasirmu_core::db::{DailySummaryRow, SalesByHourRow};
use kasirmu_core::permissions;

pub use kasirmu_bridge::history::{
    EodReport, PaymentBreakdown, SaleDetail, SaleListItem, SaleListResponse, StampFakturPajakArgs,
};

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;

/// Session-scoped variant of `list_sales`.
///
/// R3: `limit` and `offset` are **optional and additive**, mirroring
/// `list_products_scoped`. A caller that passes neither gets every sale in
/// the tier window. `sales_history_capped` is reported for the TIER
/// window, not the page, so a paged caller still sees the upgrade teaser.
/// The bridge pushes the bound down to the SQLite query.
#[command]
#[specta::specta]
pub async fn list_sales_scoped(
    session_token: String,
    limit: Option<u64>,
    offset: Option<u64>,
    state: State<'_, AppState>,
) -> Result<SaleListResponse, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SALES_VIEW).await?;
    let ctx = state.bridge_ctx();
    kasirmu_bridge::history::list_sales_scoped_bounded(&ctx, &session_token, limit, offset)
        .await
        .map_err(Into::into)
}

/// Session-scoped variant of `get_sale`.
#[command]
#[specta::specta]
pub async fn get_sale_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<SaleDetail>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::history::get_sale_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

/// Session-scoped variant of `export_daily_summary`.
#[command]
#[specta::specta]
pub async fn export_daily_summary_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<DailySummaryRow>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::REPORTS_EXPORT).await?;
    let ctx = state.bridge_ctx();
    kasirmu_bridge::history::export_daily_summary_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Session-scoped variant of `export_sales_by_hour`.
#[command]
#[specta::specta]
pub async fn export_sales_by_hour_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<SalesByHourRow>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::REPORTS_EXPORT).await?;
    let ctx = state.bridge_ctx();
    kasirmu_bridge::history::export_sales_by_hour_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Session-scoped variant of `export_eod_report`.
#[command]
#[specta::specta]
pub async fn export_eod_report_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<EodReport, AppError> {
    // The bridge re-checks this permission (F-017); naming it here keeps the
    // tablet command's gate visible to eodReportExportPermissionDrift, which
    // pins the route/command token mismatch.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::REPORTS_EXPORT).await?;
    let ctx = state.bridge_ctx();
    kasirmu_bridge::history::export_eod_report_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Stamp a DJP-approved NSFP onto a completed sale.
#[command]
#[specta::specta]
pub async fn stamp_faktur_pajak_scoped(
    session_token: String,
    args: StampFakturPajakArgs,
    state: State<'_, AppState>,
) -> Result<FakturPajakInfo, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SALES_PROCESS).await?;
    let ctx = state.bridge_ctx();
    kasirmu_bridge::history::stamp_faktur_pajak_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Create a Faktur Pengganti for an existing e-Faktur on a completed sale.
#[command]
#[specta::specta]
pub async fn create_faktur_pengganti_scoped(
    session_token: String,
    sale_id: String,
    state: State<'_, AppState>,
) -> Result<FakturPajakInfo, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SALES_PROCESS).await?;
    let ctx = state.bridge_ctx();
    kasirmu_bridge::history::create_faktur_pengganti_scoped(&ctx, &session_token, &sale_id)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
