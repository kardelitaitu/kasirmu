//! Unit tests for `validate`.
//!
//! Moved out of `validate.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `validate.rs` with:
//!   `#[cfg(test)] #[path = "validate_tests.rs"] mod tests;`

use super::*;

use crate::QrisBuilder;

fn valid() -> QrisPayload {
    QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .build()
        .unwrap()
}

#[test]
fn valid_payload_passes() {
    assert!(validate(&valid()).is_ok());
    assert!(validate_all(&valid()).is_empty());
}

#[test]
fn empty_merchant_name_fails() {
    let mut p = valid();
    p.merchant_name.clear();
    assert!(validate(&p).is_err());
}

#[test]
fn percentage_tip_scientific_notation_or_nan_fails_validation() {
    let mut p = valid();
    p.tip = Some(crate::payload::Tip::Percentage {
        percent: "1e3".to_string(),
    });
    assert!(validate(&p).is_err());

    p.tip = Some(crate::payload::Tip::Percentage {
        percent: "NaN".to_string(),
    });
    assert!(validate(&p).is_err());

    p.tip = Some(crate::payload::Tip::Percentage {
        percent: "inf".to_string(),
    });
    assert!(validate(&p).is_err());

    p.tip = Some(crate::payload::Tip::Percentage {
        percent: "5.5".to_string(),
    });
    assert!(validate(&p).is_ok());
}

#[test]
fn malformed_mandatory_formats_fail_validation() {
    let mut p = valid();
    p.currency = "ABC".to_string();
    assert!(validate(&p).is_err(), "non-numeric currency");
    p = valid();
    p.country_code = "id".to_string();
    assert!(validate(&p).is_err(), "lowercase country");
    p = valid();
    p.merchant_category_code = "581A".to_string();
    assert!(validate(&p).is_err(), "non-numeric MCC");
}

#[test]
fn static_with_amount_and_zero_dynamic_amount_fail_validation() {
    let mut p = valid();
    p.amount = Some("50000".to_string());
    assert!(validate(&p).is_err(), "static payload carrying an amount");

    let mut p = valid();
    p.initiation = crate::InitiationMethod::Dynamic;
    p.amount = Some("0".to_string());
    assert!(validate(&p).is_err(), "dynamic payload with zero amount");

    let mut p = valid();
    p.initiation = crate::InitiationMethod::Dynamic;
    p.amount = Some("+50000".to_string());
    assert!(validate(&p).is_err(), "signed amount is not wire format");
}

#[test]
fn invalid_nmid_and_overlong_identity_fail_validation() {
    let mut p = valid();
    p.merchant_accounts[0].nmid = "ID1020ABC123".to_string();
    assert!(validate(&p).is_err(), "non-digit merchant number in NMID");

    let mut p = valid();
    p.merchant_name = "A".repeat(26);
    assert!(validate(&p).is_err(), "name past the 25-character cap");

    let mut p = valid();
    p.merchant_city = "B".repeat(16);
    assert!(validate(&p).is_err(), "city past the 15-character cap");

    let mut p = valid();
    p.merchant_name = "A".repeat(25);
    p.merchant_city = "B".repeat(15);
    assert!(validate(&p).is_ok(), "boundary lengths are legitimate");
}

#[test]
fn duplicate_or_out_of_range_merchant_slots_fail_validation() {
    let mut p = valid();
    let mut dup = p.merchant_accounts[0].clone();
    dup.nmid = "ID1023269910700".to_string();
    p.merchant_accounts.push(dup);
    assert!(
        validate(&p).is_err(),
        "two slots with tag 26 emit a duplicate top-level tag"
    );

    let mut p = valid();
    p.merchant_accounts[0].tag = 52;
    assert!(validate(&p).is_err(), "slot tag outside 26-51");

    let mut p = valid();
    p.postal_code = Some(String::default());
    assert!(validate(&p).is_err(), "empty optional postal code");
}

#[test]
fn whitespace_only_merchant_identity_fails_validation() {
    let mut p = valid();
    p.merchant_name = "   ".to_string();
    assert!(validate(&p).is_err(), "spaces-only merchant name");

    let mut p = valid();
    p.merchant_city = "\t".to_string();
    assert!(validate(&p).is_err(), "whitespace-only merchant city");
}

