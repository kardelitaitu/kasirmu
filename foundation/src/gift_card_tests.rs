//! Tests for the pure gift-card decision logic extracted from core's
//! `db/gift_cards.rs`. Messages and check order are pinned verbatim:
//! they are the wire-visible refusals the core door has always returned.

use super::*;

use proptest::prelude::*;

fn card(status: &str, balance: i64, currency: &str) -> GiftCard {
    GiftCard {
        id: "card-1".into(),
        card_number: "GC-1".into(),
        initial_balance_minor: balance,
        current_balance_minor: balance,
        currency: currency.into(),
        status: status.into(),
        issued_to: String::new(),
        issue_date: "2026-01-01T00:00:00.000Z".into(),
        expiry_date: None,
        created_by: None,
        updated_at: "2026-01-01T00:00:00.000Z".into(),
    }
}

fn issue(amount: i64, number: &str, currency: &str) -> IssueGiftCardInput {
    IssueGiftCardInput {
        card_number: number.into(),
        initial_amount_minor: amount,
        currency: currency.into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    }
}

fn sale() -> SaleSettlementRow {
    SaleSettlementRow {
        status: "pending".into(),
        tenant_id: LOCAL_TENANT_ID.into(),
        store_id: None,
        total_minor: 10_000,
        tip_minor: 0,
        service_charge_minor: 0,
        currency: "IDR".into(),
    }
}

fn validation(err: GiftCardRefusal) -> (&'static str, String) {
    match err {
        GiftCardRefusal::Validation { field, message } => (field, message),
        other => panic!("expected validation refusal, got {other:?}"),
    }
}

#[test]
fn issue_validation_order_and_canonical_currency() {
    assert_eq!(
        validation(validate_issue_input(&issue(0, "GC-1", "IDR")).unwrap_err()),
        (
            "initial_amount_minor",
            "initial amount must be positive".into()
        )
    );
    let (field, message) =
        validation(validate_issue_input(&issue(MAX_MINOR_UNITS + 1, "GC-1", "IDR")).unwrap_err());
    assert_eq!(field, "initial_amount_minor");
    assert!(message.contains("exceeds the maximum"), "{message}");
    assert_eq!(
        validation(validate_issue_input(&issue(100, "  ", "IDR")).unwrap_err()).0,
        "card_number"
    );
    // Garbled codes are refused, never minted; a lower-case code is
    // canonicalised so later doors string-compare equal.
    for bad in ["", "ID", "I1R"] {
        let (field, message) =
            validation(validate_issue_input(&issue(100, "GC-1", bad)).unwrap_err());
        assert_eq!(field, "currency", "{bad:?}");
        assert!(message.contains("3-letter ISO-4217"), "{message}");
    }
    assert_eq!(
        validate_issue_input(&issue(100, "GC-1", " IDR ")).unwrap(),
        "IDR"
    );
    assert_eq!(
        validate_issue_input(&issue(100, "GC-1", "idr")).unwrap(),
        "IDR"
    );
}

#[test]
fn issue_validation_refuses_unredeemable_expiry_and_blank_creator() {
    // AGENT3-1638-GIFTCARD-ISSUE-EXPIRY-01: a garbage expiry minted an
    // active card the redeem door treats as expired (unparseable stored
    // expiry falls back to the epoch), locking the stored value. The
    // issue door must refuse anything the redeem door cannot parse —
    // including a date-only or whitespace-padded value, which core
    // would store verbatim.
    for bad in ["garbage", "", "  ", "2099-01-01", " 2099-01-01T00:00:00Z "] {
        let mut input = issue(100, "GC-1", "IDR");
        input.expiry_date = Some(bad.into());
        let (field, message) = validation(validate_issue_input(&input).unwrap_err());
        assert_eq!(field, "expiry_date", "{bad:?}");
        assert!(message.contains("RFC 3339"), "{bad:?}: {message}");
    }
    // A parseable but already-past expiry is the same locked value:
    // refused with the redeem door's own expiry refusal.
    let mut past = issue(100, "GC-1", "IDR");
    past.expiry_date = Some("2020-01-01T00:00:00.000Z".into());
    assert_eq!(
        validation(validate_issue_input(&past).unwrap_err()),
        ("expiry_date", "gift card has expired".into())
    );
    // Blank creator: the card would mint with no accountable issuer.
    for blank in ["", "   "] {
        let mut input = issue(100, "GC-1", "IDR");
        input.created_by = blank.into();
        assert_eq!(
            validation(validate_issue_input(&input).unwrap_err()).0,
            "created_by",
            "{blank:?}"
        );
    }
    // Legitimate shapes still pass: no expiry, a future RFC 3339
    // expiry (Z or numeric offset, both parse at the redeem door).
    assert!(validate_issue_input(&issue(100, "GC-1", "IDR")).is_ok());
    for good in ["2099-01-01T00:00:00.000Z", "2099-01-01T00:00:00+07:00"] {
        let mut input = issue(100, "GC-1", "IDR");
        input.expiry_date = Some(good.into());
        assert_eq!(validate_issue_input(&input).unwrap(), "IDR", "{good}");
    }
}

