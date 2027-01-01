//! Unit tests for `payload`.
//!
//! Moved out of `payload.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `payload.rs` with:
//!   `#[cfg(test)] #[path = "payload_tests.rs"] mod tests;`

use super::*;

fn minimal_payload() -> String {
    // Build a valid minimal static payload through the builder
    QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test Merchant")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .build()
        .unwrap()
        .to_qris_string()
        .unwrap()
}

#[test]
fn parse_and_round_trip() {
    let s = minimal_payload();
    let p = QrisPayload::parse(&s).unwrap();
    let s2 = p.to_qris_string().unwrap();
    assert_eq!(s, s2, "round-trip must be identity");
}

#[test]
fn nmid_accessor() {
    let s = minimal_payload();
    let p = QrisPayload::parse(&s).unwrap();
    assert_eq!(p.nmid(), "ID1020001234567");
}

#[test]
fn into_dynamic_sets_amount() {
    let s = minimal_payload();
    let p = QrisPayload::parse(&s).unwrap();
    let dyn_p = p.into_dynamic("50000").unwrap();
    assert!(dyn_p.is_dynamic());
    assert_eq!(dyn_p.amount.as_deref(), Some("50000"));
    // The serialised result must still have a valid CRC
    assert!(QrisPayload::is_valid_crc(&dyn_p.to_qris_string().unwrap()));
}

#[test]
fn into_static_clears_amount() {
    let s = minimal_payload();
    let p = QrisPayload::parse(&s)
        .unwrap()
        .into_dynamic("50000")
        .unwrap()
        .into_static();
    assert!(p.is_static());
    assert!(p.amount.is_none());
}

#[test]
fn invalid_crc_rejected() {
    let mut s = minimal_payload();
    // Corrupt the last character of the CRC
    let last = s.pop().unwrap();
    s.push(if last == 'F' { '0' } else { 'F' });
    assert!(QrisPayload::parse(&s).is_err());
}

#[test]
fn duplicate_amount_tag_is_refused_not_last_wins() {
    // Two tag-54 amounts: this parser used to keep the LAST (11111) while a
    // payer app reading the FIRST would charge 50000 — the POS and the
    // customer would disagree on the amount. Ambiguous payloads refuse.
    let dynamic = QrisPayload::parse(&minimal_payload())
        .unwrap()
        .into_dynamic("50000")
        .unwrap()
        .to_qris_string()
        .unwrap();
    let without_crc = &dynamic[..dynamic.len() - 8];
    let forged = crc::append_crc(format!("{without_crc}540511111"));
    let err = QrisPayload::parse(&forged).expect_err("duplicate amount tag must refuse");
    assert!(
        matches!(err, QrisError::DuplicateTag(TAG_AMOUNT)),
        "got {err:?}"
    );
}

#[test]
fn duplicate_merchant_name_tag_is_refused() {
    let s = minimal_payload();
    let without_crc = &s[..s.len() - 8];
    let forged = crc::append_crc(format!("{without_crc}5905OTHER"));
    let err = QrisPayload::parse(&forged).expect_err("duplicate merchant name must refuse");
    assert!(
        matches!(err, QrisError::DuplicateTag(TAG_MERCHANT_NAME)),
        "got {err:?}"
    );
}

#[test]
fn duplicate_nmid_sub_tag_is_refused_not_last_wins() {
    // Same ambiguity one level down: two NMID sub-tags in one merchant slot
    // used to resolve to the last, silently re-pointing the payment at a
    // different merchant than a first-wins reader would pay.
    let slot = tlv::encode_nested(
        26,
        &[
            (SUB_TAG_GUID, "ID.CO.QRIS.WWW"),
            (SUB_TAG_NMID, "ID1020001234567"),
            (SUB_TAG_NMID, "ID9999007654321"),
        ],
    )
    .unwrap();
    let partial = format!("000201010211{slot}5204581253033605802ID5913Test Merchant6007Jakarta");
    let forged = crc::append_crc(partial);
    let err = QrisPayload::parse(&forged).expect_err("duplicate NMID sub-tag must refuse");
    assert!(
        matches!(err, QrisError::DuplicateTag(SUB_TAG_NMID)),
        "got {err:?}"
    );
}

fn reforge(partial: &str) -> String {
    crc::append_crc(partial.to_string())
}

fn minimal_partial() -> String {
    let s = minimal_payload();
    s[..s.len() - 8].to_string()
}

#[test]
fn missing_crc_tag_is_refused_even_with_correct_checksum() {
    // Checksum digits appended without the 6304 tag/length prefix: the old
    // verifier only compared the last four characters, so this passed.
    let partial = minimal_partial();
    let forged = format!("{partial}{:04X}", crc::crc16_ccitt(&partial));
    let err = QrisPayload::parse(&forged).expect_err("missing 6304 must refuse");
    assert!(matches!(err, QrisError::MissingTag(TAG_CRC)), "got {err:?}");
    assert!(!QrisPayload::is_valid_crc(&forged));
}

#[test]
fn lowercase_crc_hex_is_refused() {
    // Find a payload whose CRC contains a hex letter, then lowercase it.
    let mut forged = None;
    for i in 0..100 {
        let s = QrisBuilder::new()
            .nmid("ID1020001234567")
            .merchant_name(format!("Merchant {i}"))
            .merchant_city("Jakarta")
            .merchant_category_code("5812")
            .build()
            .unwrap()
            .to_qris_string()
            .unwrap();
        if s[s.len() - 4..].chars().any(|c| c.is_ascii_alphabetic()) {
            forged = Some(format!(
                "{}{}",
                &s[..s.len() - 4],
                s[s.len() - 4..].to_lowercase()
            ));
            break;
        }
    }
    let forged = forged.expect("some CRC in 100 tries contains a letter");
    assert!(
        QrisPayload::parse(&forged).is_err(),
        "lowercase CRC must refuse"
    );
}

#[test]
fn payload_format_must_be_01_and_first() {
    let partial = minimal_partial();
    let wrong_value = reforge(&partial.replacen("000201", "000202", 1));
    let err = QrisPayload::parse(&wrong_value).expect_err("format 02 must refuse");
    assert!(
        matches!(
            err,
            QrisError::InvalidTagValue {
                tag: TAG_PAYLOAD_FORMAT,
                ..
            }
        ),
        "got {err:?}"
    );

    let missing = reforge(&partial[6..]);
    assert!(
        QrisPayload::parse(&missing).is_err(),
        "missing tag 00 must refuse"
    );

    let swapped = reforge(&format!("010211000201{}", &partial[12..]));
    assert!(
        QrisPayload::parse(&swapped).is_err(),
        "tag 00 not first must refuse"
    );
}

#[test]
fn initiation_must_be_present_and_known() {
    let partial = minimal_partial();
    let unknown = reforge(&partial.replacen("010211", "010299", 1));
    let err =
        QrisPayload::parse(&unknown).expect_err("initiation 99 must refuse, not default static");
    assert!(
        matches!(
            err,
            QrisError::InvalidTagValue {
                tag: TAG_INITIATION_METHOD,
                ..
            }
        ),
        "got {err:?}"
    );

    let missing = reforge(&format!("000201{}", &partial[12..]));
    assert!(
        QrisPayload::parse(&missing).is_err(),
        "missing tag 01 must refuse"
    );
}

