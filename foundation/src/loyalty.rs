//! Loyalty and gift-card domain types — shared by the loyalty module and the core facade.
//!
//! Moved here from `modules-loyalty` (ADR-61 / C26, 2026-09-28) so `kasirmu-core` can re-export
//! them without depending on a business module. Every impl moved with its type — inherent ones
//! because Rust requires that (E0116), trait ones because the types are local here. The hand-written
//! redacting `Debug` for `GiftCard` is preserved verbatim: moving a credential-bearing type must not
//! restore a derived impl that printed it.

use serde::{Deserialize, Serialize};

/// A loyalty tier defining the earning rate and multiplier for a group of customers.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct LoyaltyTier {
    /// Unique identifier for the tier.
    pub id: String,
    /// Display name (e.g. "Bronze", "Silver").
    pub name: String,
    /// Minimum lifetime points required to reach this tier.
    pub min_points: i64,
    /// Base points earned per minor unit of spend.
    pub points_per_unit: i64,
    /// Multiplier applied on top of base earnings, in fixed-point
    /// millionths (LOYALTY-01): 1.4× is `1_400_000`, never an f64. The
    /// old float column corrupted intent at write time and mis-rounded
    /// every exact .5 boundary in the points formula.
    pub earn_multiplier_millionths: i64,
    /// Hex colour for UI badge.
    pub colour: String,
    /// Display ordering (lower = higher priority).
    pub sort_order: i64,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
}

/// A customer's loyalty account — points balance and current tier.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct LoyaltyAccount {
    /// Internal row id (UUID v4).
    pub id: String,
    /// FK to `customers.id`.
    pub customer_id: String,
    /// Current redeemable points balance.
    pub points: i64,
    /// Total points earned over the lifetime of the account.
    pub lifetime_points: i64,
    /// FK to `loyalty_tiers.id` (current tier).
    pub tier_id: Option<String>,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
}

/// A single points transaction — earn, redeem, adjust, or expire.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct LoyaltyTransaction {
    /// Internal row id (UUID v4).
    pub id: String,
    /// FK to `loyalty_accounts.id`.
    pub account_id: String,
    /// FK to `sales.id`, when tied to a sale.
    pub sale_id: Option<String>,
    /// Points delta (positive for earn, negative for redeem).
    pub points: i64,
    /// Transaction type: "earn", "redeem", "adjust", "expire".
    pub txn_type: String,
    /// Human-readable description of the transaction.
    pub description: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
}

/// Account with tier info and recent transactions (returned by API).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct LoyaltyAccountWithDetails {
    /// The underlying loyalty account.
    pub account: LoyaltyAccount,
    /// Current tier details (if any tier is assigned).
    pub tier: Option<LoyaltyTier>,
    /// Most recent 5–20 transactions.
    pub recent_transactions: Vec<LoyaltyTransaction>,
    /// The next tier above the current one (if any).
    pub next_tier: Option<LoyaltyTier>,
    /// Points required to reach the next tier.
    pub points_to_next_tier: i64,
}

/// Points to deduct for a refund, rounding the CUMULATIVE refunded
/// share of the award (half-up, i128 — points never touch a float) and
/// returning the delta over `already_reversed`. Per-refund rounding
/// undershoots a full refund paid in pieces (award 3, refunds
/// 10%+10%+80% reverse 0+0+2); the cumulative target reverses exactly.
/// The cumulative share is capped at the sale total and the delta at
/// the award itself — as the lifetime-spend twin caps at the accrued
/// base — so an over-refund (duplicate refunds applied from two
/// terminals) never reverses more points than were earned, and a
/// prior reversal beyond the target reverses nothing rather than
/// crediting points back, and a negative prior reversal (corrupt
/// rows) reads as none already reversed — as the lifetime-spend
/// twin clamps its negative prior — never as headroom that inflates
/// a partial refund's delta past its cumulative target. `None` when
/// the target does not fit `i64`.
/// A non-positive sale total or cumulative refund reverses nothing.
#[must_use]
pub fn loyalty_reversal_delta(
    earned_points: i64,
    cumulative_refunded_minor: i64,
    sale_total_minor: i64,
    already_reversed: i64,
) -> Option<i64> {
    if sale_total_minor <= 0 || cumulative_refunded_minor <= 0 {
        return Some(0);
    }
    let share = cumulative_refunded_minor.min(sale_total_minor);
    let num = i128::from(earned_points) * i128::from(share);
    let den = i128::from(sale_total_minor);
    i64::try_from((num * 2 + den) / (den * 2))
        .ok()
        .map(|target| {
            target
                .saturating_sub(already_reversed.max(0))
                .clamp(0, earned_points.max(0))
        })
}

