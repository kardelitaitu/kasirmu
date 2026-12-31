//! Cloud sync commands — configure and trigger sync from the UI.
//!
//! Every body is a thin shim over `kasirmu_bridge::sync` (the one
//! shared implementation, same as the desktop shell) — including
//! `get_sync_settings_scoped`, which stayed tablet-native until the
//! registration-gate sweep learned to judge the delegated bridge
//! FUNCTION rather than its module. That twin now gates on
//! SYNC_MANAGE in the bridge (gate-debt batch 2), matching the
//! desktop shell's Wave 5 ruling, so its debt-ledger row is paid.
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

use kasirmu_core::sync_client::{self, PullResult, SyncAttemptResult};

use crate::error::AppError;
use crate::state::AppState;

// The sync DTOs are defined in kasirmu_bridge::sync and re-exported
// here because they name the types in the command signatures below,
// which are the IPC wire surface the renderer invokes.
pub use kasirmu_bridge::sync::{
    ListSyncConflictsArgs, ResolveSyncConflictArgs, SyncConflictDto, SyncPullArgs, SyncSettingsDto,
    UpdateSyncSettingsArgs,
};

#[cfg(test)]
mod test_seams {
    use super::*;

    // Test-only imports the sibling sync_tests.rs reaches through
    // `use super::*`; kept behind cfg(test) with the adapters
    // instead of the production shell count.
    pub(super) use kasirmu_core::settings::Settings;
    pub(super) use rusqlite::Connection;

    /// Persist sync settings atomically; the body is the bridge's.
    /// Test-only named adapter: the offline suite seeds sync config
    /// through it, and the sibling suite pins its refusals. No
    /// production door calls it (the scoped command delegates
    /// straight to the bridge), so it lives behind cfg(test) --
    /// re-exported below so `crate::commands::sync::
    /// update_sync_settings_data` keeps resolving for the offline
    /// suite.
    pub(crate) fn update_sync_settings_data(
        conn: &rusqlite::Connection,
        args: &UpdateSyncSettingsArgs,
    ) -> Result<(), AppError> {
        Ok(kasirmu_bridge::sync::update_sync_settings_data(conn, args)?)
    }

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
pub(crate) use test_seams::update_sync_settings_data;
#[cfg(test)]
use test_seams::*;

/// Get sync settings resolved from a session token. ADR #7.
/// SYNC_MANAGE in the bridge twin (see module doc).
#[command]
#[specta::specta]
pub async fn get_sync_settings_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<SyncSettingsDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::sync::get_sync_settings_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Update sync settings resolved from a session token. ADR #7.
#[command]
#[specta::specta]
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

/// Request a new JWT API token from the cloud server, resolved from
/// a session token. ADR #7.
#[command]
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

/// Read the caller's own sync plan from the server, resolved from a
/// session token. ADR #7.
#[command]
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
/// (pre-session, no authentication required).
#[command]
#[specta::specta]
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

/// Pull a server snapshot and overwrite the local cache, resolved
/// from a session token. ADR #7. Takes a pre-pull backup of the
/// store database and disposes of it after the apply (bridge body);
/// `db_path` only identifies the legacy backup family.
#[command]
#[specta::specta]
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
#[command]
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

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