#[test]
fn overlong_postal_code_fails_validation() {
    let mut p = valid();
    p.postal_code = Some("12345678901".to_string());
    assert!(
        validate(&p).is_err(),
        "11-char postal code past the tag-61 cap"
    );

    let mut p = valid();
    p.postal_code = Some("1234567890".to_string());
    assert!(validate(&p).is_ok(), "10-char boundary is legitimate");
}

#[test]
fn validate_all_collects_every_missing_and_empty_field() {
    let mut p = valid();
    p.merchant_accounts.clear();
    p.merchant_name.clear();
    p.merchant_city.clear();
    p.merchant_category_code.clear();
    p.currency.clear();
    p.country_code.clear();
    p.initiation = crate::InitiationMethod::Dynamic;
    p.amount = None;
    let errors = validate_all(&p);
    // NoMerchantAccount + 5 missing mandatory + missing dynamic amount.
    assert_eq!(errors.len(), 7, "{errors:?}");
    assert!(matches!(errors[0], QrisError::NoMerchantAccount));
}

#[test]
fn empty_optional_fields_fail_validation() {
    let mut p = valid();
    p.merchant_accounts[0].nmid.clear();
    assert!(matches!(validate(&p), Err(QrisError::MissingNmid)));

    let mut p = valid();
    p.merchant_accounts[0].guid.clear();
    p.merchant_accounts[0].merchant_pan = Some(String::default());
    p.merchant_accounts[0].criteria = Some(String::default());
    assert_eq!(validate_all(&p).len(), 3);

    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        bill_number: Some(String::default()),
        terminal_label: Some(String::default()),
        ..crate::AdditionalData::default()
    });
    assert_eq!(validate_all(&p).len(), 2);
}

#[test]
fn tip_variants_validate_wire_format() {
    let mut p = valid();
    p.tip = Some(crate::payload::Tip::Prompted);
    assert!(validate(&p).is_ok());
    p.tip = Some(crate::payload::Tip::Fixed {
        amount: "1000".into(),
    });
    assert!(validate(&p).is_ok());
    p.tip = Some(crate::payload::Tip::Fixed {
        amount: "-5".into(),
    });
    assert!(matches!(validate(&p), Err(QrisError::InvalidAmount(_))));
}

#[test]
fn amount_beyond_u64_fails_validation_like_the_parser() {
    // validate() is documented as applying the parser's consistency rules
    // to payloads constructed in code. An amount past u64::MAX is wire
    // digits, so a shape-only check passes it, but parse_amount (and
    // therefore QrisPayload::parse / amount_rupiah) refuses it: a caller
    // trusting validate() would emit a dynamic QR its own parser rejects
    // and a payer app may read as a different, truncated amount.
    for amount in [
        "18446744073709551616".to_string(), // u64::MAX + 1
        "18446744073709551616.00".to_string(),
        "9".repeat(99),
    ] {
        let mut p = valid();
        p.initiation = crate::InitiationMethod::Dynamic;
        p.amount = Some(amount.clone());
        assert!(
            matches!(validate(&p), Err(QrisError::InvalidAmount(_))),
            "amount {amount} past u64::MAX must fail validation"
        );
        // The serializer now refuses this amount too, so forge the
        // wire form by hand (swap the amount segment, re-CRC) to
        // keep proving parser parity for a forged payload.
        assert!(
            matches!(p.to_qris_string(), Err(QrisError::InvalidAmount(_))),
            "serializer parity for amount {amount}"
        );
        let mut forged_base = valid();
        forged_base.initiation = crate::InitiationMethod::Dynamic;
        forged_base.amount = Some("50000".to_string());
        let base_wire = forged_base.to_qris_string().unwrap();
        let without_crc = &base_wire[..base_wire.len() - 8];
        let forged = crate::crc::append_crc(without_crc.replacen(
            "540550000",
            &format!("54{:02}{amount}", amount.len()),
            1,
        ));
        assert!(
            matches!(
                QrisPayload::parse(&forged),
                Err(QrisError::InvalidAmount(_))
            ),
            "parser parity for amount {amount}"
        );
    }

    // The boundary itself is legitimate and round-trips exactly.
    let mut p = valid();
    p.initiation = crate::InitiationMethod::Dynamic;
    p.amount = Some(u64::MAX.to_string());
    assert!(validate(&p).is_ok(), "u64::MAX amount is legitimate");
    let reparsed = QrisPayload::parse(&p.to_qris_string().unwrap()).unwrap();
    assert_eq!(reparsed.amount_rupiah().unwrap(), Some(u64::MAX));
}

