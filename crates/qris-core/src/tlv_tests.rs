//! Unit tests for `tlv`.
//!
//! Moved out of `tlv.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `tlv.rs` with:
//!   `#[cfg(test)] #[path = "tlv_tests.rs"] mod tests;`

use super::*;

#[test]
fn round_trip_simple() {
    let encoded = encode_field(0, "01").unwrap();
    assert_eq!(encoded, "000201");
    let tlvs = parse_tlvs(&encoded).unwrap();
    assert_eq!(tlvs.len(), 1);
    assert_eq!(tlvs[0].tag, 0);
    assert_eq!(tlvs[0].value, "01");
}

#[test]
fn round_trip_multiple() {
    let mut s = encode_field(0, "01").unwrap();
    s.push_str(&encode_field(1, "11").unwrap());
    let tlvs = parse_tlvs(&s).unwrap();
    assert_eq!(tlvs.len(), 2);
    assert_eq!(tlvs[1].tag, 1);
    assert_eq!(tlvs[1].value, "11");
}

#[test]
fn nested_round_trip() {
    let nested = encode_nested(26, &[(0, "ID.CO.QRIS.WWW"), (2, "ID1020001234567")]).unwrap();
    let outer = parse_tlvs(&nested).unwrap();
    assert_eq!(outer.len(), 1);
    assert_eq!(outer[0].tag, 26);

    let inner = parse_nested(&outer[0].value).unwrap();
    assert_eq!(inner[0].tag, 0);
    assert_eq!(inner[0].value, "ID.CO.QRIS.WWW");
    assert_eq!(inner[1].tag, 2);
    assert_eq!(inner[1].value, "ID1020001234567");
}

#[test]
fn tag_over_99_is_refused_not_emitted_as_three_digits() {
    // The wire tag is exactly two decimal digits. A constructed payload can
    // carry an out-of-range tag in its public `extra` vec; encoding it used
    // to emit a three-digit tag ("10002.."), shifting every following field
    // so a payer app reads a different payload than the one serialised.
    for tag in [100u8, 255] {
        let err = encode_field(tag, "XY").expect_err("tag over 99 must refuse");
        assert!(
            matches!(err, QrisError::InvalidTagValue { tag: t, .. } if t == tag),
            "tag {tag}: got {err:?}"
        );
    }
    // The boundary itself still encodes.
    assert_eq!(encode_field(99, "XY").unwrap(), "9902XY");
}

#[test]
fn garbled_tlv_refuses_instead_of_guessing() {
    // Truncated trailing fragment: fewer than tag+length bytes remain.
    let err = parse_tlvs("0002015").expect_err("truncated TLV must refuse");
    assert!(
        matches!(err, QrisError::TooShort { needed: 10, got: 7 }),
        "got {err:?}"
    );
    // Non-digit tag field.
    let err = parse_tlvs("AB02XY").expect_err("non-digit tag must refuse");
    assert!(
        matches!(err, QrisError::BadLength { tag: 0, .. }),
        "got {err:?}"
    );
    // Non-digit length field.
    let err = parse_tlvs("59ABXY").expect_err("non-digit length must refuse");
    assert!(
        matches!(err, QrisError::BadLength { tag: 59, .. }),
        "got {err:?}"
    );
    // Declared length overruns the remaining payload.
    let err = parse_tlvs("5999short").expect_err("overrun length must refuse");
    assert!(
        matches!(err, QrisError::BadLength { tag: 59, .. }),
        "got {err:?}"
    );
    // Declared byte length lands mid-codepoint: refuse, never panic or
    // lossy-decode a merchant name into different text.
    let err = parse_tlvs("5901\u{e9}").expect_err("mid-codepoint length must refuse");
    assert!(
        matches!(err, QrisError::BadLength { tag: 59, .. }),
        "got {err:?}"
    );
}

#[test]
fn length_one_past_remaining_refuses_and_exact_fit_parses() {
    // The boundary the overrun guard exists for: a declared length
    // exactly one byte past what remains. A far-overrun length (99
    // over "short") refuses under almost any guard, but weakening
    // `pos + len > total` by one lets this case through to the value
    // slice, which panics on untrusted payload text instead of
    // refusing it. Pin both sides of the boundary, top-level and
    // nested, plus the encoder's own 99-byte ceiling.
    let err = parse_tlvs("5906short").expect_err("one past remaining must refuse");
    assert!(
        matches!(err, QrisError::BadLength { tag: 59, .. }),
        "got {err:?}"
    );
    let err = parse_nested("0106short").expect_err("nested one past remaining must refuse");
    assert!(
        matches!(err, QrisError::BadLength { tag: 1, .. }),
        "got {err:?}"
    );
    let tlvs = parse_tlvs("5905short").unwrap();
    assert_eq!(tlvs[0].value, "short");

    let at_ceiling = "x".repeat(99);
    assert_eq!(encode_field(59, &at_ceiling).unwrap().len(), 103);
    let err = encode_field(59, &"x".repeat(100)).expect_err("100 bytes must refuse");
    assert!(
        matches!(err, QrisError::FieldTooLong { tag: 59, len: 100 }),
        "got {err:?}"
    );
}

#[test]
fn half_non_digit_tag_or_length_refuses_instead_of_wrapping_into_a_value() {
    // One digit plus one letter: "5A" as a tag would wrap to tag 67
    // (the CRC tag) and "0A" as a length to 17 under a guard that
    // only refuses when BOTH characters are non-digits, so a forged
    // payload could smuggle fields past this parser that every
    // payer app reads differently or refuses. Each position must
    // refuse on its own, top-level and nested.
    for (input, tag) in [("5A02XY", 0), ("A502XY", 0), ("59A0XY", 59)] {
        let err = parse_tlvs(input).expect_err("half-non-digit field must refuse");
        assert!(
            matches!(err, QrisError::BadLength { tag: t, .. } if t == tag),
            "{input}: got {err:?}"
        );
    }
    // Length "0A" with 17 value bytes present: the wrapped length
    // would fit exactly, so only the digit guard refuses this.
    let forged = format!("590A{}", "X".repeat(17));
    let err = parse_tlvs(&forged).expect_err("letter in length must refuse");
    assert!(
        matches!(err, QrisError::BadLength { tag: 59, .. }),
        "got {err:?}"
    );
    let forged_nested = format!("010A{}", "X".repeat(17));
    let err = parse_nested(&forged_nested).expect_err("nested letter in length must refuse");
    assert!(
        matches!(err, QrisError::BadLength { tag: 1, .. }),
        "got {err:?}"
    );
}
