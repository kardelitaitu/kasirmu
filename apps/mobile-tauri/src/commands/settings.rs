//! Settings Tauri commands: get and persist settings (receipts, store
//! settings, hardware profiles, credit rules, and key-value pairs).
//!
//! Every body is a thin shim over `kasirmu_bridge::settings` (the one
//! shared implementation, same as the desktop shell) — including the
//! user-preferences pair and `get_deployment_info`, which stayed
//! tablet-native until the registration-gate sweep learned to judge the
//! delegated bridge FUNCTION rather than its module. The preferences
//! twins gate nothing beyond the session (a caller's own UI
//! preferences), so they remain on the debt ledger after delegation;
//! no permission was added and none is claimed. `get_deployment_info`
//! now reports the bridge crate's `CARGO_PKG_VERSION` like the desktop
//! shell (both crates take the workspace version, so the value is
//! unchanged; the provenance fork is retired by ruling).
//!
//! Divergences the deletion adopted from the bridge, each pinned in
//! `settings_tests.rs`: the fifteen-key `HardwareSettingsDto` and the
//! canonical `hardware_profiles` read (the tablet DTO carried five keys
//! and silently dropped the rest of the renderer's payload, and its
//! write reset the other profile fields to defaults); the negative
//! credit-ceiling refusal; the live-session check on the deprecated
//! `set_setting` door (naming the owner was enough on the tablet copy);
//! actor-attributed audit rows and the named manager label on settings
//! writes; the `SettingsUpdated` publish on scoped writes. The scoped
//! enqueue queue rides `BridgeCtx::settings_enqueue`
//! (`GlobalQueue`, tenant = the session's store id): the tablet's
//! background sync daemon (`setup_daemons.rs`, 30s tick plus wakeup
//! nudge) drains the GLOBAL queue, so settings replication items are
//! offered there for the daemon to push.

use std::collections::HashMap;

use tauri::{State, command};

#[allow(unused_imports)] // sibling settings_tests.rs depends on it
use kasirmu_core::settings::IngestPolicy;
#[allow(unused_imports)] // sibling settings_tests.rs depends on it
use kasirmu_core::{Settings, Store};
#[allow(unused_imports)] // sibling settings_tests.rs depends on it
use serde::Serialize;

use crate::error::AppError;
use crate::state::AppState;

// The settings DTOs are defined in kasirmu_bridge::settings and
// re-exported here because they name the types in the command
// signatures below, which are the IPC wire surface the renderer invokes.
pub use kasirmu_bridge::settings::{
    CreditSaleDto, CreditSettingsDto, DeploymentInfo, GatewayStatusEntry, HardwareSettingsDto,
    ReceiptSettingsDto, StoreSettingsDto, UserPrefEntry,
};

// ── Test-seam adapters ──────────────────────────────────────────
// The sibling suite exercises these funnels directly; the bodies are
// the bridge's, converted to this shell's error type. Test-only: no
// production door calls them now that every command delegates.
#[cfg(test)]
mod test_seams {
    use super::*;

    // ── Test-seam adapters ──────────────────────────────────────────
    // The sibling suite exercises these funnels directly; the bodies are
    // the bridge's, converted to this shell's error type.

    pub(super) fn run_get_receipt_settings(
        conn: &rusqlite::Connection,
    ) -> Result<ReceiptSettingsDto, AppError> {
        Ok(kasirmu_bridge::settings::run_get_receipt_settings(conn)?)
    }

    pub(super) fn run_set_receipt_settings(
        conn: &rusqlite::Connection,
        args: &ReceiptSettingsDto,
    ) -> Result<(), AppError> {
        Ok(kasirmu_bridge::settings::run_set_receipt_settings(
            conn, args,
        )?)
    }

    pub(super) fn run_get_store_settings(
        conn: &rusqlite::Connection,
    ) -> Result<StoreSettingsDto, AppError> {
        Ok(kasirmu_bridge::settings::run_get_store_settings(conn)?)
    }

    pub(super) fn run_set_store_settings(
        conn: &rusqlite::Connection,
        args: &StoreSettingsDto,
    ) -> Result<(), AppError> {
        Ok(kasirmu_bridge::settings::run_set_store_settings(
            conn, args,
        )?)
    }