#[test]
fn amount_validation_messages() {
    assert_eq!(
        validation(validate_redeem_amount(0).unwrap_err()).1,
        "redemption amount must be positive"
    );
    assert_eq!(
        validation(validate_top_up_amount(-1).unwrap_err()).1,
        "top-up amount must be positive"
    );
    let (field, message) = validation(validate_top_up_amount(MAX_MINOR_UNITS + 1).unwrap_err());
    assert_eq!(field, "amount_minor");
    assert!(message.starts_with("top-up amount "), "{message}");
    let (field, message) = validation(validate_redeem_amount(MAX_MINOR_UNITS + 1).unwrap_err());
    assert_eq!(field, "amount_minor");
    assert!(message.starts_with("redemption amount "), "{message}");
    assert!(validate_redeem_amount(1).is_ok());
    assert!(validate_redeem_amount(MAX_MINOR_UNITS).is_ok());
    assert!(validate_top_up_amount(MAX_MINOR_UNITS).is_ok());
}

#[test]
fn currency_mismatch_and_expiry_fail_safe() {
    assert!(refuse_currency_mismatch(None, "IDR").is_ok());
    assert!(refuse_currency_mismatch(Some("IDR"), "IDR").is_ok());
    assert_eq!(
        refuse_currency_mismatch(Some("USD"), "IDR").unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "USD".into())
    );
    let now = chrono::DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    assert!(refuse_expired_card_at(None, now).is_ok());
    assert!(refuse_expired_card_at(Some("2027-01-01T00:00:00Z"), now).is_ok());
    assert_eq!(
        validation(refuse_expired_card_at(Some("2026-01-01T00:00:00Z"), now).unwrap_err()),
        ("expiry_date", "gift card has expired".into())
    );
    // Unparseable stored expiry fails safe as expired.
    assert!(refuse_expired_card_at(Some("not-a-date"), now).is_err());
}

#[test]
fn card_validation_door_order() {
    // Status before currency; currency before balance.
    let frozen = card("frozen", 0, "IDR");
    assert_eq!(
        validation(validate_card_for_redemption(&frozen, 100, Some("USD")).unwrap_err()).0,
        "status"
    );
    let poor = card("active", 50, "IDR");
    assert_eq!(
        validate_card_for_redemption(&poor, 100, Some("USD")).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "USD".into())
    );
    assert_eq!(
        validation(validate_card_for_redemption(&poor, 100, Some("IDR")).unwrap_err()).1,
        "insufficient balance: have 50, requested 100"
    );
    assert!(validate_card_for_redemption(&poor, 50, None).is_ok());

    // Top-up accepts frozen, refuses redeemed; status before currency.
    assert!(validate_card_for_top_up(&frozen, Some("IDR")).is_ok());
    let redeemed = card("redeemed", 0, "IDR");
    assert_eq!(
        validation(validate_card_for_top_up(&redeemed, Some("USD")).unwrap_err()).1,
        "cannot top-up card with status: redeemed"
    );
}

