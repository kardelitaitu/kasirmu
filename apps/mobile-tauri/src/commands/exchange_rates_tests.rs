use super::*;

// ── CUR-05: field-level validation for exchange-rate creation ──
//
// These cases used to drive the unscoped `create_exchange_rate` door
// directly. That door was defined but never registered -- no session,
// no permission, a write to the global catalog database -- while the
// UI only ever calls `create_exchange_rate_scoped`, whose bridge body
// validates first and then gates on SETTINGS_EDIT. The dead door is
// deleted (the shell-wide defined-vs-registered pin in
// registration_gate_tests.rs keeps it deleted); the validation
// behaviour it was exercising is pinned here against the adapter the
// scoped path's rules are shared through, matching on `AppError` the
// way this file always has.

fn args(from: &str, to: &str, effective_date: Option<&str>) -> CreateExchangeRateArgs {
    CreateExchangeRateArgs {
        from_currency: from.into(),
        to_currency: to.into(),
        rate_millionths: 920_000,
        source: None,
        effective_date: effective_date.map(String::from),
    }
}

#[test]
fn create_exchange_rate_rejects_same_currency_pair() {
    let err = validate_create_rate_args(&args("USD", "USD", None)).unwrap_err();
    assert!(matches!(
        err,
        AppError::Invalid(msg) if msg.contains("from_currency")
    ));
}

#[test]
fn create_exchange_rate_rejects_non_iso_currency_code() {
    let err = validate_create_rate_args(&args("US1", "IDR", None)).unwrap_err();
    assert!(matches!(
        err,
        AppError::Invalid(msg) if msg.contains("from_currency")
    ));
}

#[test]
fn create_exchange_rate_rejects_malformed_effective_date() {
    let err = validate_create_rate_args(&args("USD", "IDR", Some("2026-02-30"))).unwrap_err();
    assert!(matches!(
        err,
        AppError::Invalid(msg) if msg.contains("effective_date")
    ));
}

#[test]
fn create_exchange_rate_accepts_valid_input() {
    validate_create_rate_args(&args("USD", "IDR", Some("2026-08-11")))
        .expect("valid pair, ISO codes and a real date pass validation");
}