    pub(super) fn run_get_setting(
        conn: &rusqlite::Connection,
        key: &str,
    ) -> Result<Option<String>, AppError> {
        Ok(kasirmu_bridge::settings::run_get_setting(conn, key)?)
    }

    pub(super) fn run_set_setting(
        conn: &rusqlite::Connection,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<String, AppError> {
        Ok(kasirmu_bridge::settings::run_set_setting(
            conn,
            key,
            value,
            terminal_id,
        )?)
    }

    /// Enqueue one `settings.update` item on the given store queue, scoped
    /// to the `"default"` tenant. The egress gate lives in the bridge
    /// funnel; a refused key is warned about and skipped there.
    pub(super) fn enqueue_settings_update(
        store: &kasirmu_core::Store,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<(), AppError> {
        Ok(kasirmu_bridge::settings::enqueue_settings_updates(
            store,
            &HashMap::from([(key.to_string(), value.to_string())]),
            terminal_id,
            "default",
        )?)
    }
}
#[cfg(test)]
use test_seams::*;

fn app_data_dir(state: &AppState) -> std::path::PathBuf {
    state
        .db_path
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .to_path_buf()
}

// ── Receipt / store / credit settings ───────────────────────────

/// Get receipt settings resolved from a session token. ADR #7.
#[command]
#[specta::specta]
pub async fn get_receipt_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<ReceiptSettingsDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::get_receipt_settings_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Set receipt settings resolved from a session token. ADR #7.
#[command]
#[specta::specta]
pub async fn set_receipt_settings_scoped(
    session_token: String,
    args: ReceiptSettingsDto,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::set_receipt_settings_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Get store settings resolved from a session token. ADR #7.
#[command]
#[specta::specta]
pub async fn get_store_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<StoreSettingsDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::get_store_settings_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Set store settings resolved from a session token. ADR #7.
#[command]
#[specta::specta]
pub async fn set_store_settings_scoped(
    session_token: String,
    args: StoreSettingsDto,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::set_store_settings_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Get credit settings resolved from a session token. ADR #7.
#[command]
#[specta::specta]
pub async fn get_credit_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<CreditSettingsDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::get_credit_settings_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Set credit settings resolved from a session token. ADR #7. A
/// negative ceiling is refused by the bridge body: checkout enforces
/// the ceiling only above zero, so a negative value would silently
/// disable the control.
#[command]
#[specta::specta]
pub async fn set_credit_settings_scoped(
    session_token: String,
    args: CreditSettingsDto,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::set_credit_settings_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// List credit sales for the store resolved from a session token. ADR #7.
#[command]
#[specta::specta]
pub async fn list_credit_sales_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<CreditSaleDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::list_credit_sales_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Settle a credit sale resolved from a session token. ADR #7.
#[command]
#[specta::specta]
pub async fn settle_credit_scoped(
    session_token: String,
    sale_id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::settle_credit_scoped(&ctx, &session_token, &sale_id)
        .await
        .map_err(Into::into)
}

// ── Hardware settings (printer + scanner + scale + localPrefs) ───

/// Get hardware settings for the current terminal. The canonical
/// `hardware_profiles` row is authoritative; the JSON profile and the
/// legacy settings keys are one-time seeds (bridge body).
#[command]
#[specta::specta]
pub async fn get_hardware_settings(
    state: State<'_, AppState>,
) -> Result<HardwareSettingsDto, AppError> {
    let base_dir = app_data_dir(&state);
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::get_hardware_settings(&ctx, &base_dir)
        .await
        .map_err(Into::into)
}

/// Get hardware settings resolved from a session token. ADR #7.
#[command]
#[specta::specta]
pub async fn get_hardware_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<HardwareSettingsDto, AppError> {
    let base_dir = app_data_dir(&state);
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::get_hardware_settings_scoped(&ctx, &session_token, &base_dir)
        .await
        .map_err(Into::into)
}

/// Set hardware settings resolved from a session token. ADR #7.
/// Writes the full fifteen-key profile to the canonical DB row and
/// the JSON fallback, then live-reloads the hardware registry so test
/// prints and the cash drawer use the new settings immediately.
#[command]
#[specta::specta]
pub async fn set_hardware_settings_scoped(
    session_token: String,
    args: HardwareSettingsDto,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    let base_dir = app_data_dir(&state);
    kasirmu_bridge::settings::set_hardware_settings_scoped(
        &ctx,
        &session_token,
        args.clone(),
        &base_dir,
    )
    .await
    .map_err(AppError::from)?;

    let profile = platform_core::terminal_profile::TerminalProfile::from(args);
    let report = platform_startup::hardware::register_hardware(&state.registry, &profile).await;
    tracing::info!(%report, "tablet hardware registry live reload complete");

    Ok(())
}

// ── User preferences ─────────────────────────────────────────────

/// Get user preferences resolved from a session token. ADR #7.
/// Uses `session.user_id` for the preference lookup. Session-gated
/// only, in the bridge twin as here — the door stays on the
/// registration-gate debt ledger (see module doc).
#[command]
#[specta::specta]
pub async fn get_user_preferences_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<HashMap<String, String>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::get_user_preferences_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Set user preferences resolved from a session token. ADR #7.
/// Uses `session.user_id` for the preference write.
#[command]
#[specta::specta]
pub async fn set_user_preferences_scoped(
    session_token: String,
    prefs: Vec<UserPrefEntry>,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::set_user_preferences_scoped(&ctx, &session_token, prefs)
        .await
        .map_err(Into::into)
}

// ── Generic key-value settings ───────────────────────────────────

/// Read a single setting value by key. Returns `None` when the key
/// does not exist; secret keys are refused by the shared deny list.
#[command]
#[specta::specta]
pub async fn get_setting(
    key: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::get_setting(&ctx, &key)
        .await
        .map_err(Into::into)
}

/// Scoped variant of `get_setting` (ADR #7).
#[command]
#[specta::specta]
pub async fn get_setting_scoped(
    session_token: String,
    key: String,
    state: State<'_, AppState>,
) -> Result<Option<String>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::get_setting_scoped(&ctx, &key, &session_token)
        .await
        .map_err(Into::into)
}

/// Report which payment gateways have credentials configured. The
/// configured/online booleans are computed server-side so raw
/// credential values never leave the backend.
#[command]
#[specta::specta]
pub async fn gateway_status(
    state: State<'_, AppState>,
) -> Result<Vec<GatewayStatusEntry>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::gateway_status(&ctx)
        .await
        .map_err(Into::into)
}

/// Deprecated — use `set_setting_scoped` (ADR #7). The named
/// `user_id` must belong to a live session (bridge body); naming a
/// privileged user is not enough.
#[command]
#[specta::specta]
pub async fn set_setting(
    key: String,
    value: String,
    user_id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::set_setting(&ctx, &key, &value, &user_id)
        .await
        .map_err(Into::into)
}

/// Write a single setting value resolved from a session token. ADR #7.
/// The replication item rides the global queue the tablet sync
/// daemon drains (ctx policy; see module doc).
#[command]
#[specta::specta]
pub async fn set_setting_scoped(
    session_token: String,
    key: String,
    value: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::set_setting_scoped(&ctx, &session_token, &key, &value)
        .await
        .map_err(Into::into)
}

/// Write multiple settings in a single transaction, resolved from a
/// session token. ADR #7. All entries land atomically; the
/// replication items ride the global queue the tablet sync
/// daemon drains (ctx policy; see module doc).
#[command]
#[specta::specta]
pub async fn set_settings_scoped(
    session_token: String,
    entries: HashMap<String, String>,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::set_settings_scoped(&ctx, &session_token, entries)
        .await
        .map_err(Into::into)
}

// ── Deployment / version read ────────────────────────────────────

/// Read-only deployment metadata for the signed-in operator.
/// Authenticates the session and checks the settings read permission
/// in the bridge body, same as the desktop shell.
#[command]
#[specta::specta]
pub async fn get_deployment_info(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<DeploymentInfo, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::settings::get_deployment_info(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