#[test]
fn replay_amount_must_match() {
    assert!(validate_replay_amount(-200, 200, "sale-1", "IDR").is_ok());
    let (field, message) =
        validation(validate_replay_amount(-200, 300, "sale-1", "IDR").unwrap_err());
    assert_eq!(field, "amount_minor");
    assert!(message.contains("already redeemed"), "{message}");
    assert!(message.contains("sale-1"), "{message}");
}

#[test]
fn sale_scope_checks_in_order() {
    let mut row = sale();
    assert!(validate_sale_for_redemption(&row, "s1", "IDR", None).is_ok());

    row.tenant_id = "other".into();
    assert_eq!(
        validation(validate_sale_for_redemption(&row, "s1", "IDR", None).unwrap_err()).0,
        "tenant_id"
    );
    row.tenant_id = LOCAL_TENANT_ID.into();

    row.store_id = Some("store-a".into());
    assert!(validate_sale_for_redemption(&row, "s1", "IDR", Some("store-a")).is_ok());
    assert_eq!(
        validation(validate_sale_for_redemption(&row, "s1", "IDR", Some("store-b")).unwrap_err()).0,
        "store_id"
    );
    let (_, message) =
        validation(validate_sale_for_redemption(&row, "s1", "IDR", None).unwrap_err());
    assert!(message.contains("no primary store"), "{message}");
    row.store_id = None;

    row.status = "completed".into();
    assert_eq!(
        validation(validate_sale_for_redemption(&row, "s1", "IDR", None).unwrap_err()).1,
        "sale s1 is not open for settlement (status: completed)"
    );
    row.status = "active".into();

    assert_eq!(
        validate_sale_for_redemption(&row, "s1", "USD", None).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("USD".into(), "IDR".into())
    );
}

#[test]
fn redemption_due_is_rederived_from_lines() {
    let mut row = sale();
    // No line rows: stored total is the ceiling.
    assert_eq!(
        validate_redemption_due(4_000, &row, "s1", 0, 0, 0, 6_000).unwrap(),
        4_000
    );
    // Lines below the stored total cap the due (discounts).
    assert_eq!(
        validate_redemption_due(6_500, &row, "s1", 2, 6_000, 500, 0).unwrap(),
        6_500
    );
    // Tip and service charge join the line sum before the min.
    row.tip_minor = 1_000;
    row.service_charge_minor = 500;
    assert_eq!(
        validate_redemption_due(8_000, &row, "s1", 2, 6_000, 500, 0).unwrap(),
        8_000
    );
    // Nothing due, and over-due, refuse with the historical messages.
    assert_eq!(
        validation(validate_redemption_due(1, &row, "s1", 0, 0, 0, 10_000).unwrap_err()).1,
        "sale s1 has no amount due: total 10000 against 10000 already tendered"
    );
    assert_eq!(
        validation(validate_redemption_due(10_001, &row, "s1", 0, 0, 0, 0).unwrap_err()).1,
        "redemption of 10001 exceeds the amount due on sale s1 (10000)"
    );
    // Overflow in the line sum is a money-overflow refusal.
    assert_eq!(
        validate_redemption_due(1, &row, "s1", 1, i64::MAX, 1, 0).unwrap_err(),
        GiftCardRefusal::MoneyOverflow {
            left: i64::MAX,
            right: 1,
            currency: "IDR".into(),
        }
    );
}

#[test]
fn freeze_unfreeze_and_standalone_refusals() {
    assert!(validate_freeze_status("active").is_ok());
    assert_eq!(
        validation(validate_freeze_status("frozen").unwrap_err()).1,
        "cannot freeze card with status: frozen"
    );
    assert!(validate_unfreeze_status("frozen").is_ok());
    assert_eq!(
        validation(validate_unfreeze_status("active").unwrap_err()).1,
        "card is not frozen (status: active)"
    );
    let (field, message) = validation(standalone_redemption_refusal());
    assert_eq!(field, "sale_id");
    assert!(message.contains("ADR-82"), "{message}");
}