/// Base-currency lifetime spend to deduct for a refund, rounding the
/// CUMULATIVE refunded share of the accrued base total (half-up, i128 —
/// money never touches a float) and returning the delta over the share
/// already reversed at `prior_cumulative_refunded_minor`. Per-refund
/// rounding drifts both ways (base 10_000 on a 100_000_000 sale: thirds
/// reverse 9_999, sevenths 10_003); the cumulative target telescopes to
/// exactly the base total on a full refund in pieces, and clamping the
/// cumulative share to the sale total caps it there — never under, never
/// over. A missing or non-positive base mirrors the accrual basis
/// (`apply_customer_stats_on_completion`): the sale total itself. A
/// non-positive sale total has no share to take and reverses the raw
/// delta, as the legacy conversion did.
#[must_use]
pub fn lifetime_spend_reversal_delta(
    sale_base_total_minor: Option<i64>,
    cumulative_refunded_minor: i64,
    sale_total_minor: i64,
    prior_cumulative_refunded_minor: i64,
) -> i64 {
    if sale_total_minor <= 0 {
        // Clamp the prior at zero, as the main branch clamps its
        // cumulative share: a negative prior (corrupt rows) must not
        // inflate the delta past the cumulative refund itself.
        return cumulative_refunded_minor
            .saturating_sub(prior_cumulative_refunded_minor.max(0))
            .max(0);
    }
    let base = match sale_base_total_minor {
        Some(base) if base > 0 => base,
        _ => sale_total_minor,
    };
    let target = |cumulative: i64| {
        let share = cumulative.clamp(0, sale_total_minor);
        let num = i128::from(base) * i128::from(share);
        let den = i128::from(sale_total_minor);
        // `(num + den / 2) / den` is round-half-up; the doubled form
        // overflows i128 at base/sale extremes, this cannot (num < 2^126).
        i64::try_from((num + den / 2) / den).unwrap_or(i64::MAX)
    };
    target(cumulative_refunded_minor)
        .saturating_sub(target(prior_cumulative_refunded_minor))
        .max(0)
}

/// Exact points computation (LOYALTY-01): `round_half_up(base ×
/// multiplier_millionths / (100 × 1_000_000))` in i128 — no floats
/// anywhere. The old `(base as f64)/100.0 × multiplier` mis-rounded every
/// product landing on an exact .5 boundary (a $22.50 sale at
/// `points_per_unit=1` with a 1.4× tier earned 31 where decimal gives 32).
/// Half-up is defined toward +∞, the house convention shared with
/// `refunds.rs` (CRM-06). Inputs are non-negative in practice (sale
/// totals × positive `points_per_unit`); the floor-division normalization
/// keeps the rule uniform for any sign.
///
/// SATURATION is deliberate, and `compute_points_extremes_do_not_overflow`
/// (core `db/loyalty_tests.rs`) pins it: an out-of-range result becomes the largest
/// possible award rather than wrapping. Saturating is the right choice for a
/// LADDER -- wrapping would hand a customer a top tier after an enormous
/// purchase, which is the same wrong answer by a different route.
///
/// What the saturation inherits, though, is the trustworthiness of `base`.
/// That is not always a server-computed total: it arrives as
/// `total_minor.saturating_mul(points_per_unit)` at core `earn_points_with_conn`, and that `total_minor` is the earn basis chosen in
/// core `sales_lifecycle.rs` as `base_total_minor.unwrap_or(total)` -- where
/// `base_total_minor` is CLIENT-SUPPLIED (bridge pos/checkout.rs) and re-derived
/// by no server read. A client claiming a `base_total_minor` near `i64::MAX`
/// therefore saturates at the multiplication AND at the narrowing.
///
/// So the saturation is correct and the INPUT is the open question, and
/// bounding the input needs a real sale ceiling that is defined nowhere --
/// so it is not guessed here. The sibling consumer of the same value behaves
/// differently by design rather than by weakness:
/// `accrue_lifetime_spend_in_tx` (customers.rs) is a plain SQL
/// `total_spent_minor + ?1`, so SQLite RAISES on overflow and
/// `sales_lifecycle.rs` logs it non-fatally. Points saturate, spend refuses.
#[must_use]
pub fn compute_points(base: i64, multiplier_millionths: i64) -> i64 {
    const DEN: i128 = 100 * 1_000_000;
    let num = i128::from(base) * i128::from(multiplier_millionths);
    let mut q = num / DEN;
    let mut r = num % DEN;
    if r < 0 {
        q -= 1;
        r += DEN;
    }
    if r * 2 >= DEN {
        q += 1;
    }
    // Saturation keeps the sign: a hugely negative product must not
    // wrap into the largest possible award.
    i64::try_from(q).unwrap_or(if q < 0 { i64::MIN } else { i64::MAX })
}

/// A gift card with current balance and status.
///
/// A `pin` field lived here until 2026-09-29. It was removed rather than
/// hashed: nothing ever verified it, and `skip_serializing` meant the value
/// could not even be read back through the API that returns the card, so it
/// was a write-only secret with no reader and no verifier. See
/// `20261015_gift_cards_drop_pin.sql` for the full reasoning, which follows the
/// KDS pairing-token removal of the day before.
#[derive(Clone, Serialize, Deserialize, specta::Type)]
pub struct GiftCard {
    /// Unique identifier.
    pub id: String,
    /// Human-readable card number (scannable barcode).
    pub card_number: String,
    /// Initial loaded value in minor units.
    pub initial_balance_minor: i64,
    /// Current redeemable value in minor units.
    pub current_balance_minor: i64,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Card status: active, frozen, redeemed, expired.
    pub status: String,
    /// Customer name this card was issued to (optional).
    pub issued_to: String,
    /// ISO-8601 issue date.
    pub issue_date: String,
    /// ISO-8601 expiry date (optional).
    pub expiry_date: Option<String>,
    /// Staff id who created this card.
    pub created_by: Option<String>,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
}

