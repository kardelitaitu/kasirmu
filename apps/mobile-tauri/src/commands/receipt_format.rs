//! Receipt format commands (receipt-format axis) — tablet twin.
//!
//! All three doors delegate to `kasirmu_bridge::receipt_format`, the
//! same bodies the desktop shell delegates to: read gates
//! `SETTINGS_READ` plus the ADR #47 location-resource check on any
//! named workspace layer / terminal-bound location; the layout write
//! gates `SETTINGS_EDIT` plus the location-resource check on the
//! named workspace layer; the statutory-content write gates
//! `SETTINGS_EDIT` plus the location-resource check on the primary
//! location the entity is resolved through.
//!
//! The two writes were the last holdouts: they gated on the session
//! alone here while the bridge twins layered the ADR #47 check on
//! top, so adopting the bridge bodies is a gating change and landed
//! in its own commit (red-first: a sibling-location layout write and
//! an out-of-assignment statutory-content write both succeeded
//! before, and are refused now). The args DTOs live with the bridge
//! bodies and are re-exported so the command signatures and the
//! sibling tests keep resolving them at this path.

use tauri::State;

#[allow(unused_imports)] // sibling receipt_format_tests.rs depends on it
use kasirmu_core::db::Store;

use kasirmu_core::db::receipt_formats::EffectiveReceiptFormat;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::receipt_format::{ReceiptContentArgs, ReceiptLayoutArgs};

/// Read the effective receipt format for the session's terminal.
#[tauri::command]
#[specta::specta]
pub async fn get_receipt_format_scoped(
    terminal_id: Option<String>,
    workspace_id: Option<String>,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<EffectiveReceiptFormat, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::receipt_format::get_receipt_format_scoped(
        &ctx,
        terminal_id,
        workspace_id,
        &session_token,
    )
    .await
    .map_err(Into::into)
}

/// Replace the workspace-layer layout record for the session's store
/// db and return the freshly effective format. Gates `SETTINGS_EDIT`
/// plus the ADR #47 location-resource check on `workspace_id`, in
/// the bridge body.
#[tauri::command]
#[specta::specta]
pub async fn set_receipt_layout_scoped(
    layout: ReceiptLayoutArgs,
    workspace_id: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<EffectiveReceiptFormat, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::receipt_format::set_receipt_layout_scoped(
        &ctx,
        &layout,
        &workspace_id,
        &session_token,
    )
    .await
    .map_err(Into::into)
}

/// Replace the primary legal entity's statutory content record and
/// return the freshly effective format. Gates `SETTINGS_EDIT` plus
/// the ADR #47 location-resource check on the primary location, in
/// the bridge body; no linked entity fails closed.
#[tauri::command]
#[specta::specta]
pub async fn set_receipt_content_scoped(
    content: ReceiptContentArgs,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<EffectiveReceiptFormat, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::receipt_format::set_receipt_content_scoped(&ctx, &content, &session_token)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "receipt_format_tests.rs"]
mod tests;