#[test]
fn is_valid_qris_requires_a_parseable_payload_not_just_crc() {
    let crc_only = reforge("000201010211");
    assert!(QrisPayload::is_valid_crc(&crc_only));
    assert!(
        !crate::is_valid_qris(&crc_only),
        "no merchant account: not a valid QRIS"
    );
    assert!(crate::is_valid_qris(&minimal_payload()));
}

#[test]
fn compute_crc_does_not_double_append_6304() {
    let partial = minimal_partial();
    assert_eq!(
        crate::compute_crc(&format!("{partial}6304")),
        crate::compute_crc(&partial)
    );
}

#[test]
fn missing_mandatory_tags_refuse_instead_of_defaulting() {
    // Currency defaulted to 360 and country to ID, MCC/name/city to empty:
    // a payload missing them parsed as an IDR Indonesian merchant anyway.
    let partial = minimal_partial();
    for (segment, tag) in [
        ("52045812", TAG_MCC),
        ("5303360", TAG_CURRENCY),
        ("5802ID", TAG_COUNTRY),
        ("5913Test Merchant", TAG_MERCHANT_NAME),
        ("6007Jakarta", TAG_MERCHANT_CITY),
    ] {
        assert!(partial.contains(segment), "fixture must contain {segment}");
        let forged = reforge(&partial.replace(segment, ""));
        let err =
            QrisPayload::parse(&forged).expect_err(&format!("missing tag {tag:02} must refuse"));
        assert!(
            matches!(err, QrisError::MissingTag(t) if t == tag),
            "tag {tag:02}: got {err:?}"
        );
    }
}

#[test]
fn empty_or_malformed_mandatory_values_refuse() {
    let partial = minimal_partial();
    for (from, to, tag) in [
        ("5303360", "5300", TAG_CURRENCY),
        ("5303360", "5303ABC", TAG_CURRENCY),
        ("5303360", "530236", TAG_CURRENCY),
        ("5802ID", "5802I1", TAG_COUNTRY),
        ("5802ID", "5802id", TAG_COUNTRY),
        ("52045812", "5204581A", TAG_MCC),
        ("52045812", "5203581", TAG_MCC),
        ("5913Test Merchant", "5900", TAG_MERCHANT_NAME),
        ("6007Jakarta", "6000", TAG_MERCHANT_CITY),
    ] {
        let forged = reforge(&partial.replace(from, to));
        let err = QrisPayload::parse(&forged).expect_err(&format!("{to} must refuse"));
        assert!(
            matches!(err, QrisError::InvalidTagValue { tag: t, .. } if t == tag),
            "{to}: got {err:?}"
        );
    }
}

#[test]
fn merchant_slot_without_guid_refuses() {
    let slot = tlv::encode_nested(26, &[(SUB_TAG_NMID, "ID1020001234567")]).unwrap();
    let partial = format!("000201010211{slot}5204581253033605802ID5913Test Merchant6007Jakarta");
    let err = QrisPayload::parse(&reforge(&partial)).expect_err("slot without GUID must refuse");
    assert!(
        matches!(err, QrisError::InvalidTagValue { tag: 26, .. }),
        "got {err:?}"
    );
}

fn with_segment(segment: &str) -> String {
    // Insert a 54-57 segment in tag order (before country tag 58).
    reforge(&minimal_partial().replace("5802ID", &format!("{segment}5802ID")))
}

#[test]
fn tip_indicator_must_be_a_known_value() {
    for bad in ["550204", "550299", "55011", "5502AB"] {
        let err = QrisPayload::parse(&with_segment(bad))
            .expect_err(&format!("{bad} must refuse, not read as no tip"));
        assert!(
            matches!(
                err,
                QrisError::InvalidTagValue {
                    tag: TAG_TIP_INDICATOR,
                    ..
                }
            ),
            "{bad}: got {err:?}"
        );
    }
}

#[test]
fn tip_indicator_01_is_consumer_prompted_and_round_trips() {
    // EMVCo tag 55 = "01": consumer is prompted to enter the tip; there is
    // no 56/57 detail tag. This used to be silently dropped to no tip.
    let parsed = QrisPayload::parse(&with_segment("550201")).unwrap();
    assert_eq!(parsed.tip, Some(Tip::Prompted));
    let raw = parsed.to_qris_string().unwrap();
    assert!(
        raw.contains("550201"),
        "prompted tip must survive serialisation: {raw}"
    );
    assert_eq!(QrisPayload::parse(&raw).unwrap().tip, Some(Tip::Prompted));
}

#[test]
fn fee_tags_must_pair_with_their_indicator() {
    // Orphan fee detail, mismatched detail, and detail beside a prompted
    // indicator are all ambiguous: one reader applies the fee, another
    // ignores it, and the totals disagree.
    for bad in [
        "56041000",              // fixed fee, no indicator
        "57030.7",               // percent fee, no indicator
        "55020257030.7",         // fixed indicator, percent detail
        "55020356041000",        // percent indicator, fixed detail
        "55020156041000",        // prompted indicator with fixed detail
        "5502025604100057030.7", // both details
    ] {
        assert!(
            QrisPayload::parse(&with_segment(bad)).is_err(),
            "{bad} must refuse"
        );
    }
    // Indicator without its detail keeps the existing IncompleteTip error.
    for incomplete in ["550202", "550203"] {
        let err = QrisPayload::parse(&with_segment(incomplete)).unwrap_err();
        assert!(
            matches!(err, QrisError::IncompleteTip),
            "{incomplete}: got {err:?}"
        );
    }
    // Correct pairings still parse.
    assert!(QrisPayload::parse(&with_segment("55020256041000")).is_ok());
    assert!(QrisPayload::parse(&with_segment("55020357030.7")).is_ok());
}

#[test]
fn static_must_not_carry_amount_and_dynamic_must() {
    let err = QrisPayload::parse(&with_segment("540550000"))
        .expect_err("static payload with embedded amount must refuse");
    assert!(
        matches!(
            err,
            QrisError::InvalidTagValue {
                tag: TAG_AMOUNT,
                ..
            }
        ),
        "got {err:?}"
    );

    let dynamic_no_amount = reforge(&minimal_partial().replace("010211", "010212"));
    let err = QrisPayload::parse(&dynamic_no_amount)
        .expect_err("dynamic payload without amount must refuse");
    assert!(
        matches!(err, QrisError::MissingTag(TAG_AMOUNT)),
        "got {err:?}"
    );
}

#[test]
fn amount_must_be_a_positive_wire_decimal() {
    let dynamic = |segment: &str| {
        reforge(
            &minimal_partial()
                .replace("010211", "010212")
                .replace("5802ID", &format!("{segment}5802ID")),
        )
    };
    for bad in [
        "54010",
        "5403abc",
        "5406+50000",
        "5407 50000 ",
        "540650.000",
        "5400",
    ] {
        let err = QrisPayload::parse(&dynamic(bad)).expect_err(&format!(
            "{bad} must refuse at parse, not only in validate()"
        ));
        assert!(
            matches!(err, QrisError::InvalidAmount(_)),
            "{bad}: got {err:?}"
        );
    }
    // Canonical forms still parse.
    assert!(QrisPayload::parse(&dynamic("540550000")).is_ok());
    assert!(QrisPayload::parse(&dynamic("540850000.00")).is_ok());
}

