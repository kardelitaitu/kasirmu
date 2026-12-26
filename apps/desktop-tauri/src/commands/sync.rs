//! Cloud sync commands — configure and trigger sync from the UI.
//!
//! The `sync_run` command runs a push cycle immediately (instead of
//! waiting for the background daemon's interval). `sync_pull` fetches
//! the server's snapshot of products / tax rates / users and replaces
//! the local cache. The settings commands let the user configure the
//! server URL and API key.
//!
//! Wave F: thirteen of the sixteen commands live in the headless
//! `kasirmu_bridge::sync` module. Each `#[tauri::command]` below keeps its exact
//! name, parameter list and `Result<_, AppError>` return, so the registered
//! IPC surface and the serialized error shape are unchanged; a shim borrows a
//! `BridgeCtx` from `AppState`, calls the bridge and maps `BridgeError` back
//! to `AppError` variant-for-variant. The three `pg_sync_*` commands KEEP
//! THEIR BODIES HERE — they drive the `PgSyncDaemon` handle on `AppState`,
//! which lives in `platform-sync`, a crate the bridge does not depend on; the
//! same goes for `settings_changed_sink`, which the shell's lib.rs uses to
//! build that daemon's sink. The DTOs moved to the bridge and come back
//! through `pub use`. The dead Wave-F test adapters were retired in BR-D3; their
//! tests live in `crates/kasirmu-bridge/src/sync_tests.rs`.
//!
use std::sync::Arc;

use tauri::State;

use kasirmu_bridge::ctx::EventSink;
use kasirmu_core::events::SettingsUpdated;
use kasirmu_core::sync_client::{self, PullResult, SyncAttemptResult};
use platform_sync::daemon::SettingsChangedSink;
use platform_sync::pg_daemon::PgDaemonStatus;

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;
use kasirmu_core::permissions;

pub use kasirmu_bridge::sync::{
    PgSyncSettingsDto, SyncPullArgs, SyncSettingsDto, UpdatePgSyncSettingsArgs,
    UpdateSyncSettingsArgs,
};

/// Get sync settings resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn get_sync_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<SyncSettingsDto, AppError> {
    // Wave 5 census: sync infra config is SYNC_MANAGE like its update
    // twin, not a session read. Gated in the shell while the bridge sync
    // module is another lane's in-flight file; the bridge door should take
    // the same gate when that lane lands.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;

    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::get_sync_settings_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

// ── PostgreSQL sync settings & daemon commands ──────────────────

/// SYNC-10 settings sink shared by the SQLite and PG daemons: a settings
/// change applied by sync is re-emitted as the `settings_updated` Tauri
/// event (the same wire shape the frontend SettingsContext listens for)
/// so the UI refetches the changed scope. Local saves already publish the
/// domain event; this closes the loop for the sync-applied path.
///
/// R10 #3: the event rides the bridge's injected `EventSink` (the same seam
/// every delegated door uses), not a raw `AppHandle`, so a second shell binds
/// to one emitter. `sink` is `None` in headless/test contexts, where the
/// broadcast is a documented no-op (never a command failure).
pub fn settings_changed_sink(sink: Option<Arc<dyn EventSink>>) -> SettingsChangedSink {
    Arc::new(move |event: &SettingsUpdated| {
        let payload = serde_json::json!({
            "changed_keys": event.changed_keys,
            "terminal_id": event.terminal_id,
        });
        if let Some(sink) = sink.as_ref() {
            sink.emit("settings_updated", payload);
        }
    })
}

// ── Scoped variants (ADR #7) ────────────────────────────────────

