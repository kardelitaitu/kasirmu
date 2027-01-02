//! Sibling unit tests for `loyalty.rs` (AGENTS.md: no tests in production files).
//!
//! Moved here with the types from `modules/loyalty/src/models_tests.rs`; the assertions are
//! unchanged, including the one that pins the redacting `Debug`.

use super::*;

use proptest::prelude::*;

// ── LoyaltyTier ─────────────────────────────────────────────────

#[test]
fn loyalty_tier_serde_roundtrip() {
    let tier = LoyaltyTier {
        id: "tier-1".into(),
        name: "Gold".into(),
        min_points: 1000,
        points_per_unit: 2,
        earn_multiplier_millionths: 1_500_000,
        colour: "#FFD700".into(),
        sort_order: 1,
        created_at: "2025-01-01T00:00:00Z".into(),
    };
    let json = serde_json::to_string(&tier).unwrap();
    let back: LoyaltyTier = serde_json::from_str(&json).unwrap();
    assert_eq!(back.name, "Gold");
    assert_eq!(back.min_points, 1000);
    assert_eq!(back.earn_multiplier_millionths, 1_500_000);
    assert_eq!(back.points_per_unit, 2);
}

// ── LoyaltyAccount ──────────────────────────────────────────────

#[test]
fn loyalty_account_serde_roundtrip() {
    let acct = LoyaltyAccount {
        id: "acct-1".into(),
        customer_id: "cust-1".into(),
        points: 500,
        lifetime_points: 2000,
        tier_id: Some("tier-1".into()),
        updated_at: "2025-06-01T00:00:00Z".into(),
        created_at: "2025-01-01T00:00:00Z".into(),
    };
    let json = serde_json::to_string(&acct).unwrap();
    let back: LoyaltyAccount = serde_json::from_str(&json).unwrap();
    assert_eq!(back.points, 500);
    assert_eq!(back.lifetime_points, 2000);
    assert_eq!(back.tier_id.as_deref(), Some("tier-1"));
}

#[test]
fn loyalty_account_tier_id_nullable() {
    let acct = LoyaltyAccount {
        id: "acct-2".into(),
        customer_id: "cust-2".into(),
        points: 0,
        lifetime_points: 0,
        tier_id: None,
        updated_at: String::default(),
        created_at: String::default(),
    };
    let json = serde_json::to_string(&acct).unwrap();
    let back: LoyaltyAccount = serde_json::from_str(&json).unwrap();
    assert!(back.tier_id.is_none());
}

// ── LoyaltyTransaction ──────────────────────────────────────────

#[test]
fn loyalty_transaction_serde_roundtrip() {
    let txn = LoyaltyTransaction {
        id: "txn-1".into(),
        account_id: "acct-1".into(),
        sale_id: Some("sale-1".into()),
        points: 100,
        txn_type: "earn".into(),
        description: "Purchase reward".into(),
        created_at: "2025-06-01T00:00:00Z".into(),
    };
    let json = serde_json::to_string(&txn).unwrap();
    let back: LoyaltyTransaction = serde_json::from_str(&json).unwrap();
    assert_eq!(back.points, 100);
    assert_eq!(back.txn_type, "earn");
    assert_eq!(back.sale_id.as_deref(), Some("sale-1"));
}

#[test]
fn loyalty_transaction_negative_points_for_redeem() {
    let txn = LoyaltyTransaction {
        id: "txn-2".into(),
        account_id: "acct-1".into(),
        sale_id: None,
        points: -200,
        txn_type: "redeem".into(),
        description: "Redeemed at checkout".into(),
        created_at: String::default(),
    };
    let json = serde_json::to_string(&txn).unwrap();
    let back: LoyaltyTransaction = serde_json::from_str(&json).unwrap();
    assert_eq!(back.points, -200);
}

// ── GiftCard ────────────────────────────────────────────────────

#[test]
fn gift_card_serde_roundtrip() {
    let card = GiftCard {
        id: "gc-1".into(),
        card_number: "1234-5678-9012-3456".into(),
        initial_balance_minor: 50000,
        current_balance_minor: 35000,
        currency: "IDR".into(),
        status: "active".into(),
        issued_to: "John".into(),
        issue_date: "2025-01-01".into(),
        expiry_date: Some("2026-01-01".into()),
        created_by: Some("user-1".into()),
        updated_at: "2025-06-01".into(),
    };
    let json = serde_json::to_string(&card).unwrap();
    let back: GiftCard = serde_json::from_str(&json).unwrap();
    assert_eq!(back.card_number, "1234-5678-9012-3456");
    assert_eq!(back.current_balance_minor, 35000);
    assert_eq!(back.currency, "IDR");
    assert_eq!(back.status, "active");
    assert_eq!(back.expiry_date.as_deref(), Some("2026-01-01"));
}

