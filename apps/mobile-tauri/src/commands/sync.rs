//! Cloud sync commands — configure and trigger sync from the UI.
//!
//! Most bodies are thin shims over `kasirmu_bridge::sync` (the one
//! shared implementation, same as the desktop shell). One door stays
//! tablet-native on purpose: `get_sync_settings_scoped` is
//! body-identical to its bridge twin, which gates nothing beyond the
//! session (read-only, key reduced to a presence bool). Delegating
//! would make the registration-gate sweep read the bridge call as
//! evidence of a permission gate and erase a real debt-ledger row
//! without a permission being added — ADR #49 forbids exactly that,
//! so it stays local until the sweep can tell an ungated bridge door
//! from a gated one, or a ruling gates it.
//!
//! Divergences the deletion adopted from the bridge: bounded-batch
//! push with the auth-refresh retry and typed plan gate on
//! `sync_run_scoped`; the pre-pull backup (deleted on success,
//! retained one-per-store on failure) and auth refresh on
//! `sync_pull_scoped`, whose gate now runs before consent validation;
//! the trimmed server-URL store; and the debug probe-URL fallback on
//! the connection tests. The candidate-`url` arguments the tablet
//! copies carried are dropped: no shipped UI file sends them (the
//! shared API layer invokes these names with no `url`), and the
//! desktop signatures never had them. The conflict commands delegate
//! with the tablet credential policy on the context
//! (`SyncConflictCredentials::ScopedStore`), preserving the scoped
//! credential read rather than collapsing it to the desktop's global
//! read. The PG sync commands are desktop/bridge only and are not
//! registered on this shell.

use tauri::{State, command};

use kasirmu_core::settings::Settings;
use kasirmu_core::sync_client::{self, PullResult, SyncAttemptResult};
#[allow(unused_imports)] // sibling sync_tests.rs depends on it
use rusqlite::Connection;

use crate::error::AppError;
use crate::state::AppState;

// The sync DTOs are defined in kasirmu_bridge::sync and re-exported
// here because they name the types in the command signatures below,
// which are the IPC wire surface the renderer invokes.
pub use kasirmu_bridge::sync::{
    ListSyncConflictsArgs, ResolveSyncConflictArgs, SyncConflictDto, SyncPullArgs, SyncSettingsDto,
    UpdateSyncSettingsArgs,
};

/// Persist sync settings atomically; the body is the bridge's.
/// Retained as a named adapter: the offline suite seeds sync config
/// through it.
pub fn update_sync_settings_data(
    conn: &rusqlite::Connection,
    args: &UpdateSyncSettingsArgs,
) -> Result<(), AppError> {
    Ok(kasirmu_bridge::sync::update_sync_settings_data(conn, args)?)
}

#[cfg(test)]
mod test_seams {
    use super::*;

    /// Test-seam adapter: the body is the bridge's.
    pub(super) fn validate_pull_consent(args: &SyncPullArgs) -> Result<(), AppError> {
        Ok(kasirmu_bridge::sync::validate_pull_consent(args)?)
    }

    /// Test-seam adapter: the body is the bridge's.
    pub(super) fn conflict_resolve_outcome(status: reqwest::StatusCode) -> Result<bool, AppError> {
        Ok(kasirmu_bridge::sync::conflict_resolve_outcome(status)?)
    }

    /// Test-seam adapter: the body is the bridge's.
    pub(super) fn conflict_list_http_outcome(
        status: reqwest::StatusCode,
        body: &str,
    ) -> Result<(), AppError> {
        Ok(kasirmu_bridge::sync::conflict_list_http_outcome(
            status, body,
        )?)
    }
}
#[cfg(test)]
use test_seams::*;

/// Get sync settings resolved from a session token. ADR #7.
/// Deliberately not delegated — see module doc.
#[command]
pub async fn get_sync_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<SyncSettingsDto, AppError> {
    let (_session, conn_arc) = state.resolve_scope(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let server_url = Settings::get_sync_server_url(db)?.filter(|s| !s.is_empty());
    let api_key = Settings::get_sync_api_key(db)?.filter(|k| !k.is_empty());
    let enabled = Settings::is_sync_enabled(db)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let resolved = kasirmu_core::attestation::resolved_origin();
    Ok(SyncSettingsDto {
        server_url,
        has_api_key: api_key.is_some(),
        enabled,
        resolved_origin: resolved.url,
        resolved_origin_source: resolved.source.as_str().to_string(),
    })
}

/// Update sync settings resolved from a session token. ADR #7.
#[command]
pub async fn update_sync_settings_scoped(
    session_token: String,
    args: UpdateSyncSettingsArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::update_sync_settings_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Immediately run a sync cycle that pushes pending items, resolved
/// from a session token. ADR #7. Bounded batches with one
/// auth-refresh retry (bridge body).
#[command]
pub async fn sync_run_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<SyncAttemptResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::sync_run_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Request a new JWT API token from the cloud server, resolved from
/// a session token. ADR #7.
#[command]
pub async fn request_sync_token_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<sync_client::TokenResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::request_sync_token_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Read the caller's own sync plan from the server, resolved from a
/// session token. ADR #7.
#[command]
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
/// (pre-session, no authentication required).
#[command]
pub async fn test_sync_connection(
    state: State<'_, AppState>,
) -> Result<sync_client::PingResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::test_sync_connection(&ctx)
        .await
        .map_err(Into::into)
}

/// Session-scoped variant of `test_sync_connection`.
#[command]
pub async fn test_sync_connection_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<sync_client::PingResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::test_sync_connection_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Pull a server snapshot and overwrite the local cache, resolved
/// from a session token. ADR #7. Takes a pre-pull backup of the
/// store database and disposes of it after the apply (bridge body);
/// `db_path` only identifies the legacy backup family.
#[command]
pub async fn sync_pull_scoped(
    session_token: String,
    args: SyncPullArgs,
    state: State<'_, AppState>,
) -> Result<PullResult, AppError> {
    let ctx = state.bridge_ctx();
    let db_path = state.db_path.clone();
    kasirmu_bridge::sync::sync_pull_scoped(&ctx, &session_token, args, &db_path)
        .await
        .map_err(Into::into)
}

/// List conflicts flagged for manager review (scoped). Credentials
/// read from the session's scoped store (ctx policy).
#[command]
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
#[command]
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

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
