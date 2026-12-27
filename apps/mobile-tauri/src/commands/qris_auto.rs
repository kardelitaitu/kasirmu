//! QRIS Auto dynamic-charge IPC — tablet twin of the desktop module of the
//! same name: thin wrappers over [`kasirmu_bridge::qris_auto`] (ADR-49).
//!
//! This module used to carry its own copy of both bodies, written when the
//! tablet `AppState` could not build a `BridgeCtx`. It can now, and the copy
//! had already drifted past a money guard: the bridge binds a charge to the
//! sale's stored IDR total before any network call
//! (`assert_charge_matches_the_sale`), while the tablet copy sent whatever
//! amount the UI named — a stale or recomputed total raised a real dynamic
//! QR for the wrong money. Delegating keeps one body for both shells.

use serde::Deserialize;
use tauri::State;

use kasirmu_bridge::qris_auto::{QrisAutoChargeDto, QrisAutoStatusDto};

use crate::error::AppError;
use crate::state::AppState;

/// Arguments for [`qris_auto_charge_scoped`].
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QrisAutoChargeArgs {
    /// Local sale id the issuance binds to (recorded in the cloud ledger).
    pub sale_id: String,
    /// Amount requested, minor units (IDR — exponent 0; never float).
    pub amount_minor: i64,
    /// Optional idempotency key; a retry with the SAME key re-uses the
    /// already-issued live QR instead of minting a second charge.
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

/// Arguments for [`qris_auto_status_scoped`].
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QrisAutoStatusArgs {
    /// Order id from the charge response.
    pub order_id: String,
}

/// Issue a dynamic Midtrans QRIS charge for a sale (scoped, ADR #7).
#[tauri::command]
#[specta::specta]
pub async fn qris_auto_charge_scoped(
    session_token: String,
    args: QrisAutoChargeArgs,
    state: State<'_, AppState>,
) -> Result<QrisAutoChargeDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::qris_auto::qris_auto_charge_scoped(
        &ctx,
        &session_token,
        &args.sale_id,
        args.amount_minor,
        args.idempotency_key,
    )
    .await
    .map_err(Into::into)
}

/// Poll a charge's settlement status (scoped, ADR #7).
#[tauri::command]
#[specta::specta]
pub async fn qris_auto_status_scoped(
    session_token: String,
    args: QrisAutoStatusArgs,
    state: State<'_, AppState>,
) -> Result<QrisAutoStatusDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::qris_auto::qris_auto_status_scoped(&ctx, &session_token, &args.order_id)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "qris_auto_tests.rs"]
mod tests;
