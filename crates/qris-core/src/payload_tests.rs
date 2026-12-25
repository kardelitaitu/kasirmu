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