#[test]
fn gift_card_nullable_fields() {
    let card = GiftCard {
        id: "gc-2".into(),
        card_number: "0000".into(),
        initial_balance_minor: 10000,
        current_balance_minor: 10000,
        currency: "USD".into(),
        status: "active".into(),
        issued_to: String::default(),
        issue_date: String::default(),
        expiry_date: None,
        created_by: None,
        updated_at: String::default(),
    };
    let json = serde_json::to_string(&card).unwrap();
    let back: GiftCard = serde_json::from_str(&json).unwrap();
    assert!(back.expiry_date.is_none());
    assert!(back.created_by.is_none());
}

#[test]
fn gift_card_debug_redacts_card_number() {
    // The card number is the sole bearer credential since the PIN was
    // removed: whoever holds it can redeem the balance. A stray `{:?}`
    // in a log line must not hand it out, while non-secret fields stay
    // visible for diagnosis. The issuance input carries the same number
    // and must redact it too.
    let card = GiftCard {
        id: "gc-debug".into(),
        card_number: "GC-SECRET-9876".into(),
        initial_balance_minor: 50000,
        current_balance_minor: 35000,
        currency: "IDR".into(),
        status: "active".into(),
        issued_to: "John".into(),
        issue_date: "2025-01-01".into(),
        expiry_date: None,
        created_by: None,
        updated_at: "2025-06-01".into(),
    };
    let dbg = format!("{card:?}");
    assert!(
        !dbg.contains("GC-SECRET-9876"),
        "GiftCard Debug leaked card_number: {dbg}"
    );
    assert!(dbg.contains("<redacted>"), "{dbg}");
    assert!(dbg.contains("gc-debug"), "{dbg}");
    assert!(dbg.contains("35000"), "{dbg}");
    assert!(dbg.contains("active"), "{dbg}");

    let input = IssueGiftCardInput {
        card_number: "GC-SECRET-9876".into(),
        initial_amount_minor: 50000,
        currency: "IDR".into(),
        issued_to: None,
        created_by: "user-1".into(),
        expiry_date: None,
    };
    let dbg = format!("{input:?}");
    assert!(
        !dbg.contains("GC-SECRET-9876"),
        "IssueGiftCardInput Debug leaked card_number: {dbg}"
    );
    assert!(dbg.contains("<redacted>"), "{dbg}");
    assert!(dbg.contains("50000"), "{dbg}");
}

// ── GiftCardTransaction ─────────────────────────────────────────

#[test]
fn gift_card_transaction_serde_roundtrip() {
    let txn = GiftCardTransaction {
        id: "gct-1".into(),
        gift_card_id: "gc-1".into(),
        sale_id: Some("sale-1".into()),
        txn_type: "redeem".into(),
        amount_minor: -5000,
        balance_after_minor: 30000,
        notes: "Used at checkout".into(),
        created_at: "2025-06-01".into(),
    };
    let json = serde_json::to_string(&txn).unwrap();
    let back: GiftCardTransaction = serde_json::from_str(&json).unwrap();
    assert_eq!(back.amount_minor, -5000);
    assert_eq!(back.balance_after_minor, 30000);
    assert_eq!(back.txn_type, "redeem");
}

#[test]
fn gift_card_transaction_debug_redacts_notes() {
    // Issue/top-up ledger notes embed the full card number (the sole
    // bearer credential since PIN removal), including in rows stored
    // before any note-format change. A derived Debug on the
    // transaction -- or on a wrapper nesting it -- must therefore
    // never print `notes`, while non-secret fields stay visible and
    // serialization still carries the stored note verbatim.
    let txn = GiftCardTransaction {
        id: "gct-debug".into(),
        gift_card_id: "gc-debug".into(),
        sale_id: None,
        txn_type: "issue".into(),
        amount_minor: 50000,
        balance_after_minor: 50000,
        notes: "Issued gift card GC-SECRET-9876 with 500.00".into(),
        created_at: "2025-06-01".into(),
    };
    let dbg = format!("{txn:?}");
    assert!(
        !dbg.contains("GC-SECRET-9876"),
        "GiftCardTransaction Debug leaked card number from notes: {dbg}"
    );
    assert!(
        !dbg.contains("Issued gift card"),
        "GiftCardTransaction Debug printed notes: {dbg}"
    );
    assert!(dbg.contains("<redacted>"), "{dbg}");
    assert!(dbg.contains("gct-debug"), "{dbg}");
    assert!(dbg.contains("issue"), "{dbg}");
    assert!(dbg.contains("50000"), "{dbg}");

    let wrapped = GiftCardWithTransactions {
        card: GiftCard {
            id: "gc-debug".into(),
            card_number: "GC-SECRET-9876".into(),
            initial_balance_minor: 50000,
            current_balance_minor: 50000,
            currency: "IDR".into(),
            status: "active".into(),
            issued_to: String::default(),
            issue_date: "2025-06-01".into(),
            expiry_date: None,
            created_by: None,
            updated_at: "2025-06-01".into(),
        },
        transactions: vec![txn.clone()],
    };
    let dbg = format!("{wrapped:?}");
    assert!(
        !dbg.contains("GC-SECRET-9876"),
        "GiftCardWithTransactions Debug leaked card number: {dbg}"
    );

    let json = serde_json::to_string(&txn).unwrap();
    assert!(json.contains("GC-SECRET-9876"), "{json}");
}

