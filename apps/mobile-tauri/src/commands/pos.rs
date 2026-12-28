//! Point-of-Sale pipeline commands: start a cart, add a line,
//! complete the sale, hold/resume carts.
//!
//! These commands are the IPC surface for the POS screen. Every body
//! lives in `kasirmu_bridge::pos`, shared with the desktop shell; this
//! file is thin shims only (build the bridge ctx, delegate, map the
//! error), so the two shells cannot drift on cart, hold, preview or
//! checkout rules again.
//!
//! The tablet fork this replaced had drifted in both directions. It
//! lacked the bridge's topology stock routing, plugin validation /
//! discount / tax overrides, tip-and-service preview totals, tender
//! states, open-bill cross-vertical refusals on list/get/delete, and
//! the COR-7 replay re-key (a voided or different-basket attempt was
//! refused here and settles on desktop). Its one gain — refusing a
//! non-positive `add_line` qty instead of panicking in
//! `CartLine::new` — was ported into the bridge door before deletion
//! (`add_line_refuses_a_non_positive_qty_instead_of_panicking`).
//!
//! The ambient `get_cart_deduction_location` door is retired: it read
//! a cart's deduction location with no session at all, and its only
//! callers were the no-token fallback arms in the POS screen, which
//! now use the scoped twin both shells register (a failed lookup
//! degrades to the raw location id, as it always did on desktop).

use tauri::{State, command};

use kasirmu_core::CartId;

use crate::error::AppError;
use crate::state::AppState;

// The wire DTOs are the shared `kasirmu_bridge::pos` definitions,
// re-exported so sibling tests keep resolving them from this module.
pub use kasirmu_bridge::pos::{
    AddLineArgs, AddLineResult, BILL_TYPE_OPEN_BILL, CartLineData, CompleteSaleArgs,
    CompleteSaleResult, CompleteSaleScopedArgs, CompleteSaleWithResolvedShortfallsArgs,
    DeductionLocationInfo, HoldCartArgs, HoldCartResult, OverrideLinePriceArgs,
    OverrideLinePriceScopedArgs, PreviewLineArgs, PreviewPromotedTotalArgs,
    PreviewPromotedTotalFromLinesArgs, PreviewPromotedTotalResult, PreviewPromotionDiscount,
    PublishCourseFiredArgs, PublishCourseFiredItem, SerialNumberArg, SetCartDiscountArgs,
    SetCartDiscountScopedArgs, SetLineCourseArgs, StartSaleArgs, StartSaleResult,
    is_restaurant_pos_workspace, tax_scope_now,
};

