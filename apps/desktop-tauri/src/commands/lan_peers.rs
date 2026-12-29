//! LAN peer pin enrolment Tauri commands (desktop shell).
//!
//! Shims over `kasirmu_bridge::lan_peers`: list devices pending pin
//! approval, approve one into the pin list, reject one. All three
//! require a session with `settings:edit` in the bridge body. The
//! pending list is recorded by the LAN accept path (see
//! `setup_lan`); an approved pin takes effect on the next desktop
//! start, and approving the first pin closes enrolment for every
//! other device at that restart.

use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::lan_peers::{LanPeerKeyArgs, PendingLanPeerDto};

/// List LAN peers pending pin approval (expired entries pruned).
#[tauri::command]
#[specta::specta]
pub async fn list_pending_lan_peers_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<PendingLanPeerDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::lan_peers::list_pending_lan_peers_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Approve one pending LAN peer into the pin list (next start).
#[tauri::command]
#[specta::specta]
pub async fn approve_lan_peer_scoped(
    session_token: String,
    args: LanPeerKeyArgs,
    state: State<'_, AppState>,
) -> Result<Vec<PendingLanPeerDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::lan_peers::approve_lan_peer_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Reject one pending LAN peer, dropping its enrolment entry.
#[tauri::command]
#[specta::specta]
pub async fn reject_lan_peer_scoped(
    session_token: String,
    args: LanPeerKeyArgs,
    state: State<'_, AppState>,
) -> Result<Vec<PendingLanPeerDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::lan_peers::reject_lan_peer_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "lan_peers_tests.rs"]
mod tests;