#[test]
fn ledger_notes_and_currency_fallback() {
    assert_eq!(parse_currency_or_usd("IDR").to_string(), "IDR");
    assert_eq!(parse_currency_or_usd("garbage!").to_string(), "USD");
    assert!(issue_ledger_note(5_000, "IDR").starts_with("Issued gift card with "));
    assert!(redeem_ledger_note(5_000, "IDR", "s1").ends_with(" on sale s1"));
    assert_eq!(top_up_ledger_note(5_000, "IDR"), "Top-up of 5000");
}

#[test]
fn ledger_notes_never_embed_the_bearer_card_number() {
    // The card number is the sole bearer credential (no PIN), and the
    // transaction row already carries gift_card_id, so a newly created
    // note must not copy the number into stored notes/logs.
    // The helpers take no card number at all, so a note cannot embed
    // one; pin the exact rendered notes so re-adding the number (or
    // any suffix) is a deliberate, visible change.
    assert_eq!(
        issue_ledger_note(5_000, "USD"),
        "Issued gift card with 50.00"
    );
    assert_eq!(top_up_ledger_note(5_000, "USD"), "Top-up of 50.00");
}

#[test]
fn list_query_shapes_and_escaping() {
    let empty = gift_card_list_query(&GiftCardFilter::default());
    assert!(!empty.sql.contains("WHERE"), "{}", empty.sql);
    assert!(empty.params.is_empty());

    let full = gift_card_list_query(&GiftCardFilter {
        search: Some("50%_\\".into()),
        status: Some("active".into()),
        issued_to: Some("cust".into()),
        min_balance: Some(5_000),
    });
    assert!(full.sql.contains("g.card_number LIKE ?1"), "{}", full.sql);
    assert!(full.sql.contains("g.status = ?2"), "{}", full.sql);
    assert!(full.sql.contains("g.issued_to LIKE ?3"), "{}", full.sql);
    assert!(
        full.sql.contains("g.current_balance_minor >= ?4"),
        "{}",
        full.sql
    );
    assert_eq!(
        full.params,
        vec![
            GiftCardListParam::Text("%50\\%\\_\\\\%".into()),
            GiftCardListParam::Text("active".into()),
            GiftCardListParam::Text("%cust%".into()),
            GiftCardListParam::MinBalance(5_000),
        ]
    );
}

#[test]
fn expiry_exact_instant_is_not_yet_expired() {
    // The card expires once `now` has PASSED the expiry instant; at
    // the instant itself it is still redeemable (mutation pin:
    // `now > expiry` -> `now >= expiry` survived).
    let expiry = "2026-06-01T00:00:00Z";
    let at = chrono::DateTime::parse_from_rfc3339(expiry)
        .unwrap()
        .with_timezone(&chrono::Utc);
    assert!(refuse_expired_card_at(Some(expiry), at).is_ok());
    let after = at + chrono::Duration::seconds(1);
    assert_eq!(
        validation(refuse_expired_card_at(Some(expiry), after).unwrap_err()).0,
        "expiry_date"
    );
}

#[test]
fn expired_card_refused_at_redemption_and_top_up_doors() {
    // Both money doors consult the expiry rule, in door order before
    // the currency check (mutation pins: removing the expiry call
    // from either door survived — only the helper was tested).
    let mut expired = card("active", 10_000, "IDR");
    expired.expiry_date = Some("2020-01-01T00:00:00Z".into());
    assert_eq!(
        validation(validate_card_for_redemption(&expired, 100, Some("USD")).unwrap_err()).0,
        "expiry_date"
    );
    assert_eq!(
        validation(validate_card_for_top_up(&expired, Some("USD")).unwrap_err()).0,
        "expiry_date"
    );
    // A frozen card passes the top-up status gate, so expiry is the
    // refusal that stops a top-up crediting a dead card.
    expired.status = "frozen".into();
    assert_eq!(
        validation(validate_card_for_top_up(&expired, Some("IDR")).unwrap_err()).0,
        "expiry_date"
    );
}