#[test]
fn extra_tags_colliding_with_known_tags_fail_validation_like_the_parser() {
    // `extra` is documented as unrecognised tags preserved for round-trip
    // fidelity. A known tag smuggled through it either duplicates the
    // typed field the serialiser emits (a second amount tag 54: this
    // parser refuses duplicates, a payer app may honour the first or
    // the last copy, so the charged amount is ambiguous) or, when the
    // typed field is absent, smuggles that field past validate()'s
    // typed checks entirely (extra 54 on a static payload, extra 61
    // past the postal cap, extra 26-51 re-parsed as a merchant slot).
    // validate() must refuse every known tag in `extra`, mirroring the
    // parser, which never puts a known tag there.
    let mut p = valid();
    p.initiation = crate::InitiationMethod::Dynamic;
    p.amount = Some("50000".to_string());
    p.extra.push((TAG_AMOUNT, "1".to_string()));
    assert!(
        matches!(validate(&p), Err(QrisError::DuplicateTag(TAG_AMOUNT))),
        "extra amount tag on a dynamic payload must fail validation"
    );
    // The serializer refuses to mint the duplicate wire at all
    // (parser parity for a forged duplicate amount tag is pinned
    // in payload_tests).
    assert!(
        matches!(p.to_qris_string(), Err(QrisError::DuplicateTag(TAG_AMOUNT))),
        "serializer must refuse the extra amount tag"
    );

    // Every known top-level tag, not just 54: 00/01 head, 26-51 merchant
    // slots, 52-62 typed fields, 63 CRC.
    for tag in [0u8, 1].into_iter().chain(26..=63) {
        let mut p = valid();
        p.extra.push((tag, "x".to_string()));
        assert!(
            matches!(validate(&p), Err(QrisError::DuplicateTag(t)) if t == tag),
            "extra known tag {tag:02} must fail validation"
        );
    }

    // The parser refuses a repeated unknown tag too (its duplicate check
    // runs before the known/unknown split), so validate() mirrors that:
    // two copies of an unknown tag are first-vs-last ambiguous and the
    // serialised payload would not re-parse.
    let mut p = valid();
    p.extra.push((64, "a".to_string()));
    p.extra.push((64, "b".to_string()));
    assert!(
        matches!(validate(&p), Err(QrisError::DuplicateTag(64))),
        "duplicate unknown extra tag must fail validation"
    );
    assert!(
        matches!(p.to_qris_string(), Err(QrisError::DuplicateTag(64))),
        "serializer must refuse the duplicate unknown tag"
    );

    // Legitimate unknown extra tags stay legitimate and round-trip.
    let mut p = valid();
    p.extra.push((64, "top-ext".to_string()));
    p.extra.push((65, "other".to_string()));
    assert!(validate(&p).is_ok(), "distinct unknown extra tags are fine");
    let reparsed = QrisPayload::parse(&p.to_qris_string().unwrap()).unwrap();
    assert_eq!(reparsed.extra, p.extra);
}