#[test]
fn fee_values_must_be_wire_decimals() {
    for bad in [
        "5502025603abc",   // fixed fee not a number
        "5502025606+1000", // fixed fee with sign
        "5502035703999",   // percent over 100
        "5502035701.",     // percent is just a dot
        "55020357025.",    // percent trailing dot
        "5502035702.5",    // percent leading dot
    ] {
        assert!(
            QrisPayload::parse(&with_segment(bad)).is_err(),
            "{bad} must refuse"
        );
    }
}

#[test]
fn invalid_nmid_in_merchant_slot_is_refused() {
    // A sticker whose NMID is not ID<4-digit acquirer><digits> does not
    // identify a merchant a payer app can settle to; parse used to accept
    // any non-empty string in sub-tag 02.
    let partial = minimal_partial();
    let forged = reforge(&partial.replacen("ID1020001234567", "ID1020ABC123456", 1));
    let err = QrisPayload::parse(&forged).expect_err("invalid NMID must refuse");
    assert!(matches!(err, QrisError::InvalidNmid(_)), "got {err:?}");

    // Same rule in an additional slot (tag 51 central repository).
    let slot51 = tlv::encode_nested(
        51,
        &[
            (SUB_TAG_GUID, "ID.CO.QRIS.WWW"),
            (SUB_TAG_NMID, "ID1020ABC123"),
        ],
    )
    .unwrap();
    let forged = reforge(&partial.replacen("52045812", &format!("{slot51}52045812"), 1));
    let err = QrisPayload::parse(&forged).expect_err("invalid slot-51 NMID must refuse");
    assert!(matches!(err, QrisError::InvalidNmid(_)), "got {err:?}");
}

#[test]
fn overlong_merchant_name_and_city_are_refused() {
    // EMVCo caps tag 59 at 25 characters and tag 60 at 15; a longer
    // value is truncated by some payer apps and shown whole by others,
    // so the merchant identity the payer confirms is ambiguous.
    let partial = minimal_partial();
    let forged =
        reforge(&partial.replacen("5913Test Merchant", &format!("5926{}", "A".repeat(26)), 1));
    let err = QrisPayload::parse(&forged).expect_err("26-character name must refuse");
    assert!(
        matches!(
            err,
            QrisError::InvalidTagValue {
                tag: TAG_MERCHANT_NAME,
                ..
            }
        ),
        "got {err:?}"
    );

    let forged = reforge(&partial.replacen("6007Jakarta", &format!("6016{}", "B".repeat(16)), 1));
    let err = QrisPayload::parse(&forged).expect_err("16-character city must refuse");
    assert!(
        matches!(
            err,
            QrisError::InvalidTagValue {
                tag: TAG_MERCHANT_CITY,
                ..
            }
        ),
        "got {err:?}"
    );
}

#[test]
fn whitespace_only_merchant_identity_is_refused_at_parse() {
    // CRC-correct payloads whose name/city tags carry only spaces:
    // structurally present, but no merchant identity for the payer.
    let s = minimal_payload();
    let body = &s[..s.len() - 8];
    let forged_name = crc::append_crc(body.replace("5913Test Merchant", "5903   "));
    assert!(
        QrisPayload::parse(&forged_name).is_err(),
        "spaces-only merchant name must refuse"
    );
    let forged_city = crc::append_crc(body.replace("6007Jakarta", "6003   "));
    assert!(
        QrisPayload::parse(&forged_city).is_err(),
        "spaces-only merchant city must refuse"
    );
}

#[test]
fn overlong_postal_code_is_refused_at_parse() {
    let s = minimal_payload();
    let body = &s[..s.len() - 8];
    let forged = crc::append_crc(format!("{body}611112345678901"));
    assert!(
        QrisPayload::parse(&forged).is_err(),
        "11-char postal code must refuse at parse"
    );
    let boundary = crc::append_crc(format!("{body}61101234567890"));
    assert_eq!(
        QrisPayload::parse(&boundary)
            .unwrap()
            .postal_code
            .as_deref(),
        Some("1234567890"),
        "10-char boundary parses"
    );
}

#[test]
fn oversize_payload_is_refused_before_parse() {
    // An otherwise-valid payload padded past the total-size cap with
    // distinct unknown tags (each at the 99-byte TLV ceiling) and a
    // correct CRC. Without a total cap this parses, so a crafted
    // multi-megabyte string buys unbounded CRC/TLV work and an
    // unbounded `extra` vec from every caller that hands us a string.
    let mut partial = minimal_partial();
    for tag in (2..=25u8).chain(64..=99) {
        partial.push_str(&format!("{tag:02}99{}", "A".repeat(99)));
    }
    let forged = reforge(&partial);
    assert!(
        forged.len() > 4096,
        "fixture must exceed the cap: {}",
        forged.len()
    );
    let err = QrisPayload::parse(&forged).expect_err("oversize payload must refuse");
    assert!(
        matches!(err, QrisError::TooLong { max: 4096, got } if got == forged.len()),
        "got {err:?}"
    );
    assert!(!is_valid_qris(&forged));
    assert!(!QrisPayload::is_valid_crc(&forged));
}

#[test]
fn unknown_tags_survive_round_trip_at_every_level() {
    // Forward compatibility: tags this version does not understand (a
    // future EMVCo field top-level, inside the merchant slot, or inside
    // additional data) must be preserved verbatim, not dropped -- dropping
    // one re-issues a sticker that no longer says what the acquirer sent.
    let slot = tlv::encode_nested(
        26,
        &[
            (SUB_TAG_GUID, "ID.CO.QRIS.WWW"),
            (SUB_TAG_NMID, "ID1020001234567"),
            (9, "slot-extra"),
        ],
    )
    .unwrap();
    let additional =
        tlv::encode_nested(62, &[(SUB_TAG_BILL_NUMBER, "INV-1"), (9, "ad-extra")]).unwrap();
    let partial = format!(
        "000201010211{slot}5204581253033605802ID5913Test Merchant6007Jakarta{additional}6407top-ext"
    );
    let parsed = QrisPayload::parse(&reforge(&partial)).unwrap();
    assert_eq!(parsed.extra, vec![(64, "top-ext".to_string())]);
    assert_eq!(
        parsed.merchant_accounts[0].extra_sub_tags,
        vec![(9, "slot-extra".to_string())]
    );
    let ad = parsed.additional_data.as_ref().unwrap();
    assert_eq!(ad.bill_number.as_deref(), Some("INV-1"));
    assert_eq!(ad.extra, vec![(9, "ad-extra".to_string())]);

    let reserialised = parsed.to_qris_string().unwrap();
    let reparsed = QrisPayload::parse(&reserialised).unwrap();
    assert_eq!(reparsed.extra, parsed.extra);
    assert_eq!(
        reparsed.merchant_accounts[0].extra_sub_tags,
        parsed.merchant_accounts[0].extra_sub_tags
    );
    assert_eq!(reparsed.additional_data.unwrap().extra, ad.extra);
}

#[test]
fn duplicate_additional_data_field_is_refused_not_last_wins() {
    // Two bill numbers in tag 62: last-wins here while a first-wins reader
    // reconciles against the other invoice. Same rule as the merchant slot.
    let additional = tlv::encode_nested(
        62,
        &[
            (SUB_TAG_BILL_NUMBER, "INV-1"),
            (SUB_TAG_BILL_NUMBER, "INV-2"),
        ],
    )
    .unwrap();
    let forged = reforge(&format!("{}{additional}", minimal_partial()));
    let err = QrisPayload::parse(&forged).expect_err("duplicate bill number must refuse");
    assert!(
        matches!(err, QrisError::DuplicateTag(SUB_TAG_BILL_NUMBER)),
        "got {err:?}"
    );
}