#[test]
fn list_query_search_matches_issued_to_and_clauses_conjoin() {
    // Search matches card number OR issued-to under the same
    // placeholder, distinct filters conjoin (never broaden), and
    // newest cards list first (mutation pins: dropping the
    // issued-to arm, joining with OR, and ASC order all survived).
    let full = gift_card_list_query(&GiftCardFilter {
        search: Some("cust".into()),
        status: Some("active".into()),
        issued_to: Some("cust".into()),
        min_balance: Some(5_000),
    });
    assert!(full.sql.contains("g.issued_to LIKE ?1"), "{}", full.sql);
    assert_eq!(full.sql.matches(" AND ").count(), 3, "{}", full.sql);
    assert!(
        full.sql.trim_end().ends_with("ORDER BY g.updated_at DESC"),
        "{}",
        full.sql
    );
}

#[test]
fn redemption_due_negative_tendered_cannot_inflate_past_ceiling() {
    // A negative tendered sum (corrupt/synced payment rows; every
    // producer writes non-negative splits) must not raise the amount
    // due above the sale ceiling: redeeming 15_000 of stored value
    // against a 10_000 sale creates money.
    let row = sale();
    assert_eq!(
        validate_redemption_due(10_000, &row, "s1", 0, 0, 0, -5_000).unwrap(),
        10_000
    );
    assert!(validate_redemption_due(10_001, &row, "s1", 0, 0, 0, -5_000).is_err());
    // Extreme stored values refuse instead of panicking on the
    // subtraction (release builds keep overflow checks on).
    let mut row = sale();
    row.total_minor = i64::MIN;
    assert!(validate_redemption_due(1, &row, "s1", 0, 0, 0, i64::MAX).is_err());
    // A replay against a corrupt i64::MIN ledger delta refuses
    // instead of panicking on its negation.
    assert!(validate_replay_amount(i64::MIN, 1, "s1", "IDR").is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Allocation conservation at the due door, over the full i64
    /// domain of every stored input: an accepted redemption is a
    /// positive amount no larger than a due that never exceeds the
    /// sale ceiling (the smaller of stored total and line parts),
    /// and every refusal is explained by that same oracle. A
    /// negative tendered sum counts as nothing tendered, never as
    /// headroom above the ceiling.
    #[test]
    fn redemption_due_never_exceeds_ceiling_or_panics(
        total in any::<i64>(),
        tip in any::<i64>(),
        service in any::<i64>(),
        line_rows in 0_i64..=3,
        line_sum in any::<i64>(),
        line_tax in any::<i64>(),
        tendered in any::<i64>(),
        amount in any::<i64>(),
    ) {
        let mut row = sale();
        row.total_minor = total;
        row.tip_minor = tip;
        row.service_charge_minor = service;
        let result =
            validate_redemption_due(amount, &row, "s1", line_rows, line_sum, line_tax, tendered);

        // Independent i128 oracle, mirroring the checked-add chain:
        // any intermediate leaving i64 is a money-overflow refusal.
        let mut parts = i128::from(line_sum);
        let mut overflow = false;
        for add in [line_tax, tip, service] {
            parts += i128::from(add);
            if parts > i128::from(i64::MAX) || parts < i128::from(i64::MIN) {
                overflow = true;
            }
        }
        if amount <= 0 || amount > MAX_MINOR_UNITS {
            prop_assert!(
                matches!(
                    result,
                    Err(GiftCardRefusal::Validation { field: "amount_minor", .. })
                ),
                "non-positive or past-ceiling amount refuses first: {result:?}"
            );
            return Ok(());
        }
        if line_rows > 0 && overflow {
            prop_assert!(
                matches!(result, Err(GiftCardRefusal::MoneyOverflow { .. })),
                "line-parts overflow must refuse as money overflow: {result:?}"
            );
            return Ok(());
        }
        let ceiling = if line_rows > 0 {
            i128::from(total).min(parts)
        } else {
            i128::from(total)
        };
        let due = ceiling - i128::from(tendered.max(0));
        match result {
            Ok(got) => {
                prop_assert!(amount > 0, "accepted amount must be positive");
                prop_assert!(
                    amount <= MAX_MINOR_UNITS,
                    "accepted amount within the money ceiling"
                );
                prop_assert!(due > 0, "accepted due must be positive");
                prop_assert!(i128::from(amount) <= due, "amount within due");
                prop_assert_eq!(i128::from(got), due, "due is ceiling minus tendered");
                prop_assert!(due <= ceiling, "due never exceeds the ceiling");
            }
            Err(e) => {
                prop_assert!(
                    amount <= 0 || due <= 0 || i128::from(amount) > due,
                    "refusal must be explained by the oracle: {e:?}"
                );
            }
        }
    }

    /// Sequential allocation: redeeming in any pieces against one
    /// card and one sale conserves both bounds — the parts redeemed
    /// never sum past the card balance or the sale ceiling, and the
    /// balance never goes negative.
    #[test]
    fn sequential_redemptions_conserve_balance_and_ceiling(
        balance in 0_i64..=100_000,
        ceiling in 0_i64..=100_000,
        amounts in prop::collection::vec(1_i64..=60_000, 1..=8),
    ) {
        let mut row = sale();
        row.total_minor = ceiling;
        let mut remaining = balance;
        let mut tendered: i64 = 0;
        let mut redeemed: i64 = 0;
        for amount in amounts {
            let card = card("active", remaining, "IDR");
            if validate_card_for_redemption(&card, amount, Some("IDR")).is_ok()
                && validate_redemption_due(amount, &row, "s1", 0, 0, 0, tendered).is_ok()
            {
                remaining -= amount;
                tendered += amount;
                redeemed += amount;
            }
            prop_assert!(remaining >= 0, "balance never negative");
            prop_assert!(tendered <= ceiling, "tendered never past the ceiling");
            prop_assert_eq!(redeemed, tendered, "every redeemed unit is tendered once");
            prop_assert!(
                redeemed <= balance.min(ceiling),
                "parts never exceed balance or ceiling"
            );
        }
    }

    /// Replay conservation over the full i64 domain: a replay is
    /// honoured exactly when it repeats the original positive,
    /// within-ceiling redemption, and never panics negating the
    /// stored delta.
    #[test]
    fn replay_amount_matches_exactly_without_panic(
        existing in any::<i64>(),
        amount in any::<i64>(),
    ) {
        let ok = validate_replay_amount(existing, amount, "s1", "IDR").is_ok();
        prop_assert_eq!(
            ok,
            amount > 0
                && amount <= MAX_MINOR_UNITS
                && i128::from(existing) == -i128::from(amount)
        );
    }
}

#[test]
fn door_order_when_multiple_checks_fail() {
    // Mutation pins: reordering any door's checks survived, because
    // every existing case fails exactly one check. The field named
    // in the refusal is wire-visible, so order is behaviour.
    for (amount, field) in [
        (0, "initial_amount_minor"),
        (MAX_MINOR_UNITS + 1, "initial_amount_minor"),
    ] {
        assert_eq!(
            validation(validate_issue_input(&issue(amount, "  ", "bad")).unwrap_err()).0,
            field,
            "amount {amount} is reported before card number and currency"
        );
    }
    assert_eq!(
        validation(validate_issue_input(&issue(100, "  ", "bad")).unwrap_err()).0,
        "card_number",
        "card number is reported before currency"
    );

    // Redemption: status before expiry, currency, and balance.
    let mut frozen_expired = card("frozen", 0, "IDR");
    frozen_expired.expiry_date = Some("2020-01-01T00:00:00Z".into());
    assert_eq!(
        validation(validate_card_for_redemption(&frozen_expired, 100, Some("USD")).unwrap_err()).0,
        "status"
    );
    // Top-up: a frozen card passes the status gate, so a wrong
    // denomination is the refusal it reports.
    assert_eq!(
        validate_card_for_top_up(&card("frozen", 0, "IDR"), Some("USD")).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "USD".into())
    );

    // Sale scope: tenant, then store, then open status, then currency.
    let mut row = sale();
    row.tenant_id = "other".into();
    row.store_id = Some("store-a".into());
    row.status = "completed".into();
    assert_eq!(
        validation(validate_sale_for_redemption(&row, "s1", "USD", Some("store-b")).unwrap_err()).0,
        "tenant_id"
    );
    row.tenant_id = LOCAL_TENANT_ID.into();
    assert_eq!(
        validation(validate_sale_for_redemption(&row, "s1", "USD", Some("store-b")).unwrap_err()).0,
        "store_id"
    );
    row.store_id = None;
    assert_eq!(
        validation(validate_sale_for_redemption(&row, "s1", "USD", None).unwrap_err()).0,
        "sale_id"
    );
}