#[test]
fn known_nested_sub_tags_smuggled_through_extra_fail_validation_like_the_parser() {
    // Nested twin of the top-level `extra` rule: `extra_sub_tags` and
    // additional-data `extra` hold unrecognised sub-tags only. A known
    // sub-tag there duplicates the typed field the serialiser emits
    // first (a second NMID sub-tag 02 in a merchant slot: this parser
    // refuses duplicates, a payer app may honour the first or the last
    // copy, so the payment can settle to a different merchant), or
    // smuggles the field past the typed checks when it is absent
    // (extra PAN/criteria, extra bill/reference label past the
    // empty-optional check). validate() must refuse every known nested
    // sub-tag in an `extra` vec, mirroring the parser, which never
    // puts a known sub-tag there.
    let mut p = valid();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((SUB_TAG_NMID, "ID1023269910700".to_string()));
    assert!(
        matches!(validate(&p), Err(QrisError::DuplicateTag(SUB_TAG_NMID))),
        "extra NMID sub-tag must fail validation"
    );
    assert!(
        matches!(
            p.to_qris_string(),
            Err(QrisError::DuplicateTag(SUB_TAG_NMID))
        ),
        "serializer must refuse the extra NMID sub-tag"
    );

    // Every known merchant-slot sub-tag (00 GUID, 01 PAN, 02 NMID,
    // 03 criteria), in any slot, not just the primary.
    for sub in 0u8..=3 {
        let mut p = valid();
        p.merchant_accounts[0]
            .extra_sub_tags
            .push((sub, "x".to_string()));
        assert!(
            matches!(validate(&p), Err(QrisError::DuplicateTag(t)) if t == sub),
            "extra known merchant sub-tag {sub:02} must fail validation"
        );
    }
    let mut p = valid();
    let mut second = p.merchant_accounts[0].clone();
    second.tag = 51;
    second
        .extra_sub_tags
        .push((SUB_TAG_NMID, "ID1023269910700".to_string()));
    p.merchant_accounts.push(second);
    assert!(
        matches!(validate(&p), Err(QrisError::DuplicateTag(SUB_TAG_NMID))),
        "extra NMID sub-tag in a secondary slot must fail validation"
    );

    // Every known additional-data sub-tag (01 bill .. 08 purpose): a
    // duplicated reference label is first-vs-last ambiguous for
    // reconciliation, and a lone smuggled one bypasses the typed
    // empty-optional check above.
    for sub in SUB_TAG_BILL_NUMBER..=SUB_TAG_PURPOSE {
        let mut p = valid();
        p.additional_data = Some(crate::AdditionalData {
            extra: vec![(sub, String::default())],
            ..crate::AdditionalData::default()
        });
        assert!(
            matches!(validate(&p), Err(QrisError::DuplicateTag(t)) if t == sub),
            "extra known additional-data sub-tag {sub:02} must fail validation"
        );
    }
    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        reference_label: Some("INV-1".to_string()),
        extra: vec![(SUB_TAG_REFERENCE_LABEL, "INV-2".to_string())],
        ..crate::AdditionalData::default()
    });
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::DuplicateTag(SUB_TAG_REFERENCE_LABEL))
        ),
        "extra reference label must fail validation"
    );
    assert!(
        matches!(
            p.to_qris_string(),
            Err(QrisError::DuplicateTag(SUB_TAG_REFERENCE_LABEL))
        ),
        "serializer must refuse the extra reference label"
    );

    // Legitimate unknown nested sub-tags stay legitimate and
    // round-trip, including a repeated unknown sub-tag: unlike the
    // top level, the nested parser preserves repeats verbatim, so
    // validation mirrors it rather than inventing a stricter rule.
    let mut p = valid();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((4, "slot-ext".to_string()));
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((4, "slot-ext-2".to_string()));
    p.additional_data = Some(crate::AdditionalData {
        extra: vec![(9, "ad-ext".to_string()), (9, "ad-ext-2".to_string())],
        ..crate::AdditionalData::default()
    });
    assert!(validate(&p).is_ok(), "unknown nested sub-tags are fine");
    let reparsed = QrisPayload::parse(&p.to_qris_string().unwrap()).unwrap();
    assert_eq!(
        reparsed.merchant_accounts[0].extra_sub_tags,
        p.merchant_accounts[0].extra_sub_tags
    );
    assert_eq!(
        reparsed.additional_data.unwrap().extra,
        p.additional_data.unwrap().extra
    );
}

#[test]
fn unemittable_extra_tags_fail_validation_like_the_serializer() {
    // Tags are two decimal digits on the wire: the serializer refuses
    // a tag past 99, but validate() blessed one in every `extra` vec,
    // so a payload could pass validation and then fail to serialise
    // at all. Mirror the serializer at all three nesting levels.
    let mut p = valid();
    p.extra.push((100, "x".to_string()));
    assert!(validate(&p).is_err(), "extra tag 100 must fail validation");

    let mut p = valid();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((255, "x".to_string()));
    assert!(
        validate(&p).is_err(),
        "merchant sub-tag 255 must fail validation"
    );

    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        extra: vec![(100, "x".to_string())],
        ..crate::AdditionalData::default()
    });
    assert!(
        validate(&p).is_err(),
        "additional-data sub-tag 100 must fail validation"
    );

    // Tag 99 is the last emittable unknown tag and stays legitimate.
    let mut p = valid();
    p.extra.push((99, "edge".to_string()));
    assert!(validate(&p).is_ok(), "extra tag 99 is fine");
    let reparsed = QrisPayload::parse(&p.to_qris_string().unwrap()).unwrap();
    assert_eq!(reparsed.extra, p.extra);
}

