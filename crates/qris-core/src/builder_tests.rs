//! Unit tests for `builder`.
//!
//! Moved out of `builder.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `builder.rs` with:
//!   `#[cfg(test)] #[path = "builder_tests.rs"] mod tests;`

use super::*;

#[test]
fn minimal_build() {
    let p = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .build()
        .unwrap();
    assert_eq!(p.nmid(), "ID1020001234567");
    assert!(p.is_static());
    // CRC must be valid
    assert!(QrisPayload::is_valid_crc(&p.to_qris_string().unwrap()));
}

#[test]
fn dynamic_with_amount() {
    let p = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .amount("50000")
        .build()
        .unwrap();
    assert!(p.is_dynamic());
    assert_eq!(p.amount.as_deref(), Some("50000"));
}

#[test]
fn missing_nmid_error() {
    let err = QrisBuilder::new()
        .merchant_name("Test")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .build();
    assert!(matches!(err, Err(QrisError::MissingNmid)));
}

#[test]
fn with_additional_data() {
    let p = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .terminal_label("T001")
        .bill_number("INV-2024-001")
        .build()
        .unwrap();
    let ad = p.additional_data.unwrap();
    assert_eq!(ad.terminal_label.as_deref(), Some("T001"));
    assert_eq!(ad.bill_number.as_deref(), Some("INV-2024-001"));
}

#[test]
fn from_payload_round_trip() {
    let original = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Original Name")
        .merchant_city("Bandung")
        .merchant_category_code("5812")
        .build()
        .unwrap();

    let mutated = original
        .into_builder()
        .merchant_name("New Name")
        .build()
        .unwrap();

    assert_eq!(mutated.merchant_name, "New Name");
    assert_eq!(mutated.nmid(), "ID1020001234567");
}

#[test]
fn with_pan_criteria_postal() {
    let p = QrisBuilder::new()
        .nmid("ID1023000885752")
        .guid("ID.CO.BANKJATIM.WWW")
        .merchant_pan("936001140000088872")
        .criteria("UKE")
        .postal_code("61363")
        .merchant_name("082 PUSK TROWULAN")
        .merchant_city("MOJOKERTO")
        .merchant_category_code("9399")
        .amount("100000")
        .build()
        .unwrap();

    assert_eq!(p.merchant_pan(), Some("936001140000088872"));
    assert_eq!(p.criteria(), Some("UKE"));
    assert_eq!(p.postal_code.as_deref(), Some("61363"));
    assert!(p.is_dynamic());

    let raw = p.to_qris_string().unwrap();
    assert!(raw.contains("936001140000088872"));
    assert!(raw.contains("61363"));
    assert!(QrisPayload::is_valid_crc(&raw));

    let reparsed = QrisPayload::parse(&raw).unwrap();
    assert_eq!(reparsed.merchant_pan(), Some("936001140000088872"));
    assert_eq!(reparsed.criteria(), Some("UKE"));
    assert_eq!(reparsed.postal_code.as_deref(), Some("61363"));
}

#[test]
fn empty_or_malformed_required_fields_refuse_at_build() {
    // Builder output must satisfy the strict parser: empty required strings
    // and malformed MCC/currency/country used to build payloads parse
    // would now refuse (or that scanners would misread).
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    assert!(base().merchant_name("").build().is_err());
    assert!(base().merchant_city("").build().is_err());
    assert!(base().merchant_category_code("").build().is_err());
    assert!(base().merchant_category_code("581A").build().is_err());
    assert!(base().nmid("").build().is_err());
    assert!(base().currency("ABC").build().is_err());
    assert!(base().currency("").build().is_err());
    assert!(base().country_code("id").build().is_err());
    assert!(base().country_code("").build().is_err());
    assert!(base().guid("").build().is_err());
    // And the untouched base still builds and round-trips through parse.
    let raw = base().build().unwrap().to_qris_string().unwrap();
    assert!(QrisPayload::parse(&raw).is_ok());
}