/// Set a cart discount within the store resolved from a session token (ADR #7).
#[command]
#[specta::specta]
pub async fn set_cart_discount_scoped(
    session_token: String,
    args: SetCartDiscountScopedArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::set_cart_discount_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Start a new sale in the store resolved from a session token (ADR #7).
/// Resolves and locks the primary deduction location on the cart at start.
#[command]
#[specta::specta]
pub async fn start_sale_scoped(
    session_token: String,
    args: StartSaleArgs,
    state: State<'_, AppState>,
) -> Result<StartSaleResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::start_sale_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Add a line to an active cart in the store resolved from a session token (ADR #7).
/// Rejects carts without a deduction-location lock (ADR-19 §5.1).
#[command]
#[specta::specta]
pub async fn add_line_scoped(
    session_token: String,
    args: AddLineArgs,
    state: State<'_, AppState>,
) -> Result<AddLineResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::add_line_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Override a line price within the store resolved from a session token (ADR #7).
#[command]
#[specta::specta]
pub async fn override_line_price_scoped(
    session_token: String,
    args: OverrideLinePriceScopedArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::override_line_price_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Assign (or clear) the restaurant course on an active cart line (ADR #7).
#[command]
#[specta::specta]
pub async fn set_line_course_scoped(
    session_token: String,
    args: SetLineCourseArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::set_line_course_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Publish one fired course for a completed sale (ADR #7).
#[command]
#[specta::specta]
pub async fn publish_course_fired_scoped(
    session_token: String,
    args: PublishCourseFiredArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::publish_course_fired_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Override the deduction location lock on an active cart (ADR-19 §17).
/// Records the manager override timestamp; the locked location itself is unchanged.
#[command]
#[specta::specta]
pub async fn override_cart_deduction_location_scoped(
    session_token: String,
    cart_id: CartId,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::override_cart_deduction_location_scoped(&ctx, &session_token, cart_id)
        .await
        .map_err(Into::into)
}

/// Read the deduction-location info for a cart in the store resolved from a session token.
#[command]
#[specta::specta]
pub async fn get_cart_deduction_location_scoped(
    session_token: String,
    cart_id: CartId,
    state: State<'_, AppState>,
) -> Result<Option<DeductionLocationInfo>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::get_cart_deduction_location_scoped(&ctx, cart_id, &session_token)
        .await
        .map_err(Into::into)
}

/// Compute cart tax for the store resolved from a session token (ADR #7).
#[command]
#[specta::specta]
pub async fn compute_cart_tax_scoped(
    session_token: String,
    lines: Vec<kasirmu_core::db::CartLineTaxInput>,
    currency: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::db::CartTaxResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::compute_cart_tax_scoped(&ctx, &session_token, lines, currency)
        .await
        .map_err(Into::into)
}

/// Hold a cart in the store resolved from a session token (ADR #7).
#[command]
#[specta::specta]
pub async fn hold_cart_scoped(
    session_token: String,
    args: HoldCartArgs,
    state: State<'_, AppState>,
) -> Result<HoldCartResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::hold_cart_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// List held carts for the store resolved from a session token (ADR #7).
#[command]
#[specta::specta]
pub async fn list_held_carts_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<kasirmu_core::db::HeldCartRow>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::list_held_carts_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// List open bills for the store resolved from a session token (ADR #7).
#[command]
#[specta::specta]
pub async fn list_open_bills_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<kasirmu_core::db::HeldCartRow>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::list_open_bills_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Get a held cart from the store resolved from a session token (ADR #7).
#[command]
#[specta::specta]
pub async fn get_held_cart_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<kasirmu_core::db::HeldCartFull>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::get_held_cart_scoped(&ctx, &session_token, id)
        .await
        .map_err(Into::into)
}

/// Delete a held cart in the store resolved from a session token (ADR #7).
#[command]
#[specta::specta]
pub async fn delete_held_cart_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::delete_held_cart_scoped(&ctx, &session_token, id)
        .await
        .map_err(Into::into)
}

/// Preview the promotion-reduced payable for a cart without mutating it (PROMO-3).
#[command]
#[specta::specta]
pub async fn preview_promoted_total_scoped(
    session_token: String,
    args: PreviewPromotedTotalArgs,
    state: State<'_, AppState>,
) -> Result<PreviewPromotedTotalResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::preview_promoted_total_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Preview the promotion-reduced payable from raw cart lines (PROMO-3).
#[command]
#[specta::specta]
pub async fn preview_promoted_total_from_lines_scoped(
    session_token: String,
    args: PreviewPromotedTotalFromLinesArgs,
    state: State<'_, AppState>,
) -> Result<PreviewPromotedTotalResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::preview_promoted_total_from_lines_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Complete a sale with cashier-resolved shortfalls (split fulfillment, ADR-19 §6b).
#[command]
#[specta::specta]
pub async fn complete_sale_with_resolved_shortfalls_scoped(
    session_token: String,
    args: CompleteSaleWithResolvedShortfallsArgs,
    state: State<'_, AppState>,
) -> Result<CompleteSaleResult, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::pos::complete_sale_with_resolved_shortfalls_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into)
}

/// Complete a sale within the store resolved from a session token (ADR #7).
///
/// COR-7: `args.attempt_id` makes the call idempotent — a replay returns
/// the original receipt instead of ringing up a second sale.
#[command]
#[specta::specta]
pub async fn complete_sale_scoped(
    session_token: String,
    args: CompleteSaleScopedArgs,
    state: State<'_, AppState>,
) -> Result<CompleteSaleResult, AppError> {
    let ctx = state.bridge_ctx();
    let result = kasirmu_bridge::pos::complete_sale_scoped(&ctx, &session_token, args)
        .await
        .map_err(Into::into);

    // SYNC-EW: wake the sync daemon so a completed sale reaches the
    // cloud portal within seconds rather than waiting for the next
    // next periodic tick. The tablet fork notified only on a fresh
    // settlement; a replay notifying too is harmless (the daemon finds
    // nothing new), and the bridge door does not distinguish the two.
    if result.is_ok() {
        state.sync_daemon.nudge();
    }

    result
}

#[cfg(test)]
#[path = "pos_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pos_shim_tests.rs"]
mod shim_tests;