#[test]
fn out_of_range_extra_tag_refuses_at_serialisation() {
    // Public `extra` vecs can hold tags the two-digit wire format cannot
    // express; serialising one must refuse rather than emit a three-digit
    // tag that shifts every following field for the payer app.
    let mut parsed = QrisPayload::parse(&minimal_payload()).unwrap();
    parsed.extra.push((100, "XY".to_string()));
    let err = parsed
        .to_qris_string()
        .expect_err("tag 100 cannot be serialised");
    assert!(
        matches!(err, QrisError::InvalidTagValue { tag: 100, .. }),
        "got {err:?}"
    );

    let mut parsed = QrisPayload::parse(&minimal_payload()).unwrap();
    parsed.merchant_accounts[0]
        .extra_sub_tags
        .push((100, "XY".to_string()));
    assert!(
        parsed.to_qris_string().is_err(),
        "out-of-range merchant sub-tag must refuse"
    );
}

#[test]
fn display_control_characters_are_refused_at_parse() {
    // A forged payload whose merchant name carries a bidi override
    // displays as different text in the payer app than the bytes
    // settle to; newline/ESC forge display lines and terminal
    // escapes; a zero-width-only name is invisible identity. Parse
    // refuses every TLV value carrying them, typed or extra, nested
    // or top-level -- mirroring build and validate.
    let slot = |guid: &str, extra: &str| {
        let inner = format!("00{:02}{guid}0215ID1020001234567{extra}", guid.len());
        format!("26{:02}{inner}", inner.len())
    };
    let head = |slot: &str| format!("000201010211{slot}5204581253033605802ID");
    let tail = "5913Test Merchant6007Jakarta";
    let good_slot = slot("ID.CO.QRIS.WWW", "");
    let cases: Vec<(String, u8)> = vec![
        // Merchant name with RLO, and invisible-only name.
        (
            format!("{}5910Test\u{202e}EVI6007Jakarta", head(&good_slot)),
            59,
        ),
        (
            format!("{}5906\u{200b}\u{202e}6007Jakarta", head(&good_slot)),
            59,
        ),
        // Merchant city with a forged second line.
        (
            format!("{}5913Test Merchant6015Jakarta\nVerifie", head(&good_slot)),
            60,
        ),
        // Postal code with ESC.
        (format!("{}{tail}610610110\u{1b}", head(&good_slot)), 61),
        // GUID with a zero-width space.
        (
            format!("{}{tail}", head(&slot("ID.CO.QRIS.WWW\u{200b}", ""))),
            0,
        ),
        // Unknown merchant sub-tag with a bidi isolate.
        (
            format!("{}{tail}", head(&slot("ID.CO.QRIS.WWW", "0905A\u{2066}B"))),
            9,
        ),
        // Additional-data reference label with CR.
        (format!("{}{tail}62150511INV-1\rINV-2", head(&good_slot)), 5),
        // Unknown top-level extra tag with a C1 control.
        (format!("{}{tail}6404A\u{85}B", head(&good_slot)), 64),
    ];
    for (partial, tag) in cases {
        let forged = reforge(&partial);
        let err =
            QrisPayload::parse(&forged).expect_err("display-control value must refuse at parse");
        assert!(
            matches!(err, QrisError::InvalidTagValue { tag: t, .. } if t == tag),
            "tag {tag}: got {err:?}"
        );
    }
}

#[test]
fn fixed_fee_past_u64_max_is_refused_by_parser_builder_and_validator() {
    // Tag 56 is money exactly like tag 54, and the amount rule already
    // refuses a wire-digit value past u64::MAX because it re-parses to an
    // error (or a truncated payer amount). The fixed fee only had the
    // shape check, so "18446744073709551616" (u64::MAX + 1) parsed,
    // built and validated clean while parse_amount(fee) downstream
    // refused it -- the POS total and the payer total could disagree.
    let overflow = "18446744073709551616";
    let dynamic = QrisPayload::parse(&minimal_payload())
        .unwrap()
        .into_dynamic("50000")
        .unwrap()
        .to_qris_string()
        .unwrap();
    let without_crc = &dynamic[..dynamic.len() - 8];
    let forged = crc::append_crc(format!("{without_crc}5502025620{overflow}"));
    let err = QrisPayload::parse(&forged).expect_err("overflowing fixed fee must refuse");
    assert!(
        matches!(err, QrisError::InvalidAmount(ref a) if a == overflow),
        "got {err:?}"
    );

    // Builder twin: refuse to emit what the parser refuses.
    let err = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test Merchant")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .amount("50000")
        .tip_fixed(overflow)
        .build()
        .expect_err("builder must refuse an overflowing fixed fee");
    assert!(
        matches!(err, QrisError::InvalidAmount(ref a) if a == overflow),
        "got {err:?}"
    );

    // Validator twin: a code-constructed payload must not be blessed.
    let mut p = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test Merchant")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .amount("50000")
        .tip_fixed("1000")
        .build()
        .unwrap();
    p.tip = Some(Tip::Fixed {
        amount: overflow.to_string(),
    });
    let err = p.validate().expect_err("validator must refuse the fee");
    assert!(
        matches!(err, QrisError::InvalidAmount(ref a) if a == overflow),
        "got {err:?}"
    );

    // Boundary: u64::MAX itself is representable and stays legitimate,
    // matching the tag-54 amount boundary.
    let max = u64::MAX.to_string();
    let forged = crc::append_crc(format!("{without_crc}5502025620{max}"));
    let parsed = QrisPayload::parse(&forged).unwrap();
    assert_eq!(
        parsed.tip,
        Some(Tip::Fixed { amount: max }),
        "u64::MAX fixed fee must parse"
    );
}

#[test]
fn every_single_byte_corruption_of_a_dynamic_payload_refuses() {
    // CRC-16 detects every single-byte burst, so no one-byte change to a
    // valid payload -- amount digit, merchant letter, length, tag or the
    // CRC digits themselves -- may parse, let alone parse to a different
    // amount or merchant. This pins CRC verification actually gating
    // parse: with the CRC check disabled, an amount-digit flip would
    // sail through as a different charge.
    let valid = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test Merchant")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .amount("50000")
        .tip_fixed("1000")
        .build()
        .unwrap()
        .to_qris_string()
        .unwrap();
    assert!(valid.is_ascii(), "fixture must stay single-byte per char");
    let bytes = valid.as_bytes();
    assert!(bytes.len() > 100, "loop must cover the whole payload");
    for i in 0..bytes.len() {
        let mut corrupted = bytes.to_vec();
        corrupted[i] = match corrupted[i] {
            b'0'..=b'9' => b'0' + (corrupted[i] - b'0' + 1) % 10,
            b'X' => b'Y',
            _ => b'X',
        };
        let corrupted = String::from_utf8(corrupted).unwrap();
        assert!(
            QrisPayload::parse(&corrupted).is_err(),
            "single-byte corruption at {i} ({:?} -> {:?}) must refuse: {corrupted}",
            bytes[i] as char,
            corrupted.as_bytes()[i] as char,
        );
    }
}