#[test]
fn builder_refuses_amounts_and_fees_the_parser_would_refuse() {
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    assert!(base().amount("0").build().is_err(), "zero dynamic amount");
    assert!(base().amount("+50000").build().is_err(), "signed amount");
    assert!(base().amount(" 50000").build().is_err(), "spaced amount");
    assert!(base().amount("50000").tip_fixed("abc").build().is_err());
    assert!(base().amount("50000").tip_percent("999").build().is_err());
    assert!(base().amount("50000").tip_percent(".").build().is_err());
    // Prompted tip builds and round-trips.
    let raw = base()
        .amount("50000")
        .tip_prompted()
        .build()
        .unwrap()
        .to_qris_string()
        .unwrap();
    assert!(raw.contains("550201"));
    assert_eq!(
        QrisPayload::parse(&raw).unwrap().tip,
        Some(crate::payload::Tip::Prompted)
    );
}

#[test]
fn builder_refuses_invalid_nmid_and_overlong_merchant_identity() {
    // The builder is where a merchant's own details enter: an NMID that
    // NmidInfo::parse refuses, or a name/city past the EMVCo caps
    // (25/15 characters), must refuse here rather than emit a payload
    // payer apps truncate or misattribute. No silent truncation: the
    // name shown to the payer is merchant identity.
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    assert!(matches!(
        base().nmid("ID1020ABC123").build(),
        Err(QrisError::InvalidNmid(_))
    ));
    assert!(matches!(
        base().nmid("XX1020001234567").build(),
        Err(QrisError::InvalidNmid(_))
    ));
    assert!(matches!(
        base().nmid("ID1020\u{2019}1234567").build(),
        Err(QrisError::InvalidNmid(_))
    ));
    assert!(
        base().merchant_name("A".repeat(26)).build().is_err(),
        "26-character merchant name exceeds the 25 cap"
    );
    assert!(
        base().merchant_city("B".repeat(16)).build().is_err(),
        "16-character merchant city exceeds the 15 cap"
    );
    // Boundary values build and round-trip through strict parse; the
    // caps count characters, not bytes, so a 25-character multibyte
    // name is legitimate.
    let raw = base()
        .merchant_name("\u{2019}".repeat(25))
        .merchant_city("B".repeat(15))
        .build()
        .unwrap()
        .to_qris_string()
        .unwrap();
    let parsed = QrisPayload::parse(&raw).unwrap();
    assert_eq!(parsed.merchant_name.chars().count(), 25);
    assert_eq!(parsed.merchant_city.chars().count(), 15);
}

#[test]
fn builder_refuses_empty_optional_and_invalid_extra_accounts() {
    // Optional fields set to "" used to emit empty sub-tags, and extra
    // merchant accounts were emitted unchecked — an extra slot with a
    // bad NMID, no GUID, a duplicate/reserved tag, or a known sub-tag
    // smuggled through extra_sub_tags built a payload strict parse
    // refuses (or that settles to the wrong merchant).
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    assert!(base().merchant_pan("").build().is_err(), "empty PAN");
    assert!(base().criteria("").build().is_err(), "empty criteria");
    assert!(base().postal_code("").build().is_err(), "empty postal code");
    assert!(base().bill_number("").build().is_err(), "empty bill number");
    assert!(
        base().terminal_label("").build().is_err(),
        "empty terminal label"
    );

    let account = |tag: u8, guid: &str, nmid: &str| MerchantAccountInfo {
        tag,
        guid: guid.to_string(),
        merchant_pan: None,
        nmid: nmid.to_string(),
        criteria: None,
        extra_sub_tags: Vec::new(),
    };
    assert!(
        base()
            .extra_merchant_account(account(51, "ID.CO.QRIS.WWW", "ID1020ABC123"))
            .build()
            .is_err(),
        "extra slot with invalid NMID"
    );
    assert!(
        base()
            .extra_merchant_account(account(51, "", "ID1023269910700"))
            .build()
            .is_err(),
        "extra slot without GUID"
    );
    assert!(
        base()
            .extra_merchant_account(account(26, "ID.CO.QRIS.WWW", "ID1023269910700"))
            .build()
            .is_err(),
        "extra slot duplicating slot 0 tag 26"
    );
    assert!(
        base()
            .extra_merchant_account(account(52, "ID.CO.QRIS.WWW", "ID1023269910700"))
            .build()
            .is_err(),
        "extra slot tag outside 27-51"
    );
    assert!(
        base()
            .extra_merchant_account(account(51, "ID.CO.QRIS.WWW", "ID1023269910700"))
            .extra_merchant_account(account(51, "ID.CO.QRIS.WWW", "ID1023269910700"))
            .build()
            .is_err(),
        "two extra slots with the same tag"
    );
    let mut smuggled = account(51, "ID.CO.QRIS.WWW", "ID1023269910700");
    smuggled
        .extra_sub_tags
        .push((SUB_TAG_NMID, "ID9999007654321".to_string()));
    assert!(
        base().extra_merchant_account(smuggled).build().is_err(),
        "known sub-tag smuggled through extra_sub_tags"
    );

    // A legitimate extra slot builds and round-trips through strict
    // parse, amount in the documented "50000.00" wire form included.
    let raw = base()
        .amount("50000.00")
        .extra_merchant_account(account(51, "ID.CO.QRIS.WWW", "ID1023269910700"))
        .build()
        .unwrap()
        .to_qris_string()
        .unwrap();
    let parsed = QrisPayload::parse(&raw).unwrap();
    assert_eq!(parsed.merchant_accounts.len(), 2);
    assert_eq!(parsed.merchant_accounts[1].nmid, "ID1023269910700");
    assert_eq!(parsed.amount.as_deref(), Some("50000.00"));
}

