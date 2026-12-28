//! Local payment method commands (regional slice 6) — tablet twin of the
//! desktop surface.
//!
//! Phase 3.3 T3: `LocalPaymentRailArgs` is re-exported from the shared
//! `kasirmu_bridge::local_payment` module (Agent 2's Wave F extraction), same
//! as the desktop shell — single wire definition, and it inherits the
//! 2026-09-13 casing repair: the UI has always sent snake_case
//! (`rail_code`, `is_enabled` — LocalPaymentSettingsCard.tsx handleSave,
//! verified back to slice 6 c549f7e5ab), which the old camelCase rename
//! on both shells silently rejected.
//!
//! # ADR #49 status — both doors ported
//!
//! Both rail doors delegate to `kasirmu_bridge::local_payment`, so the
//! tablet enforces the same gates as desktop: `settings:read` for the
//! read, and `settings:edit` plus the ADR #47 location-resource check
//! for the write. The write's resource gate landed 2026-12-28 as its
//! own gating change (it had been refused inside the extraction
//! because delegating would have added a gate this shell never ran);
//! a location-scoped assignment can no longer replace a sibling
//! location's rails from the tablet.

use kasirmu_core::db::payment_methods::EffectivePaymentRail;
use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::local_payment::LocalPaymentRailArgs;

/// Read the effective payment-rail surface for one location (slice 6).
///
/// # ADR #49 — ported 2026-09-16
///
/// Delegates to [`kasirmu_bridge::local_payment::get_local_payment_methods_scoped`].
/// The body was statement-identical and the gate is `SETTINGS_READ` on both
/// sides, so the move is ledger-neutral. Argument order follows the twin:
/// `location_id` first, `session_token` last.
#[tauri::command]
#[specta::specta]
pub async fn get_local_payment_methods_scoped(
    location_id: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<EffectivePaymentRail>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::local_payment::get_local_payment_methods_scoped(
        &ctx,
        &location_id,
        &session_token,
    )
    .await
    .map_err(Into::into)
}

/// Replace the location's rail list (the card's whole-list write,
/// transactional) and return the freshly effective surface.
///
/// Delegates to [`kasirmu_bridge::local_payment::set_local_payment_methods_scoped`]:
/// `settings:edit` on the session plus the ADR #47 location-resource
/// check, matching desktop. Argument order follows the twin:
/// `location_id`, `rails`, then `session_token`.
#[tauri::command]
#[specta::specta]
pub async fn set_local_payment_methods_scoped(
    location_id: String,
    rails: Vec<LocalPaymentRailArgs>,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<EffectivePaymentRail>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::local_payment::set_local_payment_methods_scoped(
        &ctx,
        &location_id,
        rails,
        &session_token,
    )
    .await
    .map_err(Into::into)
}

pub use kasirmu_bridge::local_payment::{PaymentGatewayConfig, SetPaymentGatewayArgs};

/// Read a single payment gateway configuration for the session's store.
#[tauri::command]
#[specta::specta]
pub async fn get_payment_gateway_config_scoped(
    gateway_name: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Option<PaymentGatewayConfig>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::local_payment::get_payment_gateway_config_scoped(
        &ctx,
        &gateway_name,
        &session_token,
    )
    .await
    .map_err(Into::into)
}

/// List all payment gateway configurations for the session's store.
#[tauri::command]
#[specta::specta]
pub async fn list_payment_gateways_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<PaymentGatewayConfig>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::local_payment::list_payment_gateways_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Upsert a payment gateway configuration for the session's store.
#[tauri::command]
#[specta::specta]
pub async fn set_payment_gateway_config_scoped(
    args: SetPaymentGatewayArgs,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<PaymentGatewayConfig, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::local_payment::set_payment_gateway_config_scoped(&ctx, args, &session_token)
        .await
        .map_err(Into::into)
}

/// Delete a payment gateway configuration for the session's store.
#[tauri::command]
#[specta::specta]
pub async fn delete_payment_gateway_scoped(
    gateway_name: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<bool, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::local_payment::delete_payment_gateway_scoped(
        &ctx,
        &gateway_name,
        &session_token,
    )
    .await
    .map_err(Into::into)
}

#[cfg(test)]
#[path = "local_payment_tests.rs"]
mod tests;