/// Update sync settings (scoped).
#[tauri::command]
#[specta::specta]
pub async fn update_sync_settings_scoped(
    args: UpdateSyncSettingsArgs,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::update_sync_settings_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Get PG sync settings (scoped).
#[tauri::command]
#[specta::specta]
pub async fn get_pg_sync_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<PgSyncSettingsDto, AppError> {
    // Wave 5 census: sync infra config is SYNC_MANAGE like its update
    // twin, not a session read. Gated in the shell while the bridge sync
    // module is another lane's in-flight file; the bridge door should take
    // the same gate when that lane lands.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;

    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::get_pg_sync_settings_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Update PG sync settings (scoped).
#[tauri::command]
#[specta::specta]
pub async fn update_pg_sync_settings_scoped(
    args: UpdatePgSyncSettingsArgs,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::update_pg_sync_settings_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// PG sync status (scoped).
#[tauri::command]
#[specta::specta]
pub async fn pg_sync_status_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<PgDaemonStatus, AppError> {
    state.resolve_scope(&session_token)?;
    Ok(state.pg_sync_daemon.status().await)
}

/// PG sync start (scoped).
#[tauri::command]
#[specta::specta]
pub async fn pg_sync_start_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    // F-017: starting/stopping the sync daemon is administrative.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    state.resolve_scope(&session_token)?;
    let db = state.db.clone();
    let sink = settings_changed_sink(state.bridge_ctx().emitter.clone());
    if !state.pg_sync_daemon.start_with_sink(db, sink).await {
        // The daemon reports an explicit `false` when a start landed on a
        // live daemon; surfacing it as an error — never a silent `Ok(())` —
        // lets the UI tell "spawned" from "already running".
        return Err(AppError::Invalid(
            "pg sync daemon is already running".into(),
        ));
    }
    Ok(())
}

/// PG sync stop (scoped).
#[tauri::command]
#[specta::specta]
pub async fn pg_sync_stop_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    // F-017: starting/stopping the sync daemon is administrative.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    state.resolve_scope(&session_token)?;
    if !state.pg_sync_daemon.stop().await {
        // stop() only reports `false` when the run loop failed to exit
        // within its stop grace period; pretending it stopped would leave
        // the UI showing a daemon that is still finishing its cycle.
        return Err(AppError::Internal(
            "pg sync daemon did not confirm shutdown within its stop grace period; it is still exiting in the background".into(),
        ));
    }
    Ok(())
}

/// Request a sync token (scoped).
#[tauri::command]
#[specta::specta]
pub async fn request_sync_token_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<sync_client::TokenResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::request_sync_token_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Get sync plan (scoped).
#[tauri::command]
#[specta::specta]
pub async fn get_sync_plan_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<sync_client::TenantPlanResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::get_sync_plan_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Test the cloud sync connection by pinging the configured server
/// (pre-session, no authentication required). Falls back to the cloud
/// probe URL when no URL is saved, so the login screen's sync indicator
/// works out of the box.
#[tauri::command]
#[specta::specta]
pub async fn test_sync_connection(
    state: State<'_, AppState>,
) -> Result<sync_client::PingResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::test_sync_connection(&ctx)
        .await
        .map_err(Into::into)
}

/// Test sync connection (scoped).
#[tauri::command]
#[specta::specta]
pub async fn test_sync_connection_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<sync_client::PingResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::test_sync_connection_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Sync run (scoped — 3-phase with auth refresh).
#[tauri::command]
#[specta::specta]
pub async fn sync_run_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<SyncAttemptResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::sync_run_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Sync pull (scoped — 4-phase with auth refresh + backup, then disposal).
///
/// `state.db_path` is passed only so the bridge can recognise and sweep the
/// LEGACY backup family (`oz-pos.sync-pull-*.backup.db`), which pre-fix builds
/// wrote for every store under this shell's main database name. The backup a
/// pull takes now is named after the store database it clones
/// (`store-<id>.sync-pull-<ts>.backup.db`, derived by the bridge from
/// `StoreDatabaseManager::store_db_path`) and is deleted on success or
/// retained one-per-store on failure — see `kasirmu_bridge::sync::dispose_pre_pull_backup`.
#[tauri::command]
#[specta::specta]
pub async fn sync_pull_scoped(
    args: SyncPullArgs,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<PullResult, AppError> {
    let ctx = state.bridge_ctx();
    let db_path = state.db_path.clone();
    kasirmu_bridge::sync::sync_pull_scoped(&ctx, &session_token, args, &db_path)
        .await
        .map_err(Into::into)
}

// ── Sync conflict review (scoped) ────────────────────────────────────────
//
// The bodies live in `kasirmu_bridge::sync`; this shell's credential
// policy (`SyncConflictCredentials::GlobalDb` on the context) preserves
// the desktop shape of reading the server URL/key from the global
// connection. The DTOs are re-exported so the wire names stay here.

pub use kasirmu_bridge::sync::{
    ListSyncConflictsArgs, ResolveSyncConflictArgs, SyncConflictDto, conflict_list_http_outcome,
    conflict_resolve_outcome,
};

/// List conflicts flagged for manager review (scoped).
#[tauri::command]
#[specta::specta]
pub async fn list_sync_conflicts_scoped(
    session_token: String,
    state: State<'_, AppState>,
    args: ListSyncConflictsArgs,
) -> Result<Vec<SyncConflictDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::list_sync_conflicts_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Record a manager's decision on a conflict (scoped). Returns
/// `false` when the row was not open; every other refusal is an `Err`.
#[tauri::command]
#[specta::specta]
pub async fn resolve_sync_conflict_scoped(
    session_token: String,
    state: State<'_, AppState>,
    args: ResolveSyncConflictArgs,
) -> Result<bool, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::resolve_sync_conflict_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Settings changed sink (scoped — no-op for session-validated callers).
#[tauri::command]
#[specta::specta]
pub async fn settings_changed_sink_scoped(
    _key: String,
    _value: Option<String>,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::settings_changed_sink_scoped(&ctx, &session_token, &_key, _value)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "sync_test_pins.rs"]
mod test_pins;