// ── LoyaltyAccountWithDetails ───────────────────────────────────

#[test]
fn loyalty_account_with_details_serde_roundtrip() {
    let details = LoyaltyAccountWithDetails {
        account: LoyaltyAccount {
            id: "acct-1".into(),
            customer_id: "cust-1".into(),
            points: 500,
            lifetime_points: 2000,
            tier_id: Some("tier-1".into()),
            updated_at: String::default(),
            created_at: String::default(),
        },
        tier: Some(LoyaltyTier {
            id: "tier-1".into(),
            name: "Gold".into(),
            min_points: 1000,
            points_per_unit: 2,
            earn_multiplier_millionths: 1_500_000,
            colour: "#FFD700".into(),
            sort_order: 1,
            created_at: String::default(),
        }),
        recent_transactions: vec![],
        next_tier: None,
        points_to_next_tier: 500,
    };
    let json = serde_json::to_string(&details).unwrap();
    let back: LoyaltyAccountWithDetails = serde_json::from_str(&json).unwrap();
    assert_eq!(back.account.points, 500);
    assert_eq!(back.tier.as_ref().unwrap().name, "Gold");
    assert!(back.next_tier.is_none());
    assert_eq!(back.points_to_next_tier, 500);
}

// ── GiftCardWithTransactions ────────────────────────────────────

#[test]
fn gift_card_with_transactions_serde_roundtrip() {
    let g = GiftCardWithTransactions {
        card: GiftCard {
            id: "gc-1".into(),
            card_number: "1111".into(),
            initial_balance_minor: 10000,
            current_balance_minor: 5000,
            currency: "USD".into(),
            status: "active".into(),
            issued_to: String::default(),
            issue_date: String::default(),
            expiry_date: None,
            created_by: None,
            updated_at: String::default(),
        },
        transactions: vec![],
    };
    let json = serde_json::to_string(&g).unwrap();
    let back: GiftCardWithTransactions = serde_json::from_str(&json).unwrap();
    assert_eq!(back.card.current_balance_minor, 5000);
    assert!(back.transactions.is_empty());
}

// ── IssueGiftCardInput ──────────────────────────────────────────

#[test]
fn issue_gift_card_input_serde_roundtrip() {
    let input = IssueGiftCardInput {
        card_number: "9999".into(),
        initial_amount_minor: 25000,
        currency: "IDR".into(),
        issued_to: Some("Jane".into()),
        created_by: "user-1".into(),
        expiry_date: None,
    };
    let json = serde_json::to_string(&input).unwrap();
    let back: IssueGiftCardInput = serde_json::from_str(&json).unwrap();
    assert_eq!(back.card_number, "9999");
    assert_eq!(back.initial_amount_minor, 25000);
    assert_eq!(back.created_by, "user-1");
}

// ── GiftCardFilter ──────────────────────────────────────────────

#[test]
fn gift_card_filter_default_is_empty() {
    let f = GiftCardFilter::default();
    assert!(f.search.is_none());
    assert!(f.status.is_none());
    assert!(f.issued_to.is_none());
    assert!(f.min_balance.is_none());
}

#[test]
fn gift_card_filter_serde_roundtrip() {
    let f = GiftCardFilter {
        search: Some("card".into()),
        status: Some("active".into()),
        issued_to: Some("John".into()),
        min_balance: Some(1000),
    };
    let json = serde_json::to_string(&f).unwrap();
    let back: GiftCardFilter = serde_json::from_str(&json).unwrap();
    assert_eq!(back.search.as_deref(), Some("card"));
    assert_eq!(back.min_balance, Some(1000));
}

