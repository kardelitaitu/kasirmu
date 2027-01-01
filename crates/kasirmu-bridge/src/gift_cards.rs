//! Gift card command doors — the tauri-free half of the shells'
//! `commands/gift_cards.rs` (Wave D / D4b).
//!
//! The balance DTO and pure `&Connection` bodies live in
//! `modules_giftcards::commands` (PR 189 bridge-size repair,
//! 2026-12-31) and are re-exported / delegated to below, so shell
//! imports, Specta registration and wire shapes are unchanged. What
//! stays here is the door wiring: the eight session-scoped
//! operations (issue, look up, list, balance, redeem, top up,
//! freeze, unfreeze), each consuming a
//! [`BridgeCtx`](crate::ctx::BridgeCtx) and gating on its F-017
//! permission before the store connection is locked. The module
//! bodies return `CoreError`, mapped through `From<CoreError>` onto
//! the exact `BridgeError::Core` variant they produced before.
//!
//! Shims in `apps/desktop-tauri/src/commands/gift_cards.rs` keep the
//! exact `#[tauri::command]` names/signatures/`Result<_, AppError>`
//! wire contract and delegate here.

use kasirmu_core::gift_card::{
    GiftCard, GiftCardFilter, GiftCardWithTransactions, IssueGiftCardInput, RedeemGiftCardResult,
};
use kasirmu_core::permissions;
use modules_giftcards::commands;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// The balance DTO lives in `modules_giftcards::commands`;
// re-exported here so shell imports and wire shapes are unchanged.
pub use modules_giftcards::commands::BalanceResult;

/// Issue a new gift card (scoped — requires valid session).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// without `giftcards:issue`, and [`BridgeError::Core`] on store errors.
pub async fn issue_gift_card_scoped(
    ctx: &BridgeCtx<'_>,
    input: IssueGiftCardInput,
    session_token: &str,
) -> Result<GiftCardWithTransactions, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: issuing/topping up creates stored money — sensitive key.
    ctx.require_session_permission(&session, permissions::GIFTCARDS_ISSUE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_issue_gift_card(&db, input)?)
}

/// Get a gift card by its card number or internal ID (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// without `giftcards:manage`, and [`BridgeError::Core`] on store errors.
pub async fn get_gift_card_scoped(
    ctx: &BridgeCtx<'_>,
    card_number_or_id: &str,
    session_token: &str,
) -> Result<Option<GiftCardWithTransactions>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: card details are stored-value data — explicit permission.
    ctx.require_session_permission(&session, permissions::GIFTCARDS_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_get_gift_card(&db, card_number_or_id)?)
}

/// List all gift cards with optional filtering by status (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// without `giftcards:manage`, and [`BridgeError::Core`] on store errors.
pub async fn list_gift_cards_scoped(
    ctx: &BridgeCtx<'_>,
    filter: GiftCardFilter,
    session_token: &str,
) -> Result<Vec<GiftCardWithTransactions>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: the card list exposes stored-value data — explicit permission.
    ctx.require_session_permission(&session, permissions::GIFTCARDS_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_list_gift_cards(&db, filter)?)
}

/// Get the current balance of a gift card (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// without `giftcards:manage`, and [`BridgeError::Core`] on store errors.
pub async fn get_gift_card_balance_scoped(
    ctx: &BridgeCtx<'_>,
    card_number_or_id: &str,
    session_token: &str,
) -> Result<Option<BalanceResult>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: balance is stored-value data — explicit permission.
    ctx.require_session_permission(&session, permissions::GIFTCARDS_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_get_gift_card_balance(&db, card_number_or_id)?)
}

/// Redeem (spend) a gift card balance against a sale (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// without `giftcards:redeem`, and [`BridgeError::Core`] on store errors.
pub async fn redeem_gift_card_scoped(
    ctx: &BridgeCtx<'_>,
    card_number_or_id: &str,
    amount_minor: i64,
    currency: &str,
    sale_id: &str,
    session_token: &str,
) -> Result<RedeemGiftCardResult, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: redeeming spends stored value — explicit permission.
    ctx.require_session_permission(&session, permissions::GIFTCARDS_REDEEM)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    // ADR-82: the standalone lane refuses unconditionally today; the
    // mapped result returns directly, as before the move.
    commands::run_redeem_gift_card(
        &db,
        card_number_or_id,
        amount_minor,
        currency,
        sale_id,
        &session.user_id,
    )
    .map_err(BridgeError::from)
}

/// Add value (top up) to an existing gift card (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// without `giftcards:issue`, and [`BridgeError::Core`] on store errors.
pub async fn top_up_gift_card_scoped(
    ctx: &BridgeCtx<'_>,
    card_number_or_id: &str,
    amount_minor: i64,
    currency: &str,
    session_token: &str,
) -> Result<GiftCardWithTransactions, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: issuing/topping up creates stored money — sensitive key.
    ctx.require_session_permission(&session, permissions::GIFTCARDS_ISSUE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_top_up_gift_card(
        &db,
        card_number_or_id,
        amount_minor,
        currency,
    )?)
}

/// Freeze a gift card (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// without `giftcards:manage`, and [`BridgeError::Core`] on store errors.
pub async fn freeze_gift_card_scoped(
    ctx: &BridgeCtx<'_>,
    card_number_or_id: &str,
    session_token: &str,
) -> Result<GiftCard, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: freeze/unfreeze manage card availability — explicit permission.
    ctx.require_session_permission(&session, permissions::GIFTCARDS_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_freeze_gift_card(&db, card_number_or_id)?)
}

/// Unfreeze a previously frozen gift card (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// without `giftcards:manage`, and [`BridgeError::Core`] on store errors.
pub async fn unfreeze_gift_card_scoped(
    ctx: &BridgeCtx<'_>,
    card_number_or_id: &str,
    session_token: &str,
) -> Result<GiftCard, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    // F-017: freeze/unfreeze manage card availability — explicit permission.
    ctx.require_session_permission(&session, permissions::GIFTCARDS_MANAGE)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    Ok(commands::run_unfreeze_gift_card(&db, card_number_or_id)?)
}

#[cfg(test)]
#[path = "gift_cards_tests.rs"]
mod gift_cards_tests;
