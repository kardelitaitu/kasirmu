//! Unit tests for `contact`.
//!
//! Moved out of `contact.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `contact.rs` with:
//!   `#[cfg(test)] #[path = "contact_tests.rs"] mod tests;`

use super::*;

// ── Email ────────────────────────────────────────────────────

#[test]
fn email_valid_simple() {
    let e = Email::new("alice@example.com").unwrap();
    assert_eq!(e.as_str(), "alice@example.com");
}

#[test]
fn email_with_subdomain() {
    let e = Email::new("alice@mail.example.co.uk").unwrap();
    assert_eq!(e.as_str(), "alice@mail.example.co.uk");
}

#[test]
fn email_with_plus_tag() {
    let e = Email::new("alice+tag@example.com").unwrap();
    assert_eq!(e.as_str(), "alice+tag@example.com");
}

#[test]
fn email_with_digits() {
    let e = Email::new("user123@example.com").unwrap();
    assert_eq!(e.as_str(), "user123@example.com");
}

#[test]
fn email_trims_whitespace() {
    let e = Email::new("  bob@example.com  ").unwrap();
    assert_eq!(e.as_str(), "bob@example.com");
}

#[test]
fn email_rejects_empty() {
    let err = Email::new("").unwrap_err();
    assert_eq!(err.field, "email");
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn email_rejects_no_at() {
    let err = Email::new("notanemail").unwrap_err();
    assert!(err.message.contains("must contain exactly one '@'"));
}

#[test]
fn email_rejects_multiple_at() {
    let err = Email::new("a@b@c.com").unwrap_err();
    assert!(err.message.contains("must contain exactly one '@'"));
}

#[test]
fn email_rejects_empty_local() {
    let err = Email::new("@example.com").unwrap_err();
    assert!(err.message.contains("non-empty local part"));
}

#[test]
fn email_rejects_empty_domain() {
    let err = Email::new("user@").unwrap_err();
    assert!(err.message.contains("non-empty domain"));
}

#[test]
fn email_rejects_domain_without_dot() {
    let err = Email::new("user@localhost").unwrap_err();
    assert!(err.message.contains("must contain at least one '.'"));
}

#[test]
fn email_rejects_domain_leading_dot() {
    let err = Email::new("user@.example.com").unwrap_err();
    assert!(err.message.contains("must not start or end with a '.'"));
}

#[test]
fn email_rejects_domain_trailing_dot() {
    let err = Email::new("user@example.com.").unwrap_err();
    assert!(err.message.contains("must not start or end with a '.'"));
}

#[test]
fn email_from_str() {
    let e: Email = "carol@example.com".parse().unwrap();
    assert_eq!(e.to_string(), "carol@example.com");
}

#[test]
fn email_serde_roundtrip() {
    let e = Email::new("dave@example.com").unwrap();
    let json = serde_json::to_string(&e).unwrap();
    assert_eq!(json, "\"dave@example.com\"");
    let back: Email = serde_json::from_str(&json).unwrap();
    assert_eq!(back, e);
}

#[test]
fn email_serde_rejects_invalid() {
    // The Deserialize impl MUST validate, not just wrap the inner string.
    let result: Result<Email, _> = serde_json::from_str("\"not-an-email\"");
    assert!(
        result.is_err(),
        "invalid email should be rejected during deserialization"
    );
}

#[test]
fn email_serde_rejects_empty() {
    let result: Result<Email, _> = serde_json::from_str("\"\"");
    assert!(
        result.is_err(),
        "empty string should be rejected during deserialization"
    );
}

#[test]
fn email_error_implements_std_error() {
    let err = Email::new("").unwrap_err();
    let _: &dyn std::error::Error = &err;
}

// ── Phone ────────────────────────────────────────────────────

#[test]
fn phone_valid_us() {
    let p = Phone::new("+1-555-0102").unwrap();
    assert_eq!(p.as_str(), "+1-555-0102");
}

#[test]
fn phone_valid_indonesian() {
    let p = Phone::new("+6281234567890").unwrap();
    assert_eq!(p.as_str(), "+6281234567890");
}

#[test]
fn phone_valid_local() {
    let p = Phone::new("0812-3456-7890").unwrap();
    assert_eq!(p.as_str(), "0812-3456-7890");
}

#[test]
fn phone_with_spaces() {
    let p = Phone::new("+44 20 7946 0958").unwrap();
    assert_eq!(p.as_str(), "+44 20 7946 0958");
}

#[test]
fn phone_with_parentheses() {
    let p = Phone::new("(555) 123-4567").unwrap();
    assert_eq!(p.as_str(), "(555) 123-4567");
}

#[test]
fn phone_trims_whitespace() {
    let p = Phone::new("  +1-555-0102  ").unwrap();
    assert_eq!(p.as_str(), "+1-555-0102");
}

#[test]
fn phone_rejects_empty() {
    let err = Phone::new("").unwrap_err();
    assert_eq!(err.field, "phone");
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn phone_rejects_no_digits() {
    let err = Phone::new("abc-def-ghij").unwrap_err();
    assert!(err.message.contains("at least one digit"));
}

#[test]
fn phone_rejects_whitespace_only() {
    let err = Phone::new("   ").unwrap_err();
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn phone_from_str() {
    let p: Phone = "+1-555-0199".parse().unwrap();
    assert_eq!(p.to_string(), "+1-555-0199");
}

#[test]
fn phone_serde_roundtrip() {
    let p = Phone::new("+6281234567890").unwrap();
    let json = serde_json::to_string(&p).unwrap();
    assert_eq!(json, "\"+6281234567890\"");
    let back: Phone = serde_json::from_str(&json).unwrap();
    assert_eq!(back, p);
}

#[test]
fn phone_serde_rejects_no_digits() {
    // The Deserialize impl MUST validate, not just wrap the inner string.
    let result: Result<Phone, _> = serde_json::from_str("\"abc-def-ghij\"");
    assert!(
        result.is_err(),
        "phone with no digits should be rejected during deserialization"
    );
}

#[test]
fn phone_serde_rejects_empty() {
    let result: Result<Phone, _> = serde_json::from_str("\"\"");
    assert!(
        result.is_err(),
        "empty string should be rejected during deserialization"
    );
}

#[test]
fn phone_error_implements_std_error() {
    let err = Phone::new("").unwrap_err();
    let _: &dyn std::error::Error = &err;
}

// ── Coverage-floor repair (2026-12-25): local-part dot edges ──

#[test]
fn email_rejects_local_part_leading_or_trailing_dot() {
    // The domain dot edges were already refused; the local part's were
    // not exercised. `.alice@` and `alice.@` are not deliverable
    // addresses and must fail with the local-part message, not pass as
    // merely unusual.
    for address in [".alice@example.com", "alice.@example.com"] {
        let err = Email::new(address).unwrap_err();
        assert_eq!(err.field, "email", "{address}");
        assert!(
            err.message
                .contains("local part must not start or end with a '.'"),
            "{address}: got {}",
            err.message
        );
    }

    // An interior dot is the ordinary first.last form and stays valid.
    let ok = Email::new("alice.smith@example.com").unwrap();
    assert_eq!(ok.as_str(), "alice.smith@example.com");
}

// ── Control/whitespace refusal (2026-12-31, Agent #3 slice B) ──

#[test]
fn email_rejects_whitespace_and_control_chars() {
    // Twin validators in this crate already refuse these shapes
    // (validation::validate_email regex, profile email check), and the
    // stored value is printed raw to the operator terminal by the CLI,
    // so CR/LF/ESC/NUL or an interior space inside a "validated" Email
    // is terminal/log injection plus an undeliverable address, not a
    // merely unusual one. Ends are still trimmed (email_trims_whitespace).
    for address in [
        "alice smith@example.com",
        "alice\r@example.com",
        "alice\n@example.com",
        "alice\t@example.com",
        "alice\u{0}@example.com",
        "alice\u{1b}[31m@example.com",
        "alice\u{a0}@example.com",
        "alice@example .com",
    ] {
        let err = Email::new(address).unwrap_err();
        assert_eq!(err.field, "email", "{address:?}");
    }
    // The Deserialize door shares Email::new and must refuse too.
    let result: Result<Email, _> = serde_json::from_str("\"alice\\u0000@example.com\"");
    assert!(
        result.is_err(),
        "control char must be refused on deserialize"
    );
}

#[test]
fn phone_rejects_control_chars() {
    // Spaces/parens stay valid (phone_with_spaces); control chars never
    // appear in a dialable number and reach the same raw CLI print.
    for number in ["+62\u{1b}[31m8123", "0812\r\n3456", "0812\u{0}3456"] {
        let err = Phone::new(number).unwrap_err();
        assert_eq!(err.field, "phone", "{number:?}");
    }
}
