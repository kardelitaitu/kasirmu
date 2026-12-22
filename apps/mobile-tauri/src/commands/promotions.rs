//! Promotion management commands (tablet mirror).
//!
//! CRUD for promotion rules and recording promotion applications against sales.
//!
//! Wave D / D4b parity: the bodies live in the headless
//! `kasirmu_bridge::promotions` module and this file is the IPC shape — the
//! arrangement the desktop shell has used since that wave. Until 2026-12-23 the
//! tablet carried its own copies of every body (a second gate order, a second
//! apply path); the copies are deleted rather than repaired, so the two shells
//! cannot answer a promotion question differently again. The args DTO moves
//! with the bodies and is re-exported so `use super::*` in `promotions_tests.rs`
//! still resolves it.

use tauri::State;
use tauri::command;

use kasirmu_core::{Promotion, PromotionApplication};
// Retained for the sibling test module, which reaches it through `use super::*`.
#[allow(unused_imports)]
use kasirmu_core::Store;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::promotions::CreatePromotionArgs;

/// List promotions for the store resolved from a session token. ADR #7.
#[command]
pub async fn list_promotions_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<Promotion>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::promotions::list_promotions_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Get a promotion from the store resolved from a session token. ADR #7.
#[command]
pub async fn get_promotion_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<Promotion>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::promotions::get_promotion_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

/// Create a promotion in the store resolved from a session token. ADR #7.
#[command]
pub async fn create_promotion_scoped(
    session_token: String,
    args: CreatePromotionArgs,
    state: State<'_, AppState>,
) -> Result<Promotion, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::promotions::create_promotion_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

/// Update a promotion in the store resolved from a session token. ADR #7.
#[command]
pub async fn update_promotion_scoped(
    session_token: String,
    promotion: Promotion,
    state: State<'_, AppState>,
) -> Result<Promotion, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::promotions::update_promotion_scoped(&ctx, &session_token, promotion)
        .await
        .map_err(Into::into)
}

/// Delete a promotion in the store resolved from a session token. ADR #7.
#[command]
pub async fn delete_promotion_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::promotions::delete_promotion_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

/// Apply a promotion in the store resolved from a session token. ADR #7.
#[command]
pub async fn apply_promotion_scoped(
    session_token: String,
    sale_id: String,
    promotion_id: String,
    state: State<'_, AppState>,
) -> Result<PromotionApplication, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::promotions::apply_promotion_scoped(
        &ctx,
        &session_token,
        &sale_id,
        &promotion_id,
    )
    .await
    .map_err(Into::into)
}

/// Get sale promotions from the store resolved from a session token. ADR #7.
#[command]
pub async fn get_sale_promotions_scoped(
    session_token: String,
    sale_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<PromotionApplication>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::promotions::get_sale_promotions_scoped(&ctx, &session_token, &sale_id)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "promotions_tests.rs"]
mod tests;