#[test]
fn identity_and_denomination_comparisons_are_exact() {
    // Mutation pins: case-insensitive comparisons survived. Stored
    // codes are canonicalised at issue, so a differently-cased code
    // at a money door is a different denomination/tenant/status and
    // must refuse, never silently match.
    assert_eq!(
        refuse_currency_mismatch(Some("idr"), "IDR").unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "idr".into())
    );
    let mut row = sale();
    row.currency = "idr".into();
    assert_eq!(
        validate_sale_for_redemption(&row, "s1", "IDR", None).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "idr".into())
    );
    row.currency = "IDR".into();
    row.tenant_id = "DEFAULT".into();
    assert_eq!(
        validation(validate_sale_for_redemption(&row, "s1", "IDR", None).unwrap_err()).0,
        "tenant_id"
    );
    assert_eq!(
        validation(
            validate_card_for_redemption(&card("Active", 10_000, "IDR"), 100, None).unwrap_err()
        )
        .0,
        "status"
    );
}

#[test]
fn list_query_placeholder_numbering_without_earlier_filters() {
    // Mutation pins: hardcoding the full-filter placeholder numbers
    // (?2 status, ?3 issued-to) survived, because only the empty
    // and full shapes were pinned. A lone filter binds one
    // parameter, so its placeholder must be ?1 or SQLite sees an
    // unbound parameter.
    let status_only = gift_card_list_query(&GiftCardFilter {
        status: Some("active".into()),
        ..GiftCardFilter::default()
    });
    assert!(
        status_only.sql.contains("g.status = ?1"),
        "{}",
        status_only.sql
    );
    assert_eq!(
        status_only.params,
        vec![GiftCardListParam::Text("active".into())]
    );

    let issued_only = gift_card_list_query(&GiftCardFilter {
        issued_to: Some("cust".into()),
        ..GiftCardFilter::default()
    });
    assert!(
        issued_only.sql.contains("g.issued_to LIKE ?1"),
        "{}",
        issued_only.sql
    );
    assert_eq!(
        issued_only.params,
        vec![GiftCardListParam::Text("%cust%".into())]
    );

    let search_only = gift_card_list_query(&GiftCardFilter {
        search: Some("cust".into()),
        ..GiftCardFilter::default()
    });
    assert!(
        search_only.sql.contains("g.card_number LIKE ?1"),
        "{}",
        search_only.sql
    );
    assert!(
        search_only.sql.contains("g.issued_to LIKE ?1"),
        "{}",
        search_only.sql
    );
    assert_eq!(search_only.params.len(), 1);

    // Skipped filters do not consume placeholder numbers.
    let status_and_floor = gift_card_list_query(&GiftCardFilter {
        status: Some("active".into()),
        min_balance: Some(5_000),
        ..GiftCardFilter::default()
    });
    assert!(
        status_and_floor.sql.contains("g.status = ?1"),
        "{}",
        status_and_floor.sql
    );
    assert!(
        status_and_floor
            .sql
            .contains("g.current_balance_minor >= ?2"),
        "{}",
        status_and_floor.sql
    );
}