#[test]
fn gift_card_filter_debug_redacts_search_term() {
    // The search term is matched against `card_number` as well as
    // `issued_to` (gift_card_list_query), and staff search by the full
    // number: it can carry the sole bearer credential verbatim. Like
    // GiftCard and IssueGiftCardInput, a stray `{:?}` must not hand it
    // to a log line, while the non-secret filter fields stay visible
    // and an absent search stays absent.
    let f = GiftCardFilter {
        search: Some("GC-SECRET-9876".into()),
        status: Some("active".into()),
        issued_to: Some("John".into()),
        min_balance: Some(1000),
    };
    let dbg = format!("{f:?}");
    assert!(
        !dbg.contains("GC-SECRET-9876"),
        "GiftCardFilter Debug leaked search term: {dbg}"
    );
    assert!(dbg.contains("<redacted>"), "{dbg}");
    assert!(dbg.contains("active"), "{dbg}");
    assert!(dbg.contains("John"), "{dbg}");
    assert!(dbg.contains("1000"), "{dbg}");

    let dbg = format!("{:?}", GiftCardFilter::default());
    assert!(dbg.contains("search: None"), "{dbg}");
    assert!(!dbg.contains("<redacted>"), "{dbg}");
}

// ── RedeemGiftCardResult ────────────────────────────────────────

#[test]
fn redeem_gift_card_result_serde_roundtrip() {
    let r = RedeemGiftCardResult {
        card: GiftCard {
            id: "gc-1".into(),
            card_number: "1111".into(),
            initial_balance_minor: 10000,
            current_balance_minor: 5000,
            currency: "USD".into(),
            status: "active".into(),
            issued_to: String::default(),
            issue_date: String::default(),
            expiry_date: None,
            created_by: None,
            updated_at: String::default(),
        },
        transaction: GiftCardTransaction {
            id: "gct-1".into(),
            gift_card_id: "gc-1".into(),
            sale_id: None,
            txn_type: "redeem".into(),
            amount_minor: -5000,
            balance_after_minor: 5000,
            notes: String::default(),
            created_at: String::default(),
        },
    };
    let json = serde_json::to_string(&r).unwrap();
    let back: RedeemGiftCardResult = serde_json::from_str(&json).unwrap();
    assert_eq!(back.card.current_balance_minor, 5000);
    assert_eq!(back.transaction.amount_minor, -5000);
}

#[test]
fn gift_card_has_no_pin_surface_at_all() {
    // Replaces the former `gift_card_pin_is_never_serialized_or_debugged`
    // (MSL-10). That test pinned the *redaction* of a field that no longer
    // exists; this pins the stronger property that replaced it — there is no
    // PIN anywhere on the card, in the JSON, or in the Debug dump.
    //
    // The field was removed 2026-09-29 (migration 20261015_gift_cards_drop_pin.sql)
    // because nothing ever verified it and `skip_serializing` meant it could
    // not even be read back: a write-only secret with no reader.
    let card = GiftCard {
        id: "gc-1".into(),
        card_number: "9999".into(),
        initial_balance_minor: 25000,
        current_balance_minor: 25000,
        currency: "USD".into(),
        status: "active".into(),
        issued_to: "Jane".into(),
        issue_date: "2026-08-30".into(),
        expiry_date: None,
        created_by: Some("user-1".into()),
        updated_at: "2026-08-30T00:00:00Z".into(),
    };

    let json = serde_json::to_string(&card).unwrap();
    assert!(
        !json.contains("\"pin\""),
        "serialized JSON must carry no pin field"
    );

    let dbg = format!("{card:?}");
    assert!(
        !dbg.contains("pin"),
        "Debug output must not mention a pin field"
    );

    let back: GiftCard = serde_json::from_str(&json).unwrap();
    assert_eq!(back.id, "gc-1");
    assert_eq!(back.card_number, "9999");
}

#[test]
fn issue_input_has_no_pin_field() {
    // The issuance payload lost `pin` in the same change. A payload from an
    // older client that still sends one must not fail — unknown fields are
    // ignored by default, which is what keeps the wire compatible.
    let legacy = r#"{"card_number":"1111","pin":"1234","initial_amount_minor":100,
                     "currency":"USD","created_by":"staff"}"#;
    let input: IssueGiftCardInput = serde_json::from_str(legacy).unwrap();
    assert_eq!(input.card_number, "1111");
    assert_eq!(input.initial_amount_minor, 100);

    let json = serde_json::to_string(&input).unwrap();
    assert!(
        !json.contains("\"pin\""),
        "issuance payload must not carry a pin field"
    );
}