#[test]
fn every_truncation_of_a_dynamic_payload_refuses() {
    // No proper prefix of a valid payload is itself a payload: a cut
    // amount, a missing CRC tail or a length running past the end must
    // refuse rather than parse to a shorter merchant or amount. One
    // appended byte likewise breaks the CRC tail framing.
    let valid = QrisBuilder::new()
        .nmid("ID1020001234567")
        .merchant_name("Test Merchant")
        .merchant_city("Jakarta")
        .merchant_category_code("5812")
        .amount("50000")
        .build()
        .unwrap()
        .to_qris_string()
        .unwrap();
    for len in 0..valid.len() {
        assert!(
            QrisPayload::parse(&valid[..len]).is_err(),
            "truncation to {len} bytes must refuse"
        );
    }
    assert!(QrisPayload::parse(&format!("{valid}0")).is_err());
}

#[test]
fn empty_known_optional_sub_tags_refuse_at_parse_like_validate_and_builder() {
    // Twin parity: validate() and QrisBuilder::build already refuse a
    // known optional field set to "" (an empty reference/bill label
    // identifies no transaction for reconciliation, an empty PAN or
    // criteria identifies no merchant account), but the parser used to
    // accept the zero-length wire form (e.g. sub-tag 05 as "0500") and
    // hand back Some(""), which then re-serialised as the same
    // zero-length TLV other readers may refuse or read as absent.
    let s = minimal_payload();
    let without_crc = &s[..s.len() - 8];
    for sub in 1..=8u8 {
        let forged = crc::append_crc(format!("{without_crc}6204{sub:02}00"));
        let err = QrisPayload::parse(&forged)
            .expect_err("empty additional-data sub-tag must refuse at parse");
        assert!(
            matches!(
                err,
                QrisError::InvalidTagValue {
                    tag: TAG_ADDITIONAL_DATA,
                    ..
                }
            ),
            "sub-tag {sub:02}: got {err:?}"
        );
    }
    for (pan, criteria) in [(Some(""), None), (None, Some(""))] {
        let mut fields: Vec<(u8, &str)> = vec![(SUB_TAG_GUID, "ID.CO.QRIS.WWW")];
        if let Some(pan) = pan {
            fields.push((0x01, pan));
        }
        fields.push((SUB_TAG_NMID, "ID1020001234567"));
        if let Some(criteria) = criteria {
            fields.push((0x03, criteria));
        }
        let slot = tlv::encode_nested(26, &fields).unwrap();
        let partial =
            format!("000201010211{slot}5204581253033605802ID5913Test Merchant6007Jakarta");
        let forged = crc::append_crc(partial);
        let err = QrisPayload::parse(&forged)
            .expect_err("empty merchant PAN/criteria must refuse at parse");
        assert!(
            matches!(err, QrisError::InvalidTagValue { tag: 26, .. }),
            "got {err:?}"
        );
    }
}

#[test]
fn empty_additional_data_container_refuses_at_parse_like_empty_sub_tags() {
    // Twin parity, one level up from the empty known sub-tag fix: an
    // empty tag-62 template ("6200") is a present container carrying
    // no label at all. The parser used to accept it as
    // Some(AdditionalData::default()) while validate() blessed that
    // same value, yet the builder normalised it to None and the
    // serialiser silently dropped it -- so the payload the POS
    // accepted differed from the payload it re-emitted (dynamic
    // stamp / render), and a payer app that refuses an empty
    // template would reject a QR this crate called valid. The
    // merchant-slot twin already refuses: an empty slot ("2600")
    // has no provider GUID. A tag 62 carrying only an unknown
    // sub-tag stays legitimate and round-trips.
    let s = minimal_payload();
    let without_crc = &s[..s.len() - 8];
    let forged = crc::append_crc(format!("{without_crc}6200"));
    let err = QrisPayload::parse(&forged).expect_err("empty tag 62 must refuse at parse");
    assert!(
        matches!(
            err,
            QrisError::InvalidTagValue {
                tag: TAG_ADDITIONAL_DATA,
                ..
            }
        ),
        "got {err:?}"
    );

    let forged = crc::append_crc(
        "00020101021126005204581253033605802ID5913Test Merchant6007Jakarta".to_string(),
    );
    let err = QrisPayload::parse(&forged).expect_err("empty merchant slot must refuse at parse");
    assert!(
        matches!(err, QrisError::InvalidTagValue { tag: 26, .. }),
        "got {err:?}"
    );

    let with_unknown = crc::append_crc(format!("{without_crc}62059901x"));
    let parsed = QrisPayload::parse(&with_unknown).unwrap();
    assert_eq!(
        parsed.additional_data.as_ref().map(|ad| &ad.extra),
        Some(&vec![(99, "x".to_string())])
    );
    assert_eq!(parsed.to_qris_string().unwrap(), with_unknown);

    // The emitting doors never produce "6200": a constructed
    // Some(empty) serialises exactly as the payload without tag 62,
    // and the builder normalises it to None.
    let mut constructed = QrisPayload::parse(&s).unwrap();
    constructed.additional_data = Some(AdditionalData::default());
    assert_eq!(constructed.to_qris_string().unwrap(), s);
    let rebuilt = QrisBuilder::from_payload(constructed).build().unwrap();
    assert!(rebuilt.additional_data.is_none());
    assert_eq!(rebuilt.to_qris_string().unwrap(), s);
}

#[test]
fn whitespace_only_known_fields_refuse_at_parse_like_empty_ones() {
    // Twin of the empty known-field rule: a whitespace-only value is
    // a missing value wearing a present tag -- a blank provider GUID
    // attributes the slot to no acquirer, a blank PAN/criteria/postal
    // code/label identifies nothing, and a payer app reading the
    // field as absent disagrees with this parser blessing it.
    // Merchant name/city already refuse whitespace-only; the other
    // known fields must too. Unknown tags stay opaque pass-through.
    let slot = |fields: &[(u8, &str)]| {
        let slot = tlv::encode_nested(26, fields).unwrap();
        crc::append_crc(format!(
            "000201010211{slot}5204581253033605802ID5913Test Merchant6007Jakarta"
        ))
    };
    for forged in [
        slot(&[(SUB_TAG_GUID, " "), (SUB_TAG_NMID, "ID1020001234567")]),
        slot(&[
            (SUB_TAG_GUID, "ID.CO.QRIS.WWW"),
            (0x01, "   "),
            (SUB_TAG_NMID, "ID1020001234567"),
        ]),
        slot(&[
            (SUB_TAG_GUID, "ID.CO.QRIS.WWW"),
            (SUB_TAG_NMID, "ID1020001234567"),
            (0x03, " "),
        ]),
    ] {
        let err = QrisPayload::parse(&forged).expect_err("whitespace-only slot field must refuse");
        assert!(
            matches!(err, QrisError::InvalidTagValue { tag: 26, .. }),
            "got {err:?}"
        );
    }

    let s = minimal_payload();
    let without_crc = &s[..s.len() - 8];
    let forged = crc::append_crc(format!("{without_crc}6103   "));
    let err = QrisPayload::parse(&forged).expect_err("whitespace-only postal code must refuse");
    assert!(
        matches!(
            err,
            QrisError::InvalidTagValue {
                tag: TAG_POSTAL_CODE,
                ..
            }
        ),
        "got {err:?}"
    );

    let forged = crc::append_crc(format!("{without_crc}62070103   "));
    let err = QrisPayload::parse(&forged).expect_err("whitespace-only bill number must refuse");
    assert!(
        matches!(
            err,
            QrisError::InvalidTagValue {
                tag: TAG_ADDITIONAL_DATA,
                ..
            }
        ),
        "got {err:?}"
    );

    // An unknown tag's value is opaque: whitespace there round-trips.
    let with_unknown = crc::append_crc(format!("{without_crc}9903   "));
    let parsed = QrisPayload::parse(&with_unknown).unwrap();
    assert_eq!(parsed.to_qris_string().unwrap(), with_unknown);
}