#[test]
fn overlong_extra_values_fail_validation_like_the_serializer() {
    // Lengths are two decimal digits on the wire: the serializer
    // refuses a value past 99 BYTES, but validate() blessed one in
    // every `extra` vec (the tag-past-99 twin was fixed earlier), so
    // a payload could pass validation and then fail to serialise.
    let mut p = valid();
    p.extra.push((64, "A".repeat(100)));
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::FieldTooLong { tag: 64, len: 100 })
        ),
        "overlong top-level extra value must fail validation"
    );
    assert!(
        matches!(
            p.to_qris_string(),
            Err(QrisError::FieldTooLong { tag: 64, len: 100 })
        ),
        "serializer parity for overlong extra value"
    );

    // Byte length, not character count: 50 two-byte chars are 100
    // bytes on the wire.
    let mut p = valid();
    p.extra.push((64, "\u{e9}".repeat(50)));
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::FieldTooLong { tag: 64, len: 100 })
        ),
        "extra value length is measured in bytes"
    );

    let mut p = valid();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((4, "A".repeat(100)));
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::FieldTooLong { tag: 4, len: 100 })
        ),
        "overlong merchant extra sub-tag value must fail validation"
    );

    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        extra: vec![(9, "A".repeat(100))],
        ..crate::AdditionalData::default()
    });
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::FieldTooLong { tag: 9, len: 100 })
        ),
        "overlong additional-data extra value must fail validation"
    );

    // Exactly 99 bytes is the last emittable top-level value and
    // stays legitimate, round-tripping verbatim.
    let mut p = valid();
    p.extra.push((64, "A".repeat(99)));
    assert!(validate(&p).is_ok(), "99-byte extra value is fine");
    let reparsed = QrisPayload::parse(&p.to_qris_string().unwrap()).unwrap();
    assert_eq!(reparsed.extra, p.extra);
}

#[test]
fn nested_aggregate_past_99_bytes_fails_validation_like_the_serializer() {
    // Each nested sub-tag can fit alone while their encoded sum
    // overflows the outer tag's two-digit length: tag 62 (or a
    // merchant slot 26-51) then cannot be emitted at all, which the
    // serializer refuses but validate() blessed.
    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        extra: vec![(9, "A".repeat(60)), (10, "B".repeat(60))],
        ..crate::AdditionalData::default()
    });
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::FieldTooLong {
                tag: TAG_ADDITIONAL_DATA,
                len: 128
            })
        ),
        "additional-data aggregate past 99 bytes must fail validation"
    );
    assert!(
        matches!(
            p.to_qris_string(),
            Err(QrisError::FieldTooLong {
                tag: TAG_ADDITIONAL_DATA,
                len: 128
            })
        ),
        "serializer parity for additional-data aggregate"
    );

    // Merchant slot: GUID (14+4) + NMID (15+4) already use 37 of the
    // 99 bytes, so a 60-byte extra sub-tag overflows the slot.
    let mut p = valid();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((4, "A".repeat(60)));
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::FieldTooLong { tag: 26, len: 101 })
        ),
        "merchant slot aggregate past 99 bytes must fail validation"
    );

    // Boundary: a lone 95-byte additional-data extra encodes to
    // exactly 99 nested bytes and stays legitimate.
    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        extra: vec![(9, "A".repeat(95))],
        ..crate::AdditionalData::default()
    });
    assert!(validate(&p).is_ok(), "99-byte nested aggregate is fine");
    let reparsed = QrisPayload::parse(&p.to_qris_string().unwrap()).unwrap();
    assert_eq!(
        reparsed.additional_data.unwrap().extra,
        p.additional_data.unwrap().extra
    );
}