#[test]
fn loyalty_reversal_delta_rounds_cumulatively() {
    // Award 3 on 30: cumulative 3 -> 0, 6 -> 1, 30 -> 3 (deltas 0/1/2).
    assert_eq!(loyalty_reversal_delta(3, 3, 30, 0), Some(0));
    assert_eq!(loyalty_reversal_delta(3, 6, 30, 0), Some(1));
    assert_eq!(loyalty_reversal_delta(3, 30, 30, 1), Some(2));
    // Half-up boundary and degenerate inputs.
    assert_eq!(loyalty_reversal_delta(1, 50, 100, 0), Some(1));
    assert_eq!(loyalty_reversal_delta(10, 0, 100, 0), Some(0));
    assert_eq!(loyalty_reversal_delta(10, 50, 0, 0), Some(0));
    assert_eq!(loyalty_reversal_delta(10, -5, 100, 0), Some(0));
}

#[test]
fn lifetime_spend_reversal_delta_telescopes_exactly() {
    // Base 10_000 on a 100_000_000 sale, refunded in thirds then in
    // sevenths: per-refund rounding gives 9_999 / 10_003, the
    // cumulative delta sums to exactly the accrued base both ways.
    for pieces in [
        vec![33_333_333, 33_333_333, 33_333_334],
        vec![
            14_285_714, 14_285_714, 14_285_714, 14_285_714, 14_285_714, 14_285_714, 14_285_716,
        ],
    ] {
        let (mut prior, mut reversed) = (0, 0);
        for piece in pieces {
            let cumulative = prior + piece;
            reversed += lifetime_spend_reversal_delta(Some(10_000), cumulative, 100_000_000, prior);
            prior = cumulative;
        }
        assert_eq!(reversed, 10_000);
    }
    // Over-refund caps at the base total; a prior beyond the cumulative
    // (corrupt rows) reverses nothing rather than crediting.
    assert_eq!(
        lifetime_spend_reversal_delta(Some(10_000), 200_000_000, 100_000_000, 0),
        10_000
    );
    assert_eq!(lifetime_spend_reversal_delta(Some(10_000), 50, 100, 80), 0);
    // Missing/non-positive base mirrors the accrual basis (sale total),
    // so a zero base still reverses instead of stranding lifetime spend.
    assert_eq!(lifetime_spend_reversal_delta(None, 30, 100, 0), 30);
    assert_eq!(lifetime_spend_reversal_delta(Some(0), 100, 100, 30), 70);
    assert_eq!(lifetime_spend_reversal_delta(Some(-5), 100, 100, 0), 100);
    // Half-up boundary, raw delta without a denominator, and the
    // unrepresentable-conversion clamp (never wraps into a credit).
    assert_eq!(lifetime_spend_reversal_delta(Some(1), 50, 100, 0), 1);
    assert_eq!(lifetime_spend_reversal_delta(Some(10_000), 70, 0, 20), 50);
    assert_eq!(
        lifetime_spend_reversal_delta(Some(i64::MAX), 1_000, 1, 0),
        i64::MAX
    );
}

#[test]
fn loyalty_reversal_delta_nonpositive_cumulative_and_overflow() {
    // A non-positive cumulative refund reverses nothing even when a
    // prior reversal is already recorded: the delta must not go
    // negative and credit points back (mutation pin: `<= 0` -> `< 0`
    // returned `Some(-5)` for the first case).
    assert_eq!(loyalty_reversal_delta(10, 0, 100, 5), Some(0));
    assert_eq!(loyalty_reversal_delta(10, -5, 100, 5), Some(0));
    // The share cap binds even at the extreme: an over-refund of a
    // maximal award reverses exactly the award (the capped target
    // always fits i64), never a wrapped or doubled deduction. The
    // exact-fit boundary reverses the whole award too.
    assert_eq!(loyalty_reversal_delta(i64::MAX, 2, 1, 0), Some(i64::MAX));
    assert_eq!(loyalty_reversal_delta(i64::MAX, 1, 1, 0), Some(i64::MAX));
}

#[test]
fn lifetime_spend_reversal_delta_negative_prior_and_raw_floor() {
    // A negative prior cumulative (corrupt rows) clamps to zero, so a
    // full refund reverses exactly the accrued base and never more
    // (mutation pin: dropping the clamp's lower bound reversed
    // 19_999 of a 10_000 base here).
    assert_eq!(
        lifetime_spend_reversal_delta(Some(10_000), 100, 100, -100),
        10_000
    );
    assert_eq!(lifetime_spend_reversal_delta(Some(10_000), -50, 100, 0), 0);
    // The no-denominator branch floors at zero too: a prior beyond
    // the cumulative reverses nothing rather than crediting lifetime
    // spend back (mutation pin: removing that branch's `max(0)`).
    assert_eq!(lifetime_spend_reversal_delta(Some(10_000), 20, 0, 70), 0);
    assert_eq!(lifetime_spend_reversal_delta(None, 20, -100, 70), 0);
}