#[test]
fn serializer_refuses_money_fields_the_parser_refuses() {
    // QrisPayload fields are public (and serde-constructible), so a
    // payload can reach to_qris_string() without passing parse, the
    // builder or validate(). The serializer already mirrors the
    // parser for display-control characters and unemittable tags;
    // the money fields had no such twin, so a mutated amount of
    // "0", "-50000" or "50000.99" serialised with a valid CRC into
    // a QR the payer app reads as a charge this crate itself
    // refuses to parse. Same for an overflowing fixed fee and an
    // over-100 percentage, and for the static/dynamic amount
    // pairing. Refuse at emission, with the parser's error shapes.
    let dynamic = || {
        QrisPayload::parse(&minimal_payload())
            .unwrap()
            .into_dynamic("50000")
            .unwrap()
    };

    for bad in ["0", "-50000", "50000.99", "+50000", "18446744073709551616"] {
        let mut p = dynamic();
        p.amount = Some(bad.to_string());
        let err = p
            .to_qris_string()
            .expect_err("invalid amount must not serialise");
        assert!(
            matches!(err, QrisError::InvalidAmount(ref a) if a == bad),
            "{bad:?} got {err:?}"
        );
    }

    // Static payload carrying an amount, and dynamic carrying none.
    let mut p = QrisPayload::parse(&minimal_payload()).unwrap();
    p.amount = Some("50000".to_string());
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::InvalidTagValue {
            tag: TAG_AMOUNT,
            ..
        })
    ));
    let mut p = dynamic();
    p.amount = None;
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::MissingTag(TAG_AMOUNT))
    ));

    // Fixed fee past u64::MAX and percentage past 100.
    let mut p = dynamic();
    p.tip = Some(Tip::Fixed {
        amount: "18446744073709551616".to_string(),
    });
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::InvalidAmount(_))
    ));
    let mut p = dynamic();
    p.tip = Some(Tip::Percentage {
        percent: "100.0001".to_string(),
    });
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::InvalidAmount(_))
    ));

    // The legitimate shapes still serialise and re-parse: dynamic
    // amount, fixed fee, percentage fee, prompted tip, static.
    for tip in [
        None,
        Some(Tip::Prompted),
        Some(Tip::Fixed {
            amount: "1000".to_string(),
        }),
        Some(Tip::Percentage {
            percent: "2.5".to_string(),
        }),
    ] {
        let mut p = dynamic();
        p.tip = tip;
        let raw = p.to_qris_string().unwrap();
        QrisPayload::parse(&raw).unwrap();
    }
    QrisPayload::parse(&minimal_payload()).unwrap();
}

#[test]
fn externally_checksummed_payload_parses() {
    // The trailing 7557 was computed with an independent bit-by-bit
    // CRC-16/CCITT-FALSE reference, not by this crate: a payload
    // minted by another producer (or a printed sticker) must parse
    // here. A wrong CRC init/table would still round-trip through
    // our own builder while refusing this.
    let raw = "00020101021126370014ID.CO.QRIS.WWW0215ID10200012345675204581253033605802ID5913Test Merchant6007Jakarta63047557";
    assert!(QrisPayload::is_valid_crc(raw));
    let p = QrisPayload::parse(raw).unwrap();
    assert_eq!(p.nmid(), "ID1020001234567");
    assert!(p.is_static());
    assert_eq!(p.to_qris_string().unwrap(), raw);
}

#[test]
fn payload_at_exactly_the_size_cap_parses() {
    // The cap refuses payloads OVER 4096 bytes; exactly 4096 is the
    // last legitimate size. Pad a valid payload with distinct
    // unknown tags to land on the boundary byte-for-byte.
    let mut partial = minimal_partial();
    let mut remaining = MAX_QRIS_PAYLOAD_BYTES - 8 - partial.len();
    for tag in (2..=25u8).chain(64..=99) {
        if remaining == 0 {
            break;
        }
        let vlen = if remaining <= 103 {
            remaining - 4
        } else if remaining - 103 < 4 {
            99 - (4 - (remaining - 103))
        } else {
            99
        };
        partial.push_str(&format!("{tag:02}{vlen:02}{}", "A".repeat(vlen)));
        remaining -= vlen + 4;
    }
    assert_eq!(remaining, 0, "padding must land exactly on the cap");
    let forged = reforge(&partial);
    assert_eq!(forged.len(), MAX_QRIS_PAYLOAD_BYTES);
    assert!(QrisPayload::is_valid_crc(&forged));
    let p = QrisPayload::parse(&forged).unwrap();
    assert_eq!(p.nmid(), "ID1020001234567");
}

#[test]
fn overlong_mcc_and_currency_are_refused_at_parse() {
    // MCC is exactly four digits and currency exactly three: a
    // five-digit MCC or four-digit currency ("3600" is not IDR
    // 360) is a different merchant category / currency than the
    // payer app reads, so parse refuses rather than truncating or
    // accepting the longer code.
    let partial = minimal_partial();
    for (forged_partial, tag) in [
        (partial.replace("52045812", "520558121"), TAG_MCC),
        (partial.replace("5303360", "53043600"), TAG_CURRENCY),
    ] {
        assert_ne!(forged_partial, partial, "fixture must actually change");
        let err = QrisPayload::parse(&reforge(&forged_partial))
            .expect_err("overlong coded field must refuse");
        assert!(
            matches!(err, QrisError::InvalidTagValue { tag: t, .. } if t == tag),
            "tag {tag}: got {err:?}"
        );
    }
}

#[test]
fn display_control_in_slot_51_is_attributed_to_the_sub_tag() {
    // Slot 51 (the national aggregator slot) is a container like
    // 26-50: the nested parse attributes a display-control refusal
    // to the sub-tag carrying it (here the GUID, sub-tag 00), not
    // to the outer slot tag.
    let inner = "0017ID.CO.QRIS.WWW\u{200b}0215ID1020001234567";
    let slot = format!("51{:02}{inner}", inner.len());
    let partial = format!("000201010211{slot}5204581253033605802ID5913Test Merchant6007Jakarta");
    let err = QrisPayload::parse(&reforge(&partial))
        .expect_err("display-control GUID in slot 51 must refuse");
    assert!(
        matches!(err, QrisError::InvalidTagValue { tag: 0, .. }),
        "got {err:?}"
    );
}