#[test]
fn whitespace_only_merchant_identity_refuses_at_build() {
    // A name/city of spaces is non-empty on the wire but identifies no
    // merchant to the payer — same refusal as empty, at build time.
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    assert!(
        base().merchant_name("   ").build().is_err(),
        "spaces-only name"
    );
    assert!(
        base().merchant_city("\t ").build().is_err(),
        "whitespace-only city"
    );
    // Surrounding spaces around real text stay legitimate.
    assert!(base().merchant_name(" Test ").build().is_ok());
}

#[test]
fn overlong_postal_code_refuses_at_build() {
    // EMVCo caps Postal Code (tag 61) at 10 characters; an 11-character
    // value built a payload strict readers refuse or truncate.
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    assert!(
        base().postal_code("12345678901").build().is_err(),
        "11-char postal code"
    );
    assert!(
        base().postal_code("1234567890").build().is_ok(),
        "10-char boundary"
    );
}

#[test]
fn every_setter_round_trips_through_parse() {
    let payload = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Warung Test")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .criteria("UKE")
        .amount("50000")
        .tip_fixed("1000")
        .country_code("ID")
        .currency("360")
        .postal_code("10110")
        .bill_number("BILL-1")
        .mobile_number("0812000000")
        .store_label("STORE-1")
        .loyalty_number("LOY-1")
        .reference_label("REF-1")
        .customer_label("CUST-1")
        .terminal_label("TERM-1")
        .purpose("Lunch")
        .build()
        .unwrap();
    let parsed = crate::QrisPayload::parse(&payload.to_qris_string().unwrap()).unwrap();
    assert_eq!(parsed.amount.as_deref(), Some("50000"));
    assert_eq!(parsed.postal_code.as_deref(), Some("10110"));
    assert_eq!(parsed.merchant_accounts[0].criteria.as_deref(), Some("UKE"));
    let ad = parsed.additional_data.unwrap();
    assert_eq!(ad.bill_number.as_deref(), Some("BILL-1"));
    assert_eq!(ad.mobile_number.as_deref(), Some("0812000000"));
    assert_eq!(ad.store_label.as_deref(), Some("STORE-1"));
    assert_eq!(ad.loyalty_number.as_deref(), Some("LOY-1"));
    assert_eq!(ad.reference_label.as_deref(), Some("REF-1"));
    assert_eq!(ad.customer_label.as_deref(), Some("CUST-1"));
    assert_eq!(ad.terminal_label.as_deref(), Some("TERM-1"));
    assert_eq!(ad.purpose.as_deref(), Some("Lunch"));
}

#[test]
fn clear_amount_and_clear_tip_return_to_static() {
    let payload = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .amount("50000")
        .tip_percent("2.5")
        .clear_tip()
        .tip_prompted()
        .clear_amount()
        .build()
        .unwrap();
    assert!(payload.is_static());
    assert!(payload.amount.is_none());
    assert!(payload.tip.is_none());
}

