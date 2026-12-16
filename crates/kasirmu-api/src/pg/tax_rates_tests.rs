//! Tests for the tax-rate write validator the hub Postgres arm runs.
//!
//! The ceiling is not this module own invention: `MAX_TAX_RATE_BPS` is the
//! bound core `validate_tax_rate_input` enforces on every device write, and
//! the reason is arithmetic (`line_total_minor * rate_bps` and
//! `10_000 + rate_bps` must stay inside i64). The hub is the OTHER authoring
//! door for a tax rate, and a rate it accepts travels to every branch in the
//! sync snapshot, so the two doors must agree on the bound.
//!
//! These are pure tests: the validator takes no pool.

use super::*;

use kasirmu_core::db::tax::MAX_TAX_RATE_BPS;

/// A rate core would refuse must not be storable through the hub either.
///
/// Before the bound existed this validator only rejected a negative rate, so
/// `POST /api/v1/tax-rates` with `rate_bps: 5_000_000` (a 50,000% rate)
/// answered 201 on a Postgres-backed hub while the same body on the SQLite
/// arm answered 400. The accepted row then shipped verbatim in the snapshot
/// and priced every branch sale with it.
#[test]
fn a_rate_above_the_core_ceiling_is_refused() {
    let err = validate_tax_rate_identity("VAT", MAX_TAX_RATE_BPS + 1)
        .expect_err("the hub must refuse a rate the device layer would refuse");
    match err {
        PgError::Validation(message) => assert!(
            message.contains(&MAX_TAX_RATE_BPS.to_string()),
            "the refusal must name the ceiling so the operator can fix the input, got: {message}"
        ),
        other => panic!("a ceiling breach is a 400, not {other:?}"),
    }
}

/// The ceiling itself stays legal: the bound is inclusive on both ends, so a
/// fix cannot be earned by refusing everything.
#[test]
fn the_core_ceiling_itself_is_accepted() {
    assert!(
        validate_tax_rate_identity("VAT", MAX_TAX_RATE_BPS).is_ok(),
        "a rate exactly at the ceiling is what core accepts, so the hub must too"
    );
    assert!(
        validate_tax_rate_identity("VAT", 0).is_ok(),
        "zero is a real rate (an exempt line), not a missing one"
    );
}

/// Counter-pins for the two rules this validator already carried, so the
/// ceiling cannot be added by weakening them.
#[test]
fn a_negative_rate_is_still_refused() {
    assert!(matches!(
        validate_tax_rate_identity("VAT", -1),
        Err(PgError::Validation(_))
    ));
}

#[test]
fn a_blank_name_is_still_refused() {
    assert!(matches!(
        validate_tax_rate_identity("   ", 1100),
        Err(PgError::Validation(_))
    ));
}
