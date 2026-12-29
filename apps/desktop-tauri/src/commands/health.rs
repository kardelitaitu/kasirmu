//! Health-check commands used by the front-end's startup smoke test and
//! the About dialog. No state required.

// Wave F: the bodies moved to kasirmu_bridge::health. The compile-time identity
// constants (env!/option_env!) are resolved HERE — they are per-crate, and
// threading them keeps the About dialog answering with the desktop shell's
// values. The runtime host probes live in the bridge verbatim.

use tauri::{Manager, State};

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::diagnostics::{CrashReport, DiagnosticExportResult};
pub use kasirmu_bridge::health::{StorageHealthResult, VersionInfo};

/// Liveness probe. Returns `Ok("pong")` if the Tauri runtime is alive.
#[tauri::command]
#[specta::specta]
pub async fn ping() -> Result<String, AppError> {
    kasirmu_bridge::health::ping().await.map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
/// Version.
pub async fn version() -> Result<VersionInfo, AppError> {
    kasirmu_bridge::health::version(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_RUST_VERSION"),
        option_env!("TARGET").unwrap_or("unknown"),
    )
    .await
    .map_err(Into::into)
}

/// Version info resolved from a session token. ADR #7.
/// Validates the session token and returns the same compile-time version info.
#[tauri::command]
#[specta::specta]
pub async fn version_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<VersionInfo, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::health::version_scoped(
        &ctx,
        &session_token,
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_RUST_VERSION"),
        option_env!("TARGET").unwrap_or("unknown"),
    )
    .await
    .map_err(Into::into)
}

/// Get the stable device identifier (hostname) for terminal binding.
///
/// Reads `COMPUTERNAME` on Windows, `HOSTNAME` on Unix, or falls back
/// to `"unknown-device"`. This is used by WorkspaceContext to populate
/// the `terminal_id` field when creating session tokens (ADR #7).
#[tauri::command]
#[specta::specta]
pub async fn get_device_id() -> Result<String, AppError> {
    kasirmu_bridge::health::get_device_id()
        .await
        .map_err(Into::into)
}

/// Get the local IP address of the machine.
#[tauri::command]
#[specta::specta]
pub async fn get_local_ip() -> Result<String, AppError> {
    kasirmu_bridge::health::get_local_ip()
        .await
        .map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
/// Check storage capacity and low space warning.
pub async fn get_storage_health(
    state: State<'_, AppState>,
) -> Result<StorageHealthResult, AppError> {
    kasirmu_bridge::health::get_storage_health(&state.db_path)
        .await
        .map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
/// Export comprehensive diagnostic archive (.zip) containing system telemetry,
/// sync status, and sanitized logs.
pub async fn export_diagnostics(
    session_token: String,
    output_path: String,
    state: State<'_, AppState>,
) -> Result<DiagnosticExportResult, AppError> {
    let ctx = state.bridge_ctx();
    let db_path = &state.db_path;
    // Resolved once at startup (state.rs `new`) instead of from a concrete
    // `AppHandle` here: an `AppHandle<MockRuntime>` cannot satisfy the real
    // handle type, which kept this door — and its refusals — undriveable.
    let log_dir = state.log_dir.clone();
    kasirmu_bridge::diagnostics::export_diagnostics(
        &ctx,
        &session_token,
        &output_path,
        db_path,
        log_dir.as_deref(),
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_RUST_VERSION"),
        option_env!("TARGET").unwrap_or("unknown"),
    )
    .await
    .map_err(Into::into)
}

#[tauri::command]
#[specta::specta]
/// Record fatal frontend or runtime crash telemetry report without sensitive PII.
pub async fn record_crash_report(
    report: CrashReport,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let log_dir = state.log_dir.clone();
    kasirmu_bridge::diagnostics::record_crash_report(log_dir.as_deref(), report)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