#[test]
fn builder_refuses_oversize_amount_and_over_hundred_percent_fee() {
    // An all-digit amount past u64 is wire-shaped but unrepresentable:
    // build must refuse it, not emit a payload whose amount no reader
    // can parse back to the same rupiah value. A percentage fee is
    // capped at exactly 100; the boundary builds and round-trips.
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    assert!(matches!(
        base().amount("18446744073709551616").build(),
        Err(QrisError::InvalidAmount(_))
    ));
    assert!(matches!(
        base().amount("50000").tip_percent("100.01").build(),
        Err(QrisError::InvalidAmount(_))
    ));
    let raw = base()
        .amount("50000")
        .tip_percent("100.00")
        .build()
        .unwrap()
        .to_qris_string()
        .unwrap();
    assert_eq!(
        QrisPayload::parse(&raw).unwrap().tip,
        Some(crate::payload::Tip::Percentage {
            percent: "100.00".to_string()
        })
    );
}

#[test]
fn builder_refuses_empty_pan_or_criteria_in_extra_account() {
    // The empty-optional refusal applies to extra merchant slots too:
    // an empty PAN/criteria sub-tag in slot 27-51 is indistinguishable
    // from absent for a reader, so it refuses at build naming the slot.
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    let account = |merchant_pan: Option<&str>, criteria: Option<&str>| MerchantAccountInfo {
        tag: 51,
        guid: "ID.CO.QRIS.WWW".to_string(),
        merchant_pan: merchant_pan.map(str::to_string),
        nmid: "ID1023269910700".to_string(),
        criteria: criteria.map(str::to_string),
        extra_sub_tags: Vec::new(),
    };
    assert!(matches!(
        base()
            .extra_merchant_account(account(Some(""), None))
            .build(),
        Err(QrisError::InvalidTagValue { tag: 51, .. })
    ));
    assert!(matches!(
        base()
            .extra_merchant_account(account(None, Some("")))
            .build(),
        Err(QrisError::InvalidTagValue { tag: 51, .. })
    ));
    // The same slot with both fields populated builds.
    assert!(
        base()
            .extra_merchant_account(account(Some("936001140000088872"), Some("UKE")))
            .build()
            .is_ok()
    );
}

#[test]
fn from_payload_without_merchant_account_needs_an_nmid() {
    // A payload constructed in code can carry no merchant slot at all
    // (parse never produces one). Rebuilding it must refuse for the
    // missing NMID rather than panic or invent a slot, and supplying
    // an NMID recovers a payload that round-trips through parse.
    let orphan = QrisPayload {
        initiation: InitiationMethod::Static,
        merchant_accounts: Vec::new(),
        merchant_category_code: "5812".to_string(),
        currency: "360".to_string(),
        amount: None,
        tip: None,
        country_code: "ID".to_string(),
        merchant_name: "Test".to_string(),
        merchant_city: "Jakarta".to_string(),
        postal_code: None,
        additional_data: None,
        extra: Vec::new(),
    };
    assert!(matches!(
        QrisBuilder::from_payload(orphan.clone()).build(),
        Err(QrisError::MissingNmid)
    ));
    let raw = QrisBuilder::from_payload(orphan)
        .nmid("ID1020001234567")
        .build()
        .unwrap()
        .to_qris_string()
        .unwrap();
    let parsed = QrisPayload::parse(&raw).unwrap();
    assert_eq!(parsed.nmid(), "ID1020001234567");
    assert_eq!(parsed.merchant_name, "Test");
}

