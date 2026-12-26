//! Email report commands — send test reports and manage SMTP config.
//!
//! These commands allow the settings UI to validate SMTP connectivity
//! by sending a test report email immediately.

// Wave F: the bodies moved to kasirmu_bridge::email. The unscoped
// get_report_schedule door was deleted in the Wave 5 census; the scoped
// sibling gates REPORTS_SCHEDULE first and then delegates in the bridge.
use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

/// Send a test report email using the currently configured SMTP
/// settings and report schedule.
///
/// Uses [`kasirmu_core::export::email_sender::generate_filtered_report_email`]
/// so that the user's report_type checkbox selections are respected.
///
/// # Returns
///
/// A success message string on completion, or an [`AppError`] on
/// failure (invalid config, SMTP connection refused, etc.).
#[tauri::command]
#[specta::specta]
pub async fn send_test_report(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<String, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::email::send_test_report(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Save the report schedule configuration.
#[tauri::command]
#[specta::specta]
pub async fn save_report_schedule(
    session_token: String,
    state: State<'_, AppState>,
    config: kasirmu_core::export::ReportScheduleConfig,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::email::save_report_schedule(&ctx, &session_token, config)
        .await
        .map_err(Into::into)
}

/// Get the report schedule (REPORTS_SCHEDULE).
#[tauri::command]
#[specta::specta]
pub async fn get_report_schedule_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::export::ReportScheduleConfig, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::email::get_report_schedule_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}
