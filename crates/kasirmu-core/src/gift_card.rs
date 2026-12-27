//! Gift card domain types and pure rules — re-exported from `foundation`
//! (types moved down 2026-09-28, ADR-61 / C26; pure decision logic moved
//! down for the core-size ceiling). `modules-giftcards` re-exports the
//! same surface as the owning vertical's API.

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
