//! Zero-MDR QRIS Notification Listener IPC commands (tablet shell).
//!
//! Status and simulation delegate to `kasirmu_bridge::qris_listener`, the
//! same bodies the desktop shell calls. This module used to duplicate both:
//! the status copy hardcoded `platform: "android"` with the listener
//! supported/enabled/connected on every build target (iOS and host tests
//! included), so the operator was told bank pushes would auto-confirm where
//! no listener exists; the simulate copy could drift from the bridge's
//! release refusal and parser defaults. One body, one behaviour.

use tauri::State;

use kasirmu_bridge::qris_listener::{
    QrisListenerStatusDto, QrisRecentPaymentDto, SimulateQrisNotificationArgs,
};
use kasirmu_core::permissions;

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;

/// Query status of the QRIS notification listener on Android.
#[tauri::command]
#[specta::specta]
pub async fn get_qris_listener_status_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<QrisListenerStatusDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::qris_listener::get_qris_listener_status_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Open Android Notification Listener system settings.
#[tauri::command]
#[specta::specta]
pub async fn open_qris_listener_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SALES_PROCESS).await?;

    Ok(())
}

/// Simulate an incoming bank push notification for test / development.
#[tauri::command]
#[specta::specta]
pub async fn simulate_qris_notification_scoped(
    session_token: String,
    args: SimulateQrisNotificationArgs,
    state: State<'_, AppState>,
) -> Result<Option<QrisRecentPaymentDto>, AppError> {
    let ctx = state.bridge_ctx();
    let result = kasirmu_bridge::qris_listener::simulate_qris_notification_scoped(
        &ctx,
        &session_token,
        args,
    )
    .await
    .map_err(AppError::from)?;

    // Routed through the injected EventSink, not a raw AppHandle: the seam is what
    // keeps a second shell bindable (R10 #3), and `bridge_ctx()` already builds the
    // sink from the state's app handle. A raw `app_handle.emit` here was a new
    // blocking finding in verify-architecture-boundaries.
    if let (Some(emitter), Some(payment)) = (ctx.emitter.as_ref(), result.as_ref()) {
        emitter.emit(
            "kasirmu:qrisPaymentNotification",
            serde_json::to_value(payment).unwrap_or(serde_json::Value::Null),
        );
    }

    Ok(result)
}

#[cfg(test)]
#[path = "qris_listener_tests.rs"]
mod tests;
