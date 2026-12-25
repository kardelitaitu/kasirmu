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