#[test]
fn builder_refuses_known_duplicate_or_unemittable_extra_tags() {
    // validate() refuses known/duplicate tags in `extra`, but build()
    // carried `extra` from from_payload unchecked: a smuggled tag 54
    // built fine and serialised as a SECOND amount after the typed
    // 50000 -- first-vs-last ambiguous for the payer app (pay 1 or
    // 50000) and refused by our own strict parser. Same for a smuggled
    // merchant slot, a repeated unknown tag, a tag past the two-digit
    // wire format, and known/unemittable nested extra sub-tags.
    let dynamic = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
            .amount("50000")
            .reference_label("INV-1")
            .build()
            .unwrap()
    };
    for (tag, value) in [(TAG_AMOUNT, "1"), (26, "x"), (TAG_CRC, "ABCD"), (100, "x")] {
        let mut p = dynamic();
        p.extra.push((tag, value.to_string()));
        assert!(
            QrisBuilder::from_payload(p).build().is_err(),
            "extra tag {tag} must refuse at build"
        );
    }
    let mut p = dynamic();
    p.extra.push((64, "a".to_string()));
    p.extra.push((64, "b".to_string()));
    assert!(
        QrisBuilder::from_payload(p).build().is_err(),
        "duplicate unknown extra tag must refuse at build"
    );
    let mut p = dynamic();
    p.additional_data
        .as_mut()
        .unwrap()
        .extra
        .push((SUB_TAG_REFERENCE_LABEL, "INV-2".to_string()));
    assert!(
        QrisBuilder::from_payload(p).build().is_err(),
        "known additional-data sub-tag in extra must refuse at build"
    );
    let mut p = dynamic();
    p.additional_data
        .as_mut()
        .unwrap()
        .extra
        .push((100, "x".to_string()));
    assert!(
        QrisBuilder::from_payload(p).build().is_err(),
        "unemittable additional-data sub-tag must refuse at build"
    );
    // Legitimate unknown extra tags build and round-trip verbatim.
    let mut p = dynamic();
    p.extra.push((64, "top-ext".to_string()));
    p.extra.push((99, "edge".to_string()));
    let built = QrisBuilder::from_payload(p).build().unwrap();
    let reparsed = QrisPayload::parse(&built.to_qris_string().unwrap()).unwrap();
    assert_eq!(reparsed.extra, built.extra);
    assert_eq!(reparsed.amount.as_deref(), Some("50000"));
}

#[test]
fn from_payload_preserves_primary_slot_extra_sub_tags() {
    // from_payload decomposed slot 0 into typed fields and silently
    // dropped its unknown sub-tags, while extra slots, additional
    // data, and top-level extra all round-tripped. A mutation through
    // the builder must not lose acquirer sub-tags -- and a known
    // sub-tag smuggled there (a second NMID) must refuse, not drop
    // or emit.
    let mut p = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .build()
        .unwrap();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((4, "acq-ext".to_string()));
    let built = QrisBuilder::from_payload(p).build().unwrap();
    assert_eq!(
        built.merchant_accounts[0].extra_sub_tags,
        vec![(4, "acq-ext".to_string())]
    );
    let reparsed = QrisPayload::parse(&built.to_qris_string().unwrap()).unwrap();
    assert_eq!(
        reparsed.merchant_accounts[0].extra_sub_tags,
        built.merchant_accounts[0].extra_sub_tags
    );

    let mut p = built;
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((SUB_TAG_NMID, "ID9999007654321".to_string()));
    assert!(
        QrisBuilder::from_payload(p).build().is_err(),
        "second NMID in slot 0 extra_sub_tags must refuse at build"
    );
}

#[test]
fn builder_refuses_overlong_extra_values_and_nested_overflow() {
    // build() refused known/duplicate/unemittable extra TAGS, but an
    // extra VALUE past 99 bytes (two-digit length field) still built
    // a payload the serializer then refused -- and nested extras
    // could overflow the outer tag 62 / merchant slot aggregate
    // while each sub-tag fit alone.
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
            .reference_label("INV-1")
            .build()
            .unwrap()
    };

    let mut p = base();
    p.extra.push((64, "A".repeat(100)));
    assert!(
        matches!(
            QrisBuilder::from_payload(p).build(),
            Err(QrisError::FieldTooLong { tag: 64, len: 100 })
        ),
        "overlong top-level extra value must refuse at build"
    );

    let mut p = base();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((4, "A".repeat(100)));
    assert!(
        matches!(
            QrisBuilder::from_payload(p).build(),
            Err(QrisError::FieldTooLong { tag: 4, len: 100 })
        ),
        "overlong slot-0 extra sub-tag value must refuse at build"
    );

    let mut p = base();
    p.additional_data
        .as_mut()
        .unwrap()
        .extra
        .push((9, "A".repeat(100)));
    assert!(
        matches!(
            QrisBuilder::from_payload(p).build(),
            Err(QrisError::FieldTooLong { tag: 9, len: 100 })
        ),
        "overlong additional-data extra value must refuse at build"
    );

    // Aggregate: reference label INV-1 (5+4) plus a 60-byte extra
    // plus another 60-byte extra overflows tag 62.
    let mut p = base();
    let ad = p.additional_data.as_mut().unwrap();
    ad.extra.push((9, "A".repeat(60)));
    ad.extra.push((10, "B".repeat(60)));
    assert!(
        matches!(
            QrisBuilder::from_payload(p).build(),
            Err(QrisError::FieldTooLong {
                tag: TAG_ADDITIONAL_DATA,
                ..
            })
        ),
        "additional-data aggregate past 99 bytes must refuse at build"
    );

    // Aggregate in slot 0: GUID+NMID use 37 bytes, a 60-byte extra
    // sub-tag overflows the slot even though it fits alone.
    let mut p = base();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((4, "A".repeat(60)));
    assert!(
        matches!(
            QrisBuilder::from_payload(p).build(),
            Err(QrisError::FieldTooLong { tag: 26, len: 101 })
        ),
        "merchant slot aggregate past 99 bytes must refuse at build"
    );

    // Boundary: exactly 99 bytes top-level builds and round-trips.
    let mut p = base();
    p.extra.push((64, "A".repeat(99)));
    let built = QrisBuilder::from_payload(p).build().unwrap();
    let reparsed = QrisPayload::parse(&built.to_qris_string().unwrap()).unwrap();
    assert_eq!(reparsed.extra, built.extra);
}