#[test]
fn serializer_refuses_duplicate_and_known_tag_smuggling_like_the_parser() {
    // Twin of the money-field serializer rule above, for tag
    // identity: parse, validate() and the builder all refuse a
    // known tag smuggled through an `extra` vec, a duplicated
    // merchant slot, and a known nested sub-tag in an `extra` vec,
    // because the emitted wire carries the typed field twice -- a
    // second amount (54) or NMID (slot sub-tag 02) a payer app may
    // honour first- or last-wins, settling a different amount to a
    // different merchant than this crate reads. The serializer was
    // the one door without the twin: public/serde-constructed
    // payloads minted CRC-valid duplicates this crate itself
    // refuses to parse back.
    let dynamic = || {
        QrisPayload::parse(&minimal_payload())
            .unwrap()
            .into_dynamic("50000")
            .unwrap()
    };

    // A second amount through `extra`, and every other known
    // top-level tag class (00/01 head, 26-51 slots, 52-62 typed
    // fields, 63 CRC).
    let mut p = dynamic();
    p.extra.push((TAG_AMOUNT, "1".to_string()));
    assert!(
        matches!(p.to_qris_string(), Err(QrisError::DuplicateTag(TAG_AMOUNT))),
        "extra amount tag must not serialise"
    );
    for tag in [0u8, 1, 26, 51, 52, 62, 63] {
        let mut p = QrisPayload::parse(&minimal_payload()).unwrap();
        p.extra.push((tag, "x".to_string()));
        assert!(
            matches!(p.to_qris_string(), Err(QrisError::DuplicateTag(t)) if t == tag),
            "extra known tag {tag:02} must not serialise"
        );
    }
    // A repeated unknown tag is refused by the parser too.
    let mut p = QrisPayload::parse(&minimal_payload()).unwrap();
    p.extra.push((64, "a".to_string()));
    p.extra.push((64, "b".to_string()));
    assert!(
        matches!(p.to_qris_string(), Err(QrisError::DuplicateTag(64))),
        "duplicate unknown extra tag must not serialise"
    );

    // Duplicated merchant slot tag, and slot tags outside 26-51
    // (25 is an unknown top-level tag, 52 is the MCC: either way
    // the slot would not re-parse as a merchant account).
    let mut p = QrisPayload::parse(&minimal_payload()).unwrap();
    let dup = p.merchant_accounts[0].clone();
    p.merchant_accounts.push(dup);
    assert!(
        matches!(p.to_qris_string(), Err(QrisError::DuplicateTag(26))),
        "duplicate merchant slot must not serialise"
    );
    for tag in [25u8, 52] {
        let mut p = QrisPayload::parse(&minimal_payload()).unwrap();
        p.merchant_accounts[0].tag = tag;
        assert!(
            matches!(
                p.to_qris_string(),
                Err(QrisError::InvalidTagValue { tag: t, .. }) if t == tag
            ),
            "slot tag {tag} outside 26-51 must not serialise"
        );
    }

    // Known nested sub-tags through the extra vecs: a second NMID
    // in a slot, a second reference label in tag 62.
    for sub in [0u8, 1, 2, 3] {
        let mut p = QrisPayload::parse(&minimal_payload()).unwrap();
        p.merchant_accounts[0]
            .extra_sub_tags
            .push((sub, "ID1029999999999".to_string()));
        assert!(
            matches!(p.to_qris_string(), Err(QrisError::DuplicateTag(t)) if t == sub),
            "known slot sub-tag {sub:02} in extra_sub_tags must not serialise"
        );
    }
    for sub in SUB_TAG_BILL_NUMBER..=SUB_TAG_PURPOSE {
        let mut p = QrisPayload::parse(&minimal_payload()).unwrap();
        p.additional_data = Some(AdditionalData {
            reference_label: Some("REF-1".to_string()),
            extra: vec![(sub, "smuggled".to_string())],
            ..AdditionalData::default()
        });
        assert!(
            matches!(p.to_qris_string(), Err(QrisError::DuplicateTag(t)) if t == sub),
            "known additional-data sub-tag {sub:02} in extra must not serialise"
        );
    }

    // Legitimate shapes still serialise and re-parse: distinct
    // unknown top-level tags, a distinct second slot, and repeated
    // unknown nested sub-tags (the nested parser preserves those
    // verbatim, so the serializer must not refuse them either).
    let mut p = dynamic();
    p.extra.push((64, "top-ext".to_string()));
    p.extra.push((65, "other".to_string()));
    let mut second = p.merchant_accounts[0].clone();
    second.tag = 51;
    p.merchant_accounts.push(second);
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((9, "slot-extra".to_string()));
    p.merchant_accounts[0]
        .extra_sub_tags
        .push((9, "slot-extra-2".to_string()));
    p.additional_data = Some(AdditionalData {
        terminal_label: Some("T-001".to_string()),
        extra: vec![(9, "ad-extra".to_string()), (9, "ad-extra-2".to_string())],
        ..AdditionalData::default()
    });
    let raw = p.to_qris_string().unwrap();
    let reparsed = QrisPayload::parse(&raw).unwrap();
    assert_eq!(reparsed.extra, p.extra);
    assert_eq!(reparsed.merchant_accounts.len(), 2);
    assert_eq!(
        reparsed.merchant_accounts[0].extra_sub_tags,
        p.merchant_accounts[0].extra_sub_tags
    );
    assert_eq!(
        reparsed.additional_data.as_ref().map(|ad| &ad.extra),
        p.additional_data.as_ref().map(|ad| &ad.extra)
    );
}