#[test]
fn expiry_offset_replay_sign_and_ledger_note_amounts() {
    // Mutation pin: ignoring the stored expiry's UTC offset
    // survived (all pinned expiries were Z-suffixed). 07:00+07:00
    // is 00:00Z: redeemable at that instant, expired one second on.
    let expiry = "2026-06-01T07:00:00+07:00";
    let at = chrono::DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    assert!(refuse_expired_card_at(Some(expiry), at).is_ok());
    assert_eq!(
        validation(
            refuse_expired_card_at(Some(expiry), at + chrono::Duration::seconds(1)).unwrap_err()
        )
        .0,
        "expiry_date"
    );

    // Mutation pin: negating the stored replay delta with abs()
    // survived. A positive stored delta is not a redemption (it is
    // a top-up/corrupt row), so replaying its magnitude must refuse
    // rather than answer "redeemed" for money never taken.
    assert_eq!(
        validation(validate_replay_amount(200, 200, "sale-1", "IDR").unwrap_err()).0,
        "amount_minor"
    );

    // Mutation pin: rendering ledger notes in a fixed currency
    // survived (only prefixes/suffixes and amount-inequality were
    // pinned). The note is the audit record, so the amount must
    // render in the card's own denomination exponent, with the USD
    // fallback for a malformed stored code.
    assert_eq!(
        issue_ledger_note(5_000, "IDR"),
        "Issued gift card with 5000"
    );
    assert_eq!(
        redeem_ledger_note(5_000, "USD", "s1"),
        "Redeemed 50.00 on sale s1"
    );
    assert_eq!(top_up_ledger_note(5_000, "KWD"), "Top-up of 5.000");
    assert_eq!(
        redeem_ledger_note(5_000, "garbage!", "s1"),
        "Redeemed 50.00 on sale s1"
    );
}