#[test]
fn builder_refuses_typed_fields_past_99_bytes() {
    // Typed fields were checked for shape/character caps but not the
    // serializer's 99-BYTE ceiling: a 25-char merchant name of
    // four-byte chars is 100 bytes, and GUID/PAN/criteria/labels,
    // a long NMID, and leading-zero amount/tip strings have no byte
    // cap at all. build() blessed payloads to_qris_string() refuses.
    // (nested_overflow_error suppresses itself when a sub-tag is
    // itself unemittable, so it never covered the typed sub-tags.)
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    let long = "A".repeat(100);
    let cases: Vec<(Result<QrisPayload, QrisError>, u8)> = vec![
        // 25 chars (at the EMVCo cap) but 100 bytes.
        (base().merchant_name("\u{1f600}".repeat(25)).build(), 59),
        (base().guid(long.clone()).build(), 0),
        (base().merchant_pan(long.clone()).build(), 1),
        (base().nmid(format!("ID1020{}", "1".repeat(94))).build(), 2),
        (base().criteria(long.clone()).build(), 3),
        (base().bill_number(long.clone()).build(), 1),
        (base().reference_label(long.clone()).build(), 5),
        (base().purpose(long.clone()).build(), 8),
        // Leading zeros keep the value in range at any length.
        (base().amount(format!("{}1", "0".repeat(99))).build(), 54),
        (base().tip_fixed(format!("{}1", "0".repeat(99))).build(), 56),
        (
            base().tip_percent(format!("{}5", "0".repeat(99))).build(),
            57,
        ),
    ];
    for (result, tag) in cases {
        assert!(
            matches!(result, Err(QrisError::FieldTooLong { tag: t, len: 100 }) if t == tag),
            "typed field for tag {tag} past 99 bytes must refuse at build, got {result:?}"
        );
    }

    // Extra merchant slots carry the same typed sub-tags.
    let mut account = MerchantAccountInfo {
        tag: 51,
        guid: long.clone(),
        merchant_pan: None,
        nmid: "ID1023269910700".to_string(),
        criteria: None,
        extra_sub_tags: Vec::new(),
    };
    assert!(matches!(
        base().extra_merchant_account(account.clone()).build(),
        Err(QrisError::FieldTooLong { tag: 0, len: 100 })
    ));
    account.guid = "ID.CO.QRIS.WWW".to_string();
    account.merchant_pan = Some(long);
    assert!(matches!(
        base().extra_merchant_account(account).build(),
        Err(QrisError::FieldTooLong { tag: 1, len: 100 })
    ));

    // Boundary: multibyte name/city/postal within both caps build
    // and round-trip (24 four-byte chars = 96 bytes; city cap
    // 15 chars = at most 60 bytes; postal cap 10 = at most 40).
    let built = base()
        .merchant_name("\u{1f600}".repeat(24))
        .merchant_city("\u{1f600}".repeat(15))
        .postal_code("\u{1f600}".repeat(10))
        .build()
        .unwrap();
    let reparsed = QrisPayload::parse(&built.to_qris_string().unwrap()).unwrap();
    assert_eq!(reparsed.merchant_name, built.merchant_name);
    assert_eq!(reparsed.merchant_city, built.merchant_city);
    assert_eq!(reparsed.postal_code, built.postal_code);
}