#[test]
fn typed_fields_past_99_bytes_fail_validation_like_the_serializer() {
    // Twin of the builder refusal: validate() checked typed fields
    // for shape/character caps only, so it blessed payloads the
    // serializer refuses with FieldTooLong (100-byte GUID/PAN/
    // criteria/labels/NMID, a 25-char four-byte merchant name,
    // leading-zero amount/tip strings).
    let long = "A".repeat(100);
    let mut cases: Vec<(QrisPayload, u8)> = Vec::new();

    let mut p = valid();
    p.merchant_name = "\u{1f600}".repeat(25);
    cases.push((p, 59));
    let mut p = valid();
    p.merchant_accounts[0].guid = long.clone();
    cases.push((p, 0));
    let mut p = valid();
    p.merchant_accounts[0].merchant_pan = Some(long.clone());
    cases.push((p, 1));
    let mut p = valid();
    p.merchant_accounts[0].nmid = format!("ID1020{}", "1".repeat(94));
    cases.push((p, 2));
    let mut p = valid();
    p.merchant_accounts[0].criteria = Some(long.clone());
    cases.push((p, 3));
    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        bill_number: Some(long.clone()),
        ..crate::AdditionalData::default()
    });
    cases.push((p, 1));
    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        purpose: Some(long.clone()),
        ..crate::AdditionalData::default()
    });
    cases.push((p, 8));
    let mut p = valid();
    p.initiation = crate::InitiationMethod::Dynamic;
    p.amount = Some(format!("{}1", "0".repeat(99)));
    cases.push((p, 54));
    let mut p = valid();
    p.tip = Some(crate::payload::Tip::Fixed {
        amount: format!("{}1", "0".repeat(99)),
    });
    cases.push((p, 56));
    let mut p = valid();
    p.tip = Some(crate::payload::Tip::Percentage {
        percent: format!("{}5", "0".repeat(99)),
    });
    cases.push((p, 57));

    for (p, tag) in &cases {
        assert!(
            matches!(validate(p), Err(QrisError::FieldTooLong { tag: t, len: 100 }) if t == *tag),
            "typed field for tag {tag} past 99 bytes must fail validation, got {:?}",
            validate(p)
        );
        assert!(
            matches!(
                p.to_qris_string(),
                Err(QrisError::FieldTooLong { tag: t, len: 100 }) if t == *tag
            ),
            "serializer parity for typed tag {tag}"
        );
    }
}

#[test]
fn display_control_characters_fail_validation() {
    // validate() must not bless what parse refuses: bidi overrides,
    // newline/ESC/C1 controls and invisible format marks in the
    // merchant identity the payer confirms, the slot identity, the
    // postal code, additional-data labels or extra values.
    let mut cases: Vec<(QrisPayload, u8)> = Vec::new();
    let mut p = valid();
    p.merchant_name = "Test\u{202e}EVIL".to_string();
    cases.push((p, 59));
    let mut p = valid();
    p.merchant_name = "\u{200b}\u{2066}".to_string();
    cases.push((p, 59));
    let mut p = valid();
    p.merchant_city = "Jakarta\nVerified".to_string();
    cases.push((p, 60));
    let mut p = valid();
    p.postal_code = Some("10110\u{7f}".to_string());
    cases.push((p, 61));
    let mut p = valid();
    p.merchant_accounts[0].guid = "ID.CO.QRIS.WWW\u{200b}".to_string();
    cases.push((p, 0));
    let mut p = valid();
    p.merchant_accounts[0].merchant_pan = Some("9360\u{202a}1234".to_string());
    cases.push((p, 1));
    let mut p = valid();
    p.merchant_accounts[0].criteria = Some("UKE\u{85}".to_string());
    cases.push((p, 3));
    let mut p = valid();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((9, "A\u{feff}B".to_string()));
    cases.push((p, 9));
    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        reference_label: Some("INV-1\rINV-2".to_string()),
        ..crate::AdditionalData::default()
    });
    cases.push((p, 5));
    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        extra: vec![(9, "A\nB".to_string())],
        ..crate::AdditionalData::default()
    });
    cases.push((p, 9));
    let mut p = valid();
    p.extra.push((64, "A\u{202e}B".to_string()));
    cases.push((p, 64));

    for (p, tag) in &cases {
        assert!(
            matches!(validate(p), Err(QrisError::InvalidTagValue { tag: t, .. }) if t == *tag),
            "display-control value for tag {tag} must fail validation, got {:?}",
            validate(p)
        );
        assert!(
            p.to_qris_string().is_err(),
            "serializer parity for display-control tag {tag}"
        );
    }
}

#[test]
fn empty_additional_data_container_fails_validation_like_the_parser() {
    // Constructed twin of the wire "6200": Some(AdditionalData::default())
    // is a present template carrying nothing. validate() applies the
    // parser's rules to constructed payloads, so it must refuse the
    // empty container instead of blessing a value the serialiser
    // silently drops and the builder normalises to None. A container
    // carrying only an unknown sub-tag is not empty and stays valid.
    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData::default());
    let errors = validate_all(&p);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        matches!(
            errors[0],
            QrisError::InvalidTagValue {
                tag: TAG_ADDITIONAL_DATA,
                ..
            }
        ),
        "got {:?}",
        errors[0]
    );

    let mut p = valid();
    let mut ad = crate::AdditionalData::default();
    ad.extra.push((99, "x".to_string()));
    p.additional_data = Some(ad);
    assert!(validate(&p).is_ok(), "unknown-only tag 62 is not empty");
}