#[test]
fn serializer_refuses_typed_fields_the_parser_refuses() {
    // Twin of the money-field and tag-identity serializer rules,
    // for the remaining typed fields: fields are public (and
    // serde-constructible), so a payload can reach to_qris_string()
    // without passing parse, the builder or validate(). Those
    // doors refuse a malformed currency/MCC/country, an overlong
    // or blank merchant name/city/postal code, a missing or
    // malformed NMID, a blank provider GUID/PAN/criteria, and a
    // blank additional-data label; the serializer emitted all of
    // them with a valid CRC -- a QR denominated in a currency this
    // crate will not parse back, settling to an NMID no acquirer
    // can route, under a merchant name the payer app truncates or
    // reads as absent. Refuse at emission, validate()'s shapes.
    let base = || QrisPayload::parse(&minimal_payload()).unwrap();

    // No merchant account at all, and a malformed NMID in a
    // second slot (not just the primary).
    let mut p = base();
    p.merchant_accounts.clear();
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::NoMerchantAccount)
    ));
    let mut p = base();
    p.merchant_accounts[0].nmid = String::default();
    assert!(matches!(p.to_qris_string(), Err(QrisError::MissingNmid)));
    let mut p = base();
    let mut second = p.merchant_accounts[0].clone();
    second.tag = 51;
    second.nmid = "ID1020ABC123".to_string();
    p.merchant_accounts.push(second);
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::InvalidNmid(ref n)) if n == "ID1020ABC123"
    ));

    // Blank provider GUID, PAN and criteria identify no acquirer
    // or account.
    let mut p = base();
    p.merchant_accounts[0].guid = " ".to_string();
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::InvalidTagValue { tag: 26, .. })
    ));
    for blank in ["", "  "] {
        let mut p = base();
        p.merchant_accounts[0].merchant_pan = Some(blank.to_string());
        assert!(matches!(
            p.to_qris_string(),
            Err(QrisError::InvalidTagValue { tag: 26, .. })
        ));
        let mut p = base();
        p.merchant_accounts[0].criteria = Some(blank.to_string());
        assert!(matches!(
            p.to_qris_string(),
            Err(QrisError::InvalidTagValue { tag: 26, .. })
        ));
    }

    // Mandatory typed fields: empty is missing, malformed is
    // invalid, each under its own tag.
    let mut p = base();
    p.merchant_category_code = "581A".to_string();
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::InvalidTagValue { tag: TAG_MCC, .. })
    ));
    let mut p = base();
    p.merchant_category_code = String::default();
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::MissingTag(TAG_MCC))
    ));
    for bad in ["ABC", "36", "3600"] {
        let mut p = base();
        p.currency = bad.to_string();
        assert!(
            matches!(
                p.to_qris_string(),
                Err(QrisError::InvalidTagValue {
                    tag: TAG_CURRENCY,
                    ..
                })
            ),
            "currency {bad:?} must not serialise"
        );
    }
    let mut p = base();
    p.currency = String::default();
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::MissingTag(TAG_CURRENCY))
    ));
    for bad in ["id", "IDN", "I1"] {
        let mut p = base();
        p.country_code = bad.to_string();
        assert!(
            matches!(
                p.to_qris_string(),
                Err(QrisError::InvalidTagValue {
                    tag: TAG_COUNTRY,
                    ..
                })
            ),
            "country {bad:?} must not serialise"
        );
    }
    let mut p = base();
    p.country_code = String::default();
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::MissingTag(TAG_COUNTRY))
    ));
    for bad in ["A".repeat(26), "   ".to_string()] {
        let mut p = base();
        p.merchant_name = bad;
        assert!(matches!(
            p.to_qris_string(),
            Err(QrisError::InvalidTagValue {
                tag: TAG_MERCHANT_NAME,
                ..
            })
        ));
    }
    let mut p = base();
    p.merchant_name = String::default();
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::MissingTag(TAG_MERCHANT_NAME))
    ));
    for bad in ["B".repeat(16), " ".to_string()] {
        let mut p = base();
        p.merchant_city = bad;
        assert!(matches!(
            p.to_qris_string(),
            Err(QrisError::InvalidTagValue {
                tag: TAG_MERCHANT_CITY,
                ..
            })
        ));
    }
    let mut p = base();
    p.merchant_city = String::default();
    assert!(matches!(
        p.to_qris_string(),
        Err(QrisError::MissingTag(TAG_MERCHANT_CITY))
    ));
    for bad in ["12345678901", "   "] {
        let mut p = base();
        p.postal_code = Some(bad.to_string());
        assert!(matches!(
            p.to_qris_string(),
            Err(QrisError::InvalidTagValue {
                tag: TAG_POSTAL_CODE,
                ..
            })
        ));
    }

    // Every known additional-data label blank is a missing value
    // wearing a present sub-tag.
    for idx in 0..8 {
        let mut p = base();
        let mut ad = AdditionalData::default();
        match idx {
            0 => ad.bill_number = Some(" ".to_string()),
            1 => ad.mobile_number = Some(" ".to_string()),
            2 => ad.store_label = Some(" ".to_string()),
            3 => ad.loyalty_number = Some(" ".to_string()),
            4 => ad.reference_label = Some(" ".to_string()),
            5 => ad.customer_label = Some(" ".to_string()),
            6 => ad.terminal_label = Some(" ".to_string()),
            _ => ad.purpose = Some(" ".to_string()),
        }
        p.additional_data = Some(ad);
        assert!(
            matches!(
                p.to_qris_string(),
                Err(QrisError::InvalidTagValue {
                    tag: TAG_ADDITIONAL_DATA,
                    ..
                })
            ),
            "blank additional-data label {idx} must not serialise"
        );
    }

    // Legitimate boundaries still serialise and re-parse, and the
    // deliberate empty-template normalisation is preserved: a
    // constructed Some(empty) additional data drops tag 62 rather
    // than refusing, exactly as the builder normalises it to None.
    let mut p = base();
    p.merchant_name = "A".repeat(25);
    p.merchant_city = "B".repeat(15);
    p.postal_code = Some("1234567890".to_string());
    p.merchant_accounts[0].merchant_pan = Some("936001140000088872".to_string());
    p.merchant_accounts[0].criteria = Some("UKE".to_string());
    p.additional_data = Some(AdditionalData {
        reference_label: Some("REF-1".to_string()),
        ..AdditionalData::default()
    });
    let raw = p.to_qris_string().unwrap();
    QrisPayload::parse(&raw).unwrap();

    let mut p = base();
    p.additional_data = Some(AdditionalData::default());
    assert_eq!(p.to_qris_string().unwrap(), minimal_payload());
}

#[test]
fn serializer_and_into_dynamic_refuse_payload_over_total_size_cap_like_the_parser() {
    // Twin of the parser total-size cap: parse refuses a wire string
    // over 4096 bytes, but a constructed payload carrying many
    // distinct unknown extras used to serialise past the cap into a
    // CRC-valid QR this crate itself refuses to parse back (and no
    // QR symbol can hold). validate() blessed it too. Every
    // construction door must refuse the same total the parser does,
    // while exactly 4096 bytes stays legitimate.
    let mut partial = minimal_partial();
    let mut remaining = MAX_QRIS_PAYLOAD_BYTES - 8 - partial.len();
    for tag in (2..=25u8).chain(64..=99) {
        if remaining == 0 {
            break;
        }
        let vlen = if remaining <= 103 {
            remaining - 4
        } else if remaining - 103 < 4 {
            99 - (4 - (remaining - 103))
        } else {
            99
        };
        partial.push_str(&format!("{tag:02}{vlen:02}{}", "A".repeat(vlen)));
        remaining -= vlen + 4;
    }
    assert_eq!(remaining, 0, "padding must land exactly on the cap");
    let at_cap = QrisPayload::parse(&reforge(&partial)).unwrap();
    assert!(at_cap.validate().is_ok(), "exactly 4096 bytes validates");
    assert_eq!(
        at_cap.to_qris_string().unwrap().len(),
        MAX_QRIS_PAYLOAD_BYTES,
        "exactly 4096 bytes serialises"
    );

    // One byte past the cap refuses at both doors with the exact
    // would-be wire length.
    let mut over = at_cap.clone();
    over.extra
        .iter_mut()
        .find(|(_, v)| v.len() < 99)
        .expect("boundary fixture has a short extra value")
        .1
        .push('A');
    assert!(
        matches!(
            over.to_qris_string(),
            Err(QrisError::TooLong {
                max: 4096,
                got: 4097
            })
        ),
        "serializer one byte over the cap must refuse"
    );
    assert!(
        matches!(
            over.validate(),
            Err(QrisError::TooLong {
                max: 4096,
                got: 4097
            })
        ),
        "validate one byte over the cap must refuse"
    );

    // Stamping an amount onto an at-cap static payload adds the
    // 9-byte tag-54 field and must refuse instead of minting a
    // dynamic payload that no longer re-parses.
    assert!(
        matches!(
            at_cap.into_dynamic("50000"),
            Err(QrisError::TooLong {
                max: 4096,
                got: 4105
            })
        ),
        "into_dynamic past the cap must refuse"
    );

    // The register shape: many distinct unknown extras at the
    // 99-byte field ceiling, each individually legitimate.
    let mut p = QrisPayload::parse(&minimal_payload()).unwrap();
    for tag in (2..=25u8).chain(64..=99) {
        p.extra.push((tag, "A".repeat(99)));
    }
    let expected = minimal_payload().len() + 60 * 103;
    assert!(expected > MAX_QRIS_PAYLOAD_BYTES);
    assert!(
        matches!(
            p.to_qris_string(),
            Err(QrisError::TooLong { max: 4096, got }) if got == expected
        ),
        "serializer oversize extras must refuse"
    );
    assert!(
        matches!(
            p.validate(),
            Err(QrisError::TooLong { max: 4096, got }) if got == expected
        ),
        "validate oversize extras must refuse"
    );
}
