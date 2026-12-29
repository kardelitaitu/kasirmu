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
        ..Default::default()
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
        let wire = p.to_qris_string().unwrap();
        assert!(
            matches!(QrisPayload::parse(&wire), Err(QrisError::InvalidAmount(_))),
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