#[test]
fn whitespace_only_known_fields_fail_validation_like_empty_ones() {
    // Constructed twin of the parser rule: validate() must not bless
    // a whitespace-only GUID/PAN/criteria/postal code/label that the
    // parser refuses on the wire. Unknown extra values stay opaque.
    let mut p = valid();
    p.merchant_accounts[0].guid = " ".to_string();
    assert!(validate(&p).is_err(), "whitespace-only GUID");

    let mut p = valid();
    p.merchant_accounts[0].merchant_pan = Some("   ".to_string());
    assert!(validate(&p).is_err(), "whitespace-only PAN");

    let mut p = valid();
    p.merchant_accounts[0].criteria = Some(" ".to_string());
    assert!(validate(&p).is_err(), "whitespace-only criteria");

    let mut p = valid();
    p.postal_code = Some("   ".to_string());
    assert!(validate(&p).is_err(), "whitespace-only postal code");

    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        bill_number: Some("   ".to_string()),
        ..crate::AdditionalData::default()
    });
    assert!(validate(&p).is_err(), "whitespace-only bill number");

    let mut p = valid();
    p.extra.push((99, "   ".to_string()));
    assert!(validate(&p).is_ok(), "unknown extra value is opaque");
}

#[test]
fn overlong_mcc_and_currency_fail_validation() {
    // Constructed-payload twin of the parser rule: exactly four
    // MCC digits, exactly three currency digits. "3600" is not
    // IDR (360) and a five-digit MCC names no category.
    let mut p = valid();
    p.merchant_category_code = "58121".to_string();
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::InvalidTagValue { tag: TAG_MCC, .. })
        ),
        "five-digit MCC must fail validation"
    );
    let mut p = valid();
    p.currency = "3600".to_string();
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::InvalidTagValue {
                tag: TAG_CURRENCY,
                ..
            })
        ),
        "four-digit currency must fail validation"
    );
}

#[test]
fn nested_aggregate_of_exactly_100_bytes_fails_validation() {
    // 100 is the first unemittable aggregate: the outer length
    // field holds two digits, so validate() must refuse at 100,
    // not only past it, matching the serializer.
    let mut p = valid();
    p.additional_data = Some(crate::AdditionalData {
        extra: vec![(9, "A".repeat(96))],
        ..crate::AdditionalData::default()
    });
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::FieldTooLong {
                tag: TAG_ADDITIONAL_DATA,
                len: 100
            })
        ),
        "100-byte additional-data aggregate must fail validation"
    );
    assert!(
        matches!(
            p.to_qris_string(),
            Err(QrisError::FieldTooLong {
                tag: TAG_ADDITIONAL_DATA,
                len: 100
            })
        ),
        "serializer parity at exactly 100 bytes"
    );

    // Merchant slot: GUID (14+4) + NMID (15+4) = 37, plus a
    // 59-byte extra sub-tag (63 encoded) lands on exactly 100.
    let mut p = valid();
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((4, "A".repeat(59)));
    assert!(
        matches!(
            validate(&p),
            Err(QrisError::FieldTooLong { tag: 26, len: 100 })
        ),
        "100-byte merchant-slot aggregate must fail validation"
    );
}

#[test]
fn validate_refuses_payload_over_total_size_cap_like_the_parser() {
    // Constructed twin of the parser cap: many distinct unknown
    // extras are each field-legal, but their total serialises past
    // the 4096-byte cap parse refuses, so validation must not
    // bless a payload that cannot re-parse. It is the only error:
    // no field is individually wrong.
    let mut p = valid();
    for tag in (2..=25u8).chain(64..=99) {
        p.extra.push((tag, "A".repeat(99)));
    }
    let expected = valid().to_qris_string().unwrap().len() + 60 * 103;
    assert!(expected > 4096);
    let errors = validate_all(&p);
    assert_eq!(errors.len(), 1, "only the total-size error: {errors:?}");
    assert!(
        matches!(
            errors[0],
            QrisError::TooLong { max: 4096, got } if got == expected
        ),
        "got {:?}",
        errors[0]
    );
    assert!(matches!(
        validate(&p),
        Err(QrisError::TooLong { max: 4096, got }) if got == expected
    ));
}
