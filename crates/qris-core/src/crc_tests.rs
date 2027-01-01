//! Unit tests for `crc`.
//!
//! Moved out of `crc.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `crc.rs` with:
//!   `#[cfg(test)] #[path = "crc_tests.rs"] mod tests;`

use super::*;

#[test]
fn known_crc_vector() {
    // Known-answer vectors computed independently of this crate
    // (CRC-16/CCITT-FALSE: poly 0x1021, init 0xFFFF, no reflection,
    // no final XOR). Round-trip-only checks cannot catch a wrong
    // init value or table entry: builder and verifier would agree
    // with each other while every payer app disagrees with both,
    // so stickers we mint would not scan and real stickers would
    // not parse. "123456789" is the standard check string for this
    // CRC variant; its check value is 0x29B1.
    assert_eq!(crc16_ccitt("123456789"), 0x29B1);
    // EMVCo-shaped partial (including the "6304" prefix the CRC
    // covers); 3AA2 was derived with a bit-by-bit reference
    // implementation, not from this crate's table.
    let partial = "00020101021126570011ID.CO.QRIS.WWW011893600911000393401150000000000000000520459995303360540650000550256035005802ID5920Warung Sayur Bu Sugeng6010Kab. Demak6304";
    assert_eq!(crc16_ccitt(partial), 0x3AA2);
    assert_eq!(compute(partial), "3AA2");
    assert!(verify(&format!("{partial}3AA2")).is_ok());
    assert!(verify(&format!("{partial}3AA3")).is_err());
}

#[test]
fn verify_refuses_payloads_shorter_than_the_crc_field_as_too_short() {
    // Seven bytes cannot hold "6304" plus four hex digits. The
    // refusal must be TooShort (the length fact), not a missing-tag
    // or mismatch guess about bytes that are not there.
    for short in ["", "6304", "6304ABC"] {
        let err = verify(short).expect_err("shorter than the CRC field must refuse");
        assert!(
            matches!(
                err,
                crate::error::QrisError::TooShort { needed: 8, got } if got == short.len()
            ),
            "{short:?}: got {err:?}"
        );
    }
}

#[test]
fn crc_mismatch_detected() {
    let full = append_crc("000201010211".to_string());
    let mut corrupted = full.clone();
    // flip one character in the CRC
    let last = corrupted.pop().unwrap();
    let replacement = if last == 'F' { '0' } else { 'F' };
    corrupted.push(replacement);
    assert!(verify(&corrupted).is_err());
}