impl std::fmt::Debug for GiftCard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Manual: `card_number` is the sole bearer credential since the
        // PIN was removed — whoever holds it can redeem the balance —
        // so it must never reach a log line through a stray `{:?}`.
        // `id` stays as the log-safe handle.
        f.debug_struct("GiftCard")
            .field("id", &self.id)
            .field("card_number", &"<redacted>")
            .field("initial_balance_minor", &self.initial_balance_minor)
            .field("current_balance_minor", &self.current_balance_minor)
            .field("currency", &self.currency)
            .field("status", &self.status)
            .field("issued_to", &self.issued_to)
            .field("issue_date", &self.issue_date)
            .field("expiry_date", &self.expiry_date)
            .field("created_by", &self.created_by)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// A single gift card transaction — issue, redeem, topup, refund.
#[derive(Clone, Serialize, Deserialize, specta::Type)]
pub struct GiftCardTransaction {
    /// Unique identifier.
    pub id: String,
    /// FK to `gift_cards.id`.
    pub gift_card_id: String,
    /// FK to `sales.id`, when tied to a sale.
    pub sale_id: Option<String>,
    /// Transaction type: issue, redeem, topup, refund.
    pub txn_type: String,
    /// Amount delta in minor units (positive for add, negative for deduct).
    pub amount_minor: i64,
    /// Balance after this transaction.
    pub balance_after_minor: i64,
    /// Human-readable notes.
    pub notes: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
}

impl std::fmt::Debug for GiftCardTransaction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Manual: issue/top-up ledger notes embed the full card
        // number -- the sole bearer credential since the PIN was
        // removed -- including in rows stored before any note-format
        // change, so `notes` must never reach a log line through a
        // stray `{:?}` (directly or via a wrapper nesting this type).
        // The remaining fields stay visible for diagnosis.
        f.debug_struct("GiftCardTransaction")
            .field("id", &self.id)
            .field("gift_card_id", &self.gift_card_id)
            .field("sale_id", &self.sale_id)
            .field("txn_type", &self.txn_type)
            .field("amount_minor", &self.amount_minor)
            .field("balance_after_minor", &self.balance_after_minor)
            .field("notes", &"<redacted>")
            .field("created_at", &self.created_at)
            .finish()
    }
}

/// Gift card with recent transactions (returned by detail API).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct GiftCardWithTransactions {
    /// Gift card entity.
    pub card: GiftCard,
    /// Associated transactions.
    pub transactions: Vec<GiftCardTransaction>,
}

/// Input payload for issuing a new gift card.
#[derive(Clone, Serialize, Deserialize, specta::Type)]
pub struct IssueGiftCardInput {
    /// Card number.
    pub card_number: String,
    /// Initial amount minor.
    pub initial_amount_minor: i64,
    /// Currency.
    pub currency: String,
    /// Optional issued to customer.
    pub issued_to: Option<String>,
    /// Staff user ID created by.
    pub created_by: String,
    /// Optional expiry date.
    pub expiry_date: Option<String>,
}

impl std::fmt::Debug for IssueGiftCardInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Manual, as `GiftCard`: the issuance payload carries the same
        // bearer `card_number` and must not print it.
        f.debug_struct("IssueGiftCardInput")
            .field("card_number", &"<redacted>")
            .field("initial_amount_minor", &self.initial_amount_minor)
            .field("currency", &self.currency)
            .field("issued_to", &self.issued_to)
            .field("created_by", &self.created_by)
            .field("expiry_date", &self.expiry_date)
            .finish()
    }
}

/// Filter options for listing gift cards.
#[derive(Clone, Default, Serialize, Deserialize, specta::Type)]
pub struct GiftCardFilter {
    /// Optional search term.
    pub search: Option<String>,
    /// Optional status filter.
    pub status: Option<String>,
    /// Optional issued_to filter.
    pub issued_to: Option<String>,
    /// Optional min_balance filter.
    pub min_balance: Option<i64>,
}

impl std::fmt::Debug for GiftCardFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Manual, as `GiftCard`: `search` is matched against
        // `card_number` too, so it can carry the full bearer
        // credential verbatim and must not print. Presence stays
        // visible; the remaining fields are not secret.
        f.debug_struct("GiftCardFilter")
            .field("search", &self.search.as_ref().map(|_| "<redacted>"))
            .field("status", &self.status)
            .field("issued_to", &self.issued_to)
            .field("min_balance", &self.min_balance)
            .finish()
    }
}

/// Result returned from a gift card redemption operation.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct RedeemGiftCardResult {
    /// Updated gift card.
    pub card: GiftCard,
    /// The redemption transaction.
    pub transaction: GiftCardTransaction,
}

#[cfg(test)]
#[path = "loyalty_tests.rs"]
mod tests;