#[test]
fn money_doors_refuse_agreed_noncanonical_denomination() {
    // Twin of the issue door: it refuses (or canonicalises before
    // storing) anything that is not a canonical 3-letter code, so a
    // stored non-canonical denomination is a corrupt/synced row.
    // Agreement between card and caller must not admit it: stored
    // value would move in a denomination with no defined minor-unit
    // exponent. Every door carrying a denomination refuses, in the
    // issue door's own field/message shape.
    for garbage in ["", "ID", "garbage!", "idr", " IDR "] {
        let (field, message) =
            validation(refuse_currency_mismatch(Some(garbage), garbage).unwrap_err());
        assert_eq!(field, "currency", "{garbage:?}");
        assert!(
            message.contains("3-letter ISO-4217"),
            "{garbage:?}: {message}"
        );
        // A caller that cannot name its currency does not waive the
        // stored denomination's validity either.
        assert_eq!(
            validation(refuse_currency_mismatch(None, garbage).unwrap_err()).0,
            "currency",
            "{garbage:?}"
        );

        let stored = card("active", 5_000, garbage);
        assert_eq!(
            validation(validate_card_for_redemption(&stored, 5_000, Some(garbage)).unwrap_err()).0,
            "currency",
            "redemption {garbage:?}"
        );
        assert_eq!(
            validation(validate_card_for_redemption(&stored, 5_000, None).unwrap_err()).0,
            "currency",
            "redemption without caller currency {garbage:?}"
        );
        assert_eq!(
            validation(validate_card_for_top_up(&stored, Some(garbage)).unwrap_err()).0,
            "currency",
            "top-up {garbage:?}"
        );

        let mut row = sale();
        row.currency = garbage.into();
        assert_eq!(
            validation(validate_sale_for_redemption(&row, "s1", garbage, None).unwrap_err()).0,
            "currency",
            "sale {garbage:?}"
        );
        assert_eq!(
            validation(validate_redemption_due(5_000, &row, "s1", 0, 0, 0, 0).unwrap_err()).0,
            "currency",
            "due {garbage:?}"
        );
        assert_eq!(
            validation(validate_replay_amount(-5_000, 5_000, "s1", garbage).unwrap_err()).0,
            "currency",
            "replay {garbage:?}"
        );
    }

    // Controls: a valid agreed denomination passes every door, and
    // differing codes still refuse as a mismatch (exact comparison),
    // never silently canonicalised into agreement.
    assert!(refuse_currency_mismatch(Some("IDR"), "IDR").is_ok());
    assert!(
        validate_card_for_redemption(&card("active", 5_000, "IDR"), 5_000, Some("IDR")).is_ok()
    );
    assert!(validate_card_for_top_up(&card("active", 5_000, "IDR"), Some("IDR")).is_ok());
    assert!(validate_sale_for_redemption(&sale(), "s1", "IDR", None).is_ok());
    assert_eq!(
        refuse_currency_mismatch(Some("IDR"), "garbage!").unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("garbage!".into(), "IDR".into())
    );
    assert_eq!(
        refuse_currency_mismatch(Some("idr"), "IDR").unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "idr".into())
    );
}
