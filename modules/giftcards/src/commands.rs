//! Gift-card command DTO and pure command bodies.
//!
//! Extracted from `kasirmu_bridge::gift_cards` (PR 189 bridge-size
//! repair, 2026-12-31, following the `modules_tax::commands`
//! precedent): the balance DTO and the pure `&Connection` bodies
//! behind the eight scoped doors are gift-card-domain logic, so they
//! live in the gift-cards module; the bridge keeps the
//! session/permission doors (session resolution, permission gates,
//! lock order), re-exports [`BalanceResult`] so shell imports,
//! Specta registration and wire shapes are unchanged, and delegates
//! the `run_*` bodies. Nothing here resolves a session or checks a
//! permission, so callers must gate first — redeem takes the actor
//! id the door resolved from its session.
//!
//! Error contract: bodies return the `kasirmu_core::CoreError` the
//! core store produced (the `modules_tax::commands` precedent). The
//! bridge maps it through its `From<CoreError>` impl, so the wire
//! error is exactly the `BridgeError::Core` variant — same
//! discriminator, same message — the bodies produced before the
//! move. Store construction stays cache-free (`Store::new`), as
//! the bridge bodies had it.

use serde::Serialize;

use kasirmu_core::db::Store;
use kasirmu_core::gift_card::{
    GiftCard, GiftCardFilter, GiftCardWithTransactions, IssueGiftCardInput, RedeemGiftCardResult,
};
use rusqlite::Connection;

use kasirmu_core::CoreError;

/// Result of a balance inquiry for a gift card.
///
/// Returned by `get_gift_card_balance` to show the card's
/// current balance, currency, and active status.
#[derive(Debug, Serialize, specta::Type)]
pub struct BalanceResult {
    /// Current balance in minor units (cents).
    pub balance_minor: i64,
    /// ISO-4217 currency code (e.g., "USD", "IDR").
    pub currency: String,
    /// Card status: "active", "frozen", or "redeemed".
    pub status: String,
}

/// Issue a new gift card over a locked connection.
///
/// # Errors
///
/// Returns [`CoreError`] when issuance fails.
pub fn run_issue_gift_card(
    conn: &Connection,
    input: IssueGiftCardInput,
) -> Result<GiftCardWithTransactions, CoreError> {
    Store::new(conn).issue_gift_card(input)
}

/// Get a gift card by its card number or internal ID.
///
/// # Errors
///
/// Returns [`CoreError`] when the lookup fails.
pub fn run_get_gift_card(
    conn: &Connection,
    card_number_or_id: &str,
) -> Result<Option<GiftCardWithTransactions>, CoreError> {
    Store::new(conn).get_gift_card_detail(card_number_or_id)
}

/// List all gift cards with optional filtering by status.
///
/// # Errors
///
/// Returns [`CoreError`] when the list query fails.
pub fn run_list_gift_cards(
    conn: &Connection,
    filter: GiftCardFilter,
) -> Result<Vec<GiftCardWithTransactions>, CoreError> {
    Store::new(conn).list_gift_cards(filter)
}

/// Get the current balance of a gift card.
///
/// # Errors
///
/// Returns [`CoreError`] when the lookup fails.
pub fn run_get_gift_card_balance(
    conn: &Connection,
    card_number_or_id: &str,
) -> Result<Option<BalanceResult>, CoreError> {
    let result = Store::new(conn).get_gift_card_balance(card_number_or_id)?;
    Ok(
        result.map(|(balance_minor, currency, status)| BalanceResult {
            balance_minor,
            currency,
            status,
        }),
    )
}

/// Redeem (spend) a gift card balance against a sale. `actor_id` is
/// the session user the door resolved; the caller supplies the
/// currency it entered `amount_minor` in, and the store refuses a
/// mismatch (round 247): a bare minor-unit integer means different
/// money on a 0-exponent currency than on a 3-exponent one.
///
/// # Errors
///
/// Returns [`CoreError`] when redemption refuses — the
/// standalone lane refuses unconditionally today (ADR-82).
pub fn run_redeem_gift_card(
    conn: &Connection,
    card_number_or_id: &str,
    amount_minor: i64,
    currency: &str,
    sale_id: &str,
    actor_id: &str,
) -> Result<RedeemGiftCardResult, CoreError> {
    Store::new(conn).redeem_gift_card_with_actor(
        card_number_or_id,
        amount_minor,
        sale_id,
        Some(currency),
        actor_id,
    )
}

/// Add value (top up) to an existing gift card.
///
/// # Errors
///
/// Returns [`CoreError`] when the top-up fails.
pub fn run_top_up_gift_card(
    conn: &Connection,
    card_number_or_id: &str,
    amount_minor: i64,
    currency: &str,
) -> Result<GiftCardWithTransactions, CoreError> {
    Store::new(conn).top_up_gift_card(card_number_or_id, amount_minor, Some(currency))
}

/// Freeze a gift card.
///
/// # Errors
///
/// Returns [`CoreError`] when the freeze fails.
pub fn run_freeze_gift_card(
    conn: &Connection,
    card_number_or_id: &str,
) -> Result<GiftCard, CoreError> {
    Store::new(conn).freeze_gift_card(card_number_or_id)
}

/// Unfreeze a previously frozen gift card.
///
/// # Errors
///
/// Returns [`CoreError`] when the unfreeze fails.
pub fn run_unfreeze_gift_card(
    conn: &Connection,
    card_number_or_id: &str,
) -> Result<GiftCard, CoreError> {
    Store::new(conn).unfreeze_gift_card(card_number_or_id)
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