#[test]
fn builder_refuses_display_control_characters_in_free_text_fields() {
    // Merchant name/city are what the payer confirms before paying: a
    // bidi override (U+202E) reorders the displayed name, a newline
    // forges a second display line, ESC/C1 controls are terminal
    // injection when the payload is logged, and a name of only
    // zero-width/bidi marks is invisible identity that trim() does
    // not catch. The same characters in GUID/PAN/criteria, postal
    // code and additional-data labels make scanners, payer apps and
    // reconciliation disagree on the text. Refuse at build, mirroring
    // parse and validate.
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    let cases: Vec<(Result<QrisPayload, QrisError>, u8)> = vec![
        (base().merchant_name("Test\u{202e}EVIL").build(), 59),
        (base().merchant_name("\u{200b}\u{202e}").build(), 59),
        (base().merchant_city("Jakarta\nVerified").build(), 60),
        (base().postal_code("10110\u{1b}[2J").build(), 61),
        (base().guid("ID.CO.QRIS.WWW\u{200b}").build(), 0),
        (base().merchant_pan("9360\u{2066}1234").build(), 1),
        (base().criteria("UKE\u{85}").build(), 3),
        (base().reference_label("INV-1\rINV-2").build(), 5),
        (base().purpose("pay\u{feff}ment").build(), 8),
    ];
    for (result, tag) in cases {
        assert!(
            matches!(result, Err(QrisError::InvalidTagValue { tag: t, .. }) if t == tag),
            "display-control value for tag {tag} must refuse at build, got {result:?}"
        );
    }

    // Extra values carried through from_payload get the same refusal:
    // an unknown tag is still text a reader may display or log.
    let mut p = base().build().unwrap();
    p.extra.push((64, "A\u{202e}B".to_string()));
    assert!(matches!(
        QrisBuilder::from_payload(p).build(),
        Err(QrisError::InvalidTagValue { tag: 64, .. })
    ));
    let mut p = base().build().unwrap();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((9, "A\u{200b}B".to_string()));
    assert!(matches!(
        QrisBuilder::from_payload(p).build(),
        Err(QrisError::InvalidTagValue { tag: 9, .. })
    ));
    let mut p = base().build().unwrap();
    p.additional_data = Some(AdditionalData {
        extra: vec![(9, "A\nB".to_string())],
        ..AdditionalData::default()
    });
    assert!(matches!(
        QrisBuilder::from_payload(p).build(),
        Err(QrisError::InvalidTagValue { tag: 9, .. })
    ));

    // Legitimate text stays legitimate: accents, apostrophes and a
    // ZWJ emoji sequence (U+200D shapes the glyph, it does not hide
    // or reorder text) build and round-trip.
    let built = base()
        .merchant_name("Warung Caf\u{e9} \u{1f468}\u{200d}\u{1f469}")
        .build()
        .unwrap();
    let reparsed = QrisPayload::parse(&built.to_qris_string().unwrap()).unwrap();
    assert_eq!(reparsed.merchant_name, built.merchant_name);
}