#[test]
fn loyalty_reversal_never_exceeds_the_award() {
    // Over-refund (cumulative refunded beyond the sale total, e.g.
    // duplicate refunds applied from two terminals) caps at the award,
    // exactly as the lifetime-spend twin caps at the accrued base:
    // the parts of a reversal must never sum past the whole.
    assert_eq!(loyalty_reversal_delta(10, 200, 100, 0), Some(10));
    assert_eq!(loyalty_reversal_delta(10, 200, 100, 4), Some(6));
    // A prior reversal already beyond the cumulative target (corrupt
    // rows) reverses nothing rather than crediting points back.
    assert_eq!(loyalty_reversal_delta(10, 50, 100, 8), Some(0));
    // A corrupt negative prior reversal cannot inflate the delta
    // past the award either.
    assert_eq!(loyalty_reversal_delta(10, 100, 100, -5), Some(10));
}

#[test]
fn loyalty_reversal_negative_prior_cannot_inflate_partial_delta() {
    // The lifetime-spend twin clamps a negative prior cumulative to
    // zero (corrupt rows); the points twin must too. Otherwise a
    // positive-points `refund_reversal` row (SUM(-points) < 0) makes
    // a 10% refund reverse 60% of the award, and a 1% refund whose
    // cumulative target is still zero reverse half of it -- the
    // parts would sum past the cumulative share they partition.
    assert_eq!(loyalty_reversal_delta(10, 10, 100, -5), Some(1));
    assert_eq!(loyalty_reversal_delta(10, 1, 100, -5), Some(0));
    assert_eq!(loyalty_reversal_delta(10, 50, 100, i64::MIN), Some(5));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Partition conservation: refunding a sale in any pieces (the
    /// last piece may over-refund past the sale total) reverses
    /// points piece by piece whose sum is exactly the cumulative
    /// half-up share of the award capped at the award itself, each
    /// delta non-negative, so no partition creates or loses a point.
    #[test]
    fn loyalty_reversal_partition_conserves_award(
        earned in 0_i64..=10_000,
        sale_total in 1_i64..=100_000,
        pieces in prop::collection::vec(0_i64..=60_000, 1..=8),
    ) {
        let mut cumulative: i64 = 0;
        let mut reversed: i64 = 0;
        for piece in &pieces {
            cumulative += piece;
            let delta = loyalty_reversal_delta(earned, cumulative, sale_total, reversed)
                .expect("bounded inputs cannot overflow");
            prop_assert!(delta >= 0, "delta never credits points back: {delta}");
            reversed += delta;
            prop_assert!(reversed <= earned, "parts never exceed the award");
        }
        // Independent i128 oracle: half-up share of the capped
        // cumulative refund.
        let capped = i128::from(cumulative.min(sale_total));
        let expected = (2 * i128::from(earned) * capped + i128::from(sale_total))
            / (2 * i128::from(sale_total));
        prop_assert_eq!(i128::from(reversed), expected, "partition telescopes");
    }

    /// Partition conservation for the lifetime-spend twin, which had
    /// only fixed thirds/sevenths examples: refunding in any pieces
    /// (the last may over-refund) reverses base-currency spend whose
    /// parts sum to exactly the cumulative half-up share of the
    /// effective base, each delta non-negative. A non-positive base
    /// falls back to the sale total, so the oracle uses that too.
    #[test]
    fn lifetime_spend_reversal_partition_conserves_base(
        base in -5_000_i64..=10_000,
        sale_total in 1_i64..=100_000,
        pieces in prop::collection::vec(0_i64..=60_000, 1..=8),
    ) {
        let effective_base = if base > 0 { base } else { sale_total };
        let mut cumulative: i64 = 0;
        let mut reversed: i64 = 0;
        for piece in &pieces {
            let prior = cumulative;
            cumulative += piece;
            let delta =
                lifetime_spend_reversal_delta(Some(base), cumulative, sale_total, prior);
            prop_assert!(delta >= 0, "delta never credits spend back: {delta}");
            reversed += delta;
            prop_assert!(
                reversed <= effective_base,
                "parts never exceed the effective base"
            );
        }
        let capped = i128::from(cumulative.min(sale_total));
        let expected = (2 * i128::from(effective_base) * capped + i128::from(sale_total))
            / (2 * i128::from(sale_total));
        prop_assert_eq!(i128::from(reversed), expected, "partition telescopes");
    }
}

#[test]
fn reversal_deltas_at_i64_extremes_partition_exactly() {
    // Both twins at the top of the range: the penultimate minor unit
    // of a maximal sale reverses all but one unit of a maximal
    // award/base, and the final unit reverses exactly that one --
    // no i128 overflow in either rounding form, no wrapped credit.
    assert_eq!(
        loyalty_reversal_delta(i64::MAX, i64::MAX - 1, i64::MAX, 0),
        Some(i64::MAX - 1)
    );
    assert_eq!(
        loyalty_reversal_delta(i64::MAX, i64::MAX, i64::MAX, i64::MAX - 1),
        Some(1)
    );
    assert_eq!(
        lifetime_spend_reversal_delta(Some(i64::MAX), i64::MAX - 1, i64::MAX, 0),
        i64::MAX - 1
    );
    assert_eq!(
        lifetime_spend_reversal_delta(Some(i64::MAX), i64::MAX, i64::MAX, i64::MAX - 1),
        1
    );
    // A negative award reverses nothing even on a full refund.
    assert_eq!(
        loyalty_reversal_delta(i64::MIN, i64::MAX, i64::MAX, 0),
        Some(0)
    );
    assert_eq!(loyalty_reversal_delta(-10, 100, 100, 0), Some(0));
}

#[test]
fn lifetime_spend_legacy_branch_negative_prior_cannot_inflate_delta() {
    // The main branch clamps a negative prior cumulative to zero
    // (corrupt rows), and the loyalty twin clamps a negative prior
    // reversal the same way. The no-denominator legacy branch must
    // too: otherwise a negative prior (e.g. SUM of corrupt negative
    // refund rows) makes the delta exceed the cumulative refund
    // itself, deducting lifetime spend that was never refunded --
    // and a still-negative cumulative deducts spend at all.
    assert_eq!(lifetime_spend_reversal_delta(Some(10_000), 20, 0, -5), 20);
    assert_eq!(lifetime_spend_reversal_delta(Some(10_000), 0, 0, -100), 0);
    assert_eq!(lifetime_spend_reversal_delta(None, -5, -100, -10), 0);
    assert_eq!(lifetime_spend_reversal_delta(None, 50, 0, i64::MIN), 50);
    // Honest legacy inputs are unchanged.
    assert_eq!(lifetime_spend_reversal_delta(Some(10_000), 70, 0, 20), 50);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Full-range oracle for the points twin: arbitrary i64 inputs
    /// (corrupt rows included) always yield `Some` delta in
    /// `0..=max(earned, 0)`, exactly the cumulative half-up target
    /// less the clamped prior reversal. No input mints points back
    /// or reverses more than was earned.
    #[test]
    fn loyalty_reversal_matches_i128_oracle_at_full_range(
        earned in any::<i64>(),
        cumulative in any::<i64>(),
        sale_total in any::<i64>(),
        already_reversed in any::<i64>(),
    ) {
        let expected: i128 = if sale_total <= 0 || cumulative <= 0 || earned <= 0 {
            0
        } else {
            let share = i128::from(cumulative.min(sale_total));
            let target = (2 * i128::from(earned) * share + i128::from(sale_total))
                / (2 * i128::from(sale_total));
            (target - i128::from(already_reversed.max(0)))
                .clamp(0, i128::from(earned))
        };
        let delta = loyalty_reversal_delta(earned, cumulative, sale_total, already_reversed)
            .expect("capped target always fits i64");
        prop_assert_eq!(i128::from(delta), expected);
        prop_assert!(delta >= 0 && delta <= earned.max(0));
    }

    /// Full-range oracle for the lifetime-spend twin, including the
    /// no-denominator legacy branch: arbitrary i64 inputs yield
    /// exactly the clamped cumulative-target delta, never negative,
    /// never past the effective base (main branch) or past the
    /// clamped cumulative refund (legacy branch).
    #[test]
    fn lifetime_spend_reversal_matches_i128_oracle_at_full_range(
        base in prop::option::of(any::<i64>()),
        cumulative in any::<i64>(),
        sale_total in any::<i64>(),
        prior in any::<i64>(),
    ) {
        let expected: i128 = if sale_total <= 0 {
            (i128::from(cumulative.max(0)) - i128::from(prior.max(0))).max(0)
        } else {
            let effective = match base {
                Some(b) if b > 0 => i128::from(b),
                _ => i128::from(sale_total),
            };
            let target = |c: i64| {
                let share = i128::from(c.clamp(0, sale_total));
                (2 * effective * share + i128::from(sale_total))
                    / (2 * i128::from(sale_total))
            };
            (target(cumulative) - target(prior)).max(0)
        };
        let delta = lifetime_spend_reversal_delta(base, cumulative, sale_total, prior);
        prop_assert_eq!(i128::from(delta), expected);
        prop_assert!(delta >= 0);
    }

    /// Twin parity and monotonicity: with the same positive base /
    /// award and no prior reversal, both twins return the identical
    /// delta for any cumulative refund (their rounding forms differ
    /// -- doubled vs `den / 2` -- so this pins them equal), and a
    /// larger cumulative refund never reverses less.
    #[test]
    fn reversal_twins_agree_and_are_monotone_in_cumulative(
        amount in 1_i64..=i64::MAX,
        sale_total in 1_i64..=i64::MAX,
        cum_a in any::<i64>(),
        cum_b in any::<i64>(),
    ) {
        let (lo, hi) = if cum_a <= cum_b { (cum_a, cum_b) } else { (cum_b, cum_a) };
        for cumulative in [lo, hi] {
            prop_assert_eq!(
                loyalty_reversal_delta(amount, cumulative, sale_total, 0),
                Some(lifetime_spend_reversal_delta(
                    Some(amount),
                    cumulative,
                    sale_total,
                    0
                ))
            );
        }
        prop_assert!(
            loyalty_reversal_delta(amount, lo, sale_total, 0).unwrap()
                <= loyalty_reversal_delta(amount, hi, sale_total, 0).unwrap()
        );
        prop_assert!(
            lifetime_spend_reversal_delta(Some(amount), lo, sale_total, 0)
                <= lifetime_spend_reversal_delta(Some(amount), hi, sale_total, 0)
        );
    }
}

#[test]
fn issue_gift_card_input_refuses_malformed_amount_and_optionals() {
    // Issuance mints stored value, so the payload door must refuse a
    // malformed amount rather than plausible-default it (the sync
    // pull-arm class): a missing/null/float/string/bool/over-range
    // `initial_amount_minor` is an error, never 0 or a rounded value,
    // and a duplicated amount key refuses instead of last-wins
    // minting the larger card. The same for the optionals: a
    // present-but-wrong-typed `expiry_date` must not read as absent
    // (that would mint a never-expiring card), nor `issued_to` as
    // unattributed. Missing or explicit-null optionals stay absent.
    let valid = r#"{"card_number":"GC-1","initial_amount_minor":100,
                    "currency":"IDR","created_by":"staff-1"}"#;
    let input: IssueGiftCardInput = serde_json::from_str(valid).unwrap();
    assert_eq!(input.initial_amount_minor, 100);
    assert!(input.issued_to.is_none());
    assert!(input.expiry_date.is_none());

    for malformed in [
        // Amount: missing, null, fractional, integral float, string,
        // bool, and one past i64::MAX.
        r#"{"card_number":"GC-1","currency":"IDR","created_by":"staff-1"}"#,
        r#"{"card_number":"GC-1","initial_amount_minor":null,"currency":"IDR","created_by":"staff-1"}"#,
        r#"{"card_number":"GC-1","initial_amount_minor":100.5,"currency":"IDR","created_by":"staff-1"}"#,
        r#"{"card_number":"GC-1","initial_amount_minor":100.0,"currency":"IDR","created_by":"staff-1"}"#,
        r#"{"card_number":"GC-1","initial_amount_minor":"100","currency":"IDR","created_by":"staff-1"}"#,
        r#"{"card_number":"GC-1","initial_amount_minor":true,"currency":"IDR","created_by":"staff-1"}"#,
        r#"{"card_number":"GC-1","initial_amount_minor":9223372036854775808,"currency":"IDR","created_by":"staff-1"}"#,
        // Duplicated amount key: refuse, never last-wins.
        r#"{"card_number":"GC-1","initial_amount_minor":100,"initial_amount_minor":999999,"currency":"IDR","created_by":"staff-1"}"#,
        // Optionals present but wrong-typed: refuse, never absent.
        r#"{"card_number":"GC-1","initial_amount_minor":100,"currency":"IDR","created_by":"staff-1","expiry_date":20260101}"#,
        r#"{"card_number":"GC-1","initial_amount_minor":100,"currency":"IDR","created_by":"staff-1","issued_to":123}"#,
        // Required identity fields missing.
        r#"{"initial_amount_minor":100,"currency":"IDR","created_by":"staff-1"}"#,
        r#"{"card_number":"GC-1","initial_amount_minor":100,"currency":"IDR"}"#,
    ] {
        assert!(
            serde_json::from_str::<IssueGiftCardInput>(malformed).is_err(),
            "malformed issuance payload must refuse: {malformed}"
        );
    }
}
