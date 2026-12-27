//! Gift-card domain surface — types and pure decision logic.
//!
//! The definitions live in `foundation` (`loyalty` for the types,
//! `gift_card` for the pure rules), not in this crate, for the tier
//! reason ADR-61 / C26 recorded: `kasirmu-core`'s checkout settlement
//! redeems a card inside its own transaction, and core may not depend
//! upward on a business module. This module is the owning vertical's
//! public surface over those definitions, so downstream code names
//! `modules_giftcards::GiftCard` and `modules_giftcards::models::…`
//! rather than reaching into the foundation tier directly. The SQL
//! repository and the transactional service still live in core's
//! `db/gift_cards.rs` until the checkout composition moves above core.

pub use foundation::gift_card::{
    GiftCardListParam, GiftCardListQuery, GiftCardRefusal, LOCAL_TENANT_ID, SaleSettlementRow,
    gift_card_list_query, issue_ledger_note, parse_currency_or_usd, redeem_ledger_note,
    refuse_currency_mismatch, refuse_expired_card, refuse_expired_card_at,
    standalone_redemption_refusal, top_up_ledger_note, validate_card_for_redemption,
    validate_card_for_top_up, validate_freeze_status, validate_issue_input, validate_redeem_amount,
    validate_redemption_due, validate_replay_amount, validate_sale_for_redemption,
    validate_top_up_amount, validate_unfreeze_status,
};
pub use foundation::loyalty::{
    GiftCard, GiftCardFilter, GiftCardTransaction, GiftCardWithTransactions, IssueGiftCardInput,
    RedeemGiftCardResult,
};