#[test]
fn from_payload_preserves_every_merchant_slot_tag() {
    // Invariant: a builder round-trip must not re-home a merchant
    // slot. Slot 51 is the QRIS aggregator template and 26-45 are
    // dedicated acquirers, so rewriting the primary slot to tag 26
    // changes which template a payer app routes the payment through
    // -- and it masked a duplicated primary tag (51 + 51 built as
    // 26 + 51). Every primary tag in 26..=51 must survive verbatim,
    // in order, through build, serialisation and strict re-parse.
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
            .amount("50000")
            .build()
            .unwrap()
    };
    let slot = |tag: u8, nmid: &str| MerchantAccountInfo {
        tag,
        guid: "ID.CO.QRIS.WWW".to_string(),
        merchant_pan: None,
        nmid: nmid.to_string(),
        criteria: None,
        extra_sub_tags: Vec::new(),
    };
    for primary in 26..=51u8 {
        let mut p = base();
        p.merchant_accounts[0].tag = primary;
        let built = QrisBuilder::from_payload(p).build().unwrap();
        assert_eq!(built.merchant_accounts[0].tag, primary, "primary {primary}");
        let reparsed = QrisPayload::parse(&built.to_qris_string().unwrap()).unwrap();
        assert_eq!(reparsed.merchant_accounts[0].tag, primary);
        assert_eq!(reparsed.amount.as_deref(), Some("50000"));
    }
    // Order is identity too: aggregator first, dedicated slot second
    // is a payload strict parse accepts, so the builder must rebuild
    // it instead of refusing the tag-26 extra slot.
    let mut p = base();
    p.merchant_accounts[0].tag = 51;
    p.merchant_accounts.push(slot(26, "ID1023269910700"));
    let built = QrisBuilder::from_payload(p).build().unwrap();
    let tags: Vec<u8> = built.merchant_accounts.iter().map(|a| a.tag).collect();
    assert_eq!(tags, vec![51, 26]);
    let reparsed = QrisPayload::parse(&built.to_qris_string().unwrap()).unwrap();
    let tags: Vec<u8> = reparsed.merchant_accounts.iter().map(|a| a.tag).collect();
    assert_eq!(tags, vec![51, 26]);
    // A duplicated primary tag must refuse, not be masked by
    // renumbering the first copy; an out-of-range primary tag must
    // refuse rather than silently becoming slot 26.
    let mut p = base();
    p.merchant_accounts[0].tag = 51;
    p.merchant_accounts.push(slot(51, "ID1023269910700"));
    assert!(
        QrisBuilder::from_payload(p).build().is_err(),
        "duplicate primary slot tag 51"
    );
    for primary in [25u8, 52] {
        let mut p = base();
        p.merchant_accounts[0].tag = primary;
        assert!(
            QrisBuilder::from_payload(p).build().is_err(),
            "primary slot tag {primary} outside 26-51"
        );
    }
}

#[test]
fn builder_refuses_whitespace_only_known_fields_like_empty_ones() {
    // Builder twin of the parser/validate rule: a whitespace-only
    // known field is a missing value, refused where the caller can
    // fix the input instead of emitting a blank identity/label.
    let base = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
    };
    assert!(base().guid(" ").build().is_err(), "whitespace-only GUID");
    assert!(
        base().merchant_pan("   ").build().is_err(),
        "whitespace-only PAN"
    );
    assert!(
        base().criteria(" ").build().is_err(),
        "whitespace-only criteria"
    );
    assert!(
        base().postal_code("   ").build().is_err(),
        "whitespace-only postal code"
    );
    assert!(
        base().bill_number("   ").build().is_err(),
        "whitespace-only bill number"
    );
    assert!(
        base().terminal_label(" ").build().is_err(),
        "whitespace-only terminal label"
    );
    let account = MerchantAccountInfo {
        tag: 51,
        guid: " ".to_string(),
        merchant_pan: None,
        nmid: "ID1020001234567".to_string(),
        criteria: None,
        extra_sub_tags: Vec::new(),
    };
    assert!(
        base().extra_merchant_account(account).build().is_err(),
        "whitespace-only extra-slot GUID"
    );
}

#[test]
fn builder_refuses_payload_over_total_size_cap_like_the_parser() {
    // A payload carried through from_payload with many distinct
    // unknown extras serialises past the 4096-byte cap the parser
    // refuses; build() must refuse it where the caller can fix the
    // input instead of returning a payload that cannot re-parse.
    let build_minimal = || {
        QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name("Test")
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
            .build()
            .unwrap()
    };
    let mut p = build_minimal();
    for tag in (2..=25u8).chain(64..=99) {
        p.extra.push((tag, "A".repeat(99)));
    }
    let expected = build_minimal().to_qris_string().unwrap().len() + 60 * 103;
    assert!(expected > 4096);
    assert!(
        matches!(
            p.into_builder().build(),
            Err(QrisError::TooLong { max: 4096, got }) if got == expected
        ),
        "builder oversize extras must refuse with TooLong"
    );
}
