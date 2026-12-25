//! Unit tests for `nmid`.
//!
//! Moved out of `nmid.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `nmid.rs` with:
//!   `#[cfg(test)] #[path = "nmid_tests.rs"] mod tests;`

use super::*;

#[test]
fn parse_valid_nmid() {
    let info = NmidInfo::parse("ID1020001234567").unwrap();
    assert_eq!(info.country_code, "ID");
    assert_eq!(info.acquirer_code, "1020");
    assert_eq!(info.merchant_number, "001234567");
    assert_eq!(info.raw, "ID1020001234567");
}

#[test]
fn reject_short_nmid() {
    assert!(NmidInfo::parse("ID102").is_err());
}

#[test]
fn reject_non_id_prefix() {
    assert!(NmidInfo::parse("MY1020001234567").is_err());
}

#[test]
fn reject_non_digit_acquirer() {
    assert!(NmidInfo::parse("IDABCD001234567").is_err());
}

#[test]
fn same_acquirer_check() {
    let a = NmidInfo::parse("ID1020001234567").unwrap();
    let b = NmidInfo::parse("ID1020009876543").unwrap();
    let c = NmidInfo::parse("ID9999001234567").unwrap();
    assert!(a.same_acquirer(&b));
    assert!(!a.same_acquirer(&c));
}

#[test]
fn reject_multibyte_and_non_digit_merchant_number_without_panicking() {
    // Byte-slicing [..2]/[2..6] panicked when a multibyte character
    // straddled those boundaries, and the merchant span accepted any
    // characters despite the documented digits-only format. Every
    // malformed NMID must be InvalidNmid, never a panic or a parse.
    let malformed = [
        "\u{2019}ID1020001234567", // multibyte leading, straddles [..2]
        "I\u{2019}1020001234567",  // multibyte in country span
        "ID102\u{2019}001234567",  // multibyte straddles acquirer end [2..6]
        "ID\u{2019}020001234567",  // multibyte inside acquirer span
        "ID1020\u{2019}1234567",   // multibyte in merchant span
        "ID102000123456\u{2019}",  // multibyte trailing
        "ID1020ABC123",            // merchant number must be digits
        "ID10200012 345",          // embedded space
        "ID10200012-345",          // embedded punctuation
        "id1020001234567",         // country prefix is case-sensitive
        "ID1020",                  // no merchant number
        "",                        // empty
    ];
    for input in malformed {
        assert!(
            matches!(
                NmidInfo::parse(input),
                Err(QrisError::InvalidNmid(ref v)) if v == input
            ),
            "expected InvalidNmid for {input:?}, got {:?}",
            NmidInfo::parse(input)
        );
    }
    // The valid form still parses, including a minimal merchant number.
    assert_eq!(NmidInfo::parse("ID10201").unwrap().merchant_number, "1");
}
