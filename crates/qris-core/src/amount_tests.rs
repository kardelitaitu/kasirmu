//! Unit tests for `amount`.
//!
//! Moved out of `amount.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `amount.rs` with:
//!   `#[cfg(test)] #[path = "amount_tests.rs"] mod tests;`

use super::*;

#[test]
fn parse_integer_amount() {
    assert_eq!(parse_amount("50000").unwrap(), 50_000);
}

#[test]
fn parse_decimal_amount() {
    assert_eq!(parse_amount("50000.00").unwrap(), 50_000);
}

#[test]
fn parse_zero() {
    assert_eq!(parse_amount("0").unwrap(), 0);
}

#[test]
fn reject_empty() {
    assert!(parse_amount("").is_err());
}

#[test]
fn reject_text() {
    assert!(parse_amount("abc").is_err());
}

#[test]
fn format_round_trip() {
    let amount = 123_456u64;
    let s = format_amount(amount);
    assert_eq!(parse_amount(&s).unwrap(), amount);
}

/// QRIS-D: the fee is exact at boundaries where f64 is not.
///
/// `0.1` is not exactly representable as f64, so the old float path could
/// round a boundary case the wrong way. Integer arithmetic has no such
/// ambiguity, and these cases pin that.
#[test]
fn fee_is_exact_at_float_boundaries() {
    // 0.1% of 1_000 = 1 exactly.
    assert_eq!(calculate_percentage_fee(1_000, "0.1").unwrap(), 1);
    // 0.1% of 999 = 0.999 -> ceiling 1.
    assert_eq!(calculate_percentage_fee(999, "0.1").unwrap(), 1);
    // 0.1% of 1_001 = 1.001 -> ceiling 2.
    assert_eq!(calculate_percentage_fee(1_001, "0.1").unwrap(), 2);
    // An exact zero fee stays zero.
    assert_eq!(calculate_percentage_fee(1_000, "0").unwrap(), 0);
    assert_eq!(calculate_percentage_fee(1_000, "0.00").unwrap(), 0);
    // Leading-dot and trailing-dot forms parse.
    assert_eq!(calculate_percentage_fee(10_000, ".5").unwrap(), 50);
    assert_eq!(calculate_percentage_fee(10_000, "1.").unwrap(), 100);
}

/// Rejects input the exact parser cannot represent.
#[test]
fn fee_rejects_unrepresentable_percentages() {
    for bad in ["-0.5", "abc", "", "  ", "1e3", "0.00001", "1.2.3"] {
        assert!(
            calculate_percentage_fee(100_000, bad).is_err(),
            "{bad:?} must be rejected"
        );
    }
}

#[test]
fn fee_percentage_accuracy_and_rounding() {
    // 0.01% accuracy tests:
    // 0.01% on 350,000 = 35 rupiah exactly
    assert_eq!(calculate_percentage_fee(350_000, "0.01").unwrap(), 35);
    assert_eq!(calculate_percentage_fee(10_000, "0.01").unwrap(), 1);
    assert_eq!(calculate_percentage_fee(100_000, "0.01").unwrap(), 10);
    assert_eq!(calculate_percentage_fee(1_000_000, "0.01").unwrap(), 100);

    // Fractional result must be rounded up (ceil):
    // e.g. 0.01% on 5,555 = 0.5555 -> rounds up to 1
    assert_eq!(calculate_percentage_fee(5_555, "0.01").unwrap(), 1);
    // 0.01% on 1 = 0.0001 -> rounds up to 1
    assert_eq!(calculate_percentage_fee(1, "0.01").unwrap(), 1);
    // 0.01% on 350,001 = 35.0001 -> rounds up to 36
    assert_eq!(calculate_percentage_fee(350_001, "0.01").unwrap(), 36);

    // Standard QRIS fees (0.7% MDR):
    // 0.7% on 50,000 = 350 exactly
    assert_eq!(calculate_percentage_fee(50_000, "0.7").unwrap(), 350);
    // 0.7% on 50,001 = 350.007 -> rounds up to 351
    assert_eq!(calculate_percentage_fee(50_001, "0.7").unwrap(), 351);
    // 0.7% on 50,010 = 350.07 -> rounds up to 351
    assert_eq!(calculate_percentage_fee(50_010, "0.7").unwrap(), 351);

    // 0.3% MDR:
    // 0.3% on 33,333 = 99.999 -> rounds up to 100
    assert_eq!(calculate_percentage_fee(33_333, "0.3").unwrap(), 100);

    // Invalid percentage inputs
    assert!(calculate_percentage_fee(100_000, "-0.5").is_err());
    assert!(calculate_percentage_fee(100_000, "abc").is_err());
}

#[test]
fn a_fractional_amount_is_refused_not_truncated() {
    // "50000.99" used to parse as 50000 and reach the payload as 5408...0.99.
    assert!(
        parse_amount("50000.99").is_err(),
        "fractional rupiah is invalid"
    );
    assert!(
        parse_amount("5.1").is_err(),
        "one fractional digit is invalid"
    );
    assert!(
        parse_amount("50000.").is_err(),
        "an empty fraction is invalid"
    );
    assert!(parse_amount("1.2.3").is_err(), "two dots is invalid");
    assert!(!is_valid_amount_str("5.1"));
}

#[test]
fn the_canonical_forms_still_parse() {
    assert_eq!(parse_amount("50000").unwrap(), 50_000);
    assert_eq!(parse_amount("50000.00").unwrap(), 50_000);
    assert_eq!(parse_amount("0").unwrap(), 0);
    assert!(is_valid_amount_str("50000.00"));
}

#[test]
fn wire_percent_boundary_is_exactly_one_hundred() {
    // Tag 57 is a percentage of the transaction amount: 100 is the
    // largest legitimate value, and only an all-zero fraction may
    // accompany it. Anything above must refuse rather than emit a
    // fee larger than the sale itself.
    for ok in [
        "0", "0.0001", "2.5", "99.9999", "100", "100.0", "100.00", "100.0000",
    ] {
        assert!(
            is_valid_wire_percent(ok),
            "{ok:?} must be a valid wire percent"
        );
    }
    for bad in [
        "100.0001", "100.01", "100.1", "101", "999", ".5", "1.", "", " 2.5", "+2.5", "2.50000",
    ] {
        assert!(!is_valid_wire_percent(bad), "{bad:?} must be refused");
    }
}

#[test]
fn percent_str_validation_matches_the_fee_parser() {
    // is_valid_percent_str is the public predicate for the same grammar
    // calculate_percentage_fee accepts: API forms such as ".5" and "1."
    // are valid here even though the wire format refuses them, while
    // signs, exponents, excess precision, and magnitudes the exact
    // parser cannot represent are not.
    for ok in ["0", "0.01", "2.5", ".5", "1.", "100", "150"] {
        assert!(is_valid_percent_str(ok), "{ok:?} must be a valid percent");
    }
    for bad in ["", "  ", "-0.5", "+0.5", "1e3", "0.00001", "1.2.3", "abc"] {
        assert!(!is_valid_percent_str(bad), "{bad:?} must be refused");
    }
    // A percent whose scaled numerator overflows u64 is refused, never
    // wrapped into a small plausible fee.
    assert!(!is_valid_percent_str("99999999999999999999"));
    assert!(calculate_percentage_fee(100_000, "99999999999999999999").is_err());
}

#[test]
fn percentage_fee_overflow_refuses_instead_of_wrapping() {
    // The fee is computed in u128, so the only overflow left is the
    // final narrowing to u64: a fee past u64::MAX must refuse as an
    // invalid amount rather than wrap or saturate into a chargeable
    // figure. The exact boundary stays legitimate.
    assert_eq!(calculate_percentage_fee(u64::MAX, "100").unwrap(), u64::MAX);
    assert!(matches!(
        calculate_percentage_fee(u64::MAX, "100.0001"),
        Err(QrisError::InvalidAmount(_))
    ));
    assert!(matches!(
        calculate_percentage_fee(u64::MAX, "10000"),
        Err(QrisError::InvalidAmount(_))
    ));
    assert_eq!(calculate_percentage_fee(u64::MAX, "0").unwrap(), 0);
}

#[test]
fn oversize_amount_refuses_instead_of_wrapping() {
    // More digits than u64 can hold is an invalid amount, not a
    // truncated or wrapped rupiah value.
    assert!(matches!(
        parse_amount("18446744073709551616"),
        Err(QrisError::InvalidAmount(_))
    ));
    assert_eq!(parse_amount("18446744073709551615").unwrap(), u64::MAX);
}

#[test]
fn wire_amount_shape_is_exact() {
    // Tag-54/56 amounts on the wire are digits with an optional ".00"
    // fraction only: no sign, no surrounding spaces, no empty integer
    // part, no other fraction. parse_amount is more forgiving for API
    // callers, so the wire predicate must refuse these on its own —
    // a payload carrying them is not the format payer apps read.
    for ok in ["0", "50000", "50000.00", "1.00"] {
        assert!(is_valid_wire_amount(ok), "{ok:?} must be a wire amount");
    }
    for bad in [
        "",
        ".00",
        ".",
        "+50000",
        "-50000",
        " 50000",
        "50000 ",
        "50a00",
        "5,000",
        "50000.0",
        "50000.000",
        "50000.00.00",
        "50000.0a",
    ] {
        assert!(!is_valid_wire_amount(bad), "{bad:?} must be refused");
    }
}

#[test]
fn api_amount_and_percent_trim_but_errors_keep_the_original() {
    // The API parsers trim surrounding whitespace (the wire predicates
    // above refuse it), and a refusal names the caller's original
    // string, not the trimmed form, so logs show what was submitted.
    assert_eq!(parse_amount(" 50000.00 ").unwrap(), 50_000);
    assert_eq!(parse_amount("\t50000\n").unwrap(), 50_000);
    assert_eq!(calculate_percentage_fee(10_000, " 2.5 ").unwrap(), 250);
    assert!(is_valid_percent_str(" 2.5 "));
    for original in ["   ", " 5.1 "] {
        match parse_amount(original) {
            Err(QrisError::InvalidAmount(named)) => assert_eq!(named, original),
            other => panic!("{original:?} must refuse naming itself, got {other:?}"),
        }
    }
}

#[test]
fn percent_four_fraction_digits_are_exact_and_a_bare_dot_refuses() {
    // Four fractional digits is the documented precision ceiling:
    // 0.0001% must compute exactly, not refuse as excess precision.
    assert!(is_valid_percent_str("0.0001"));
    assert_eq!(calculate_percentage_fee(1_000_000, "0.0001").unwrap(), 1);
    assert_eq!(calculate_percentage_fee(999_999, "0.0001").unwrap(), 1);
    assert_eq!(calculate_percentage_fee(1_000_001, "0.0001").unwrap(), 2);
    // ".5" and "1." are accepted API forms, but a bare dot carries no
    // digits at all: it must refuse rather than silently price a fee
    // at 0% the way an explicit "0" does.
    for bad in [".", " . ", "1.a"] {
        assert!(!is_valid_percent_str(bad), "{bad:?} must be refused");
        assert!(
            calculate_percentage_fee(100_000, bad).is_err(),
            "{bad:?} must not price a fee"
        );
    }
}

#[test]
fn wire_percent_fraction_must_be_digits_and_int_part_must_fit() {
    // A non-digit fraction is refused even when the integer part is
    // under 100 (the value check alone would wave it through), and an
    // integer part too large to parse refuses instead of wrapping
    // into the accepted range. Leading zeros stay legitimate.
    for bad in [
        "2.5a",
        "99.99a",
        "100.0a",
        "0.a",
        "99999999999999999999",
        "000101",
    ] {
        assert!(!is_valid_wire_percent(bad), "{bad:?} must be refused");
    }
    assert!(is_valid_wire_percent("2.50"));
    assert!(is_valid_wire_percent("000100.0000"));
}

/// Property: the percentage fee is the exact ceiling of the rational
/// `base * percent / 100` -- never a rupiah under (the merchant would
/// absorb fee the payer agreed to) and never a rupiah over (the payer
/// would be charged past the stated percentage). Example values pin
/// a handful of points; this sweeps generated base/percent pairs and
/// checks the defining inequalities directly, plus the split
/// consequence a POS relies on when one sale is tendered in parts:
/// fees on the parts sum to the whole-sale fee or one rupiah more
/// (ceiling subadditivity), never less.
#[test]
fn percentage_fee_is_the_exact_ceiling_and_split_conserves_it() {
    // Deterministic LCG: generated cases without a proptest harness
    // in this crate, identical on every run.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        state >> 11
    };
    // Percent scaled by 10^4 (the parser's precision ceiling):
    // 7_000 == "0.7000" == 0.7% MDR. Denominator for the exact
    // rational fee is therefore 100 * 10^4.
    const DENOM: u128 = 1_000_000;
    let percent_str = |scaled: u64| format!("{}.{:04}", scaled / 10_000, scaled % 10_000);

    for case in 0..2_000 {
        // Bases from a single rupiah to beyond any real basket;
        // percents from 0.0001% through 100%, with the standard
        // MDR rates forced regularly.
        let base = match case % 4 {
            0 => next() % 1_000,
            1 => next() % 10_000_000,
            2 => next() % 1_000_000_000_000,
            _ => u64::MAX - next() % 1_000_000,
        };
        let scaled = match case % 5 {
            0 => 3_000,
            1 => 7_000,
            2 => next() % 10_000,
            3 => next() % 1_000_001,
            _ => 1_000_000,
        };
        let fee = calculate_percentage_fee(base, &percent_str(scaled)).unwrap();
        let exact_numer = base as u128 * scaled as u128;
        if exact_numer == 0 {
            assert_eq!(fee, 0, "zero base or percent must fee zero");
        } else {
            assert!(
                fee as u128 * DENOM >= exact_numer,
                "fee {fee} under-collects base {base} at scaled {scaled}"
            );
            assert!(
                (fee as u128 - 1) * DENOM < exact_numer,
                "fee {fee} over-collects base {base} at scaled {scaled}"
            );
        }
        // Equivalent spellings of the same percent price identically:
        // trailing fraction zeros carry no value.
        let trimmed = percent_str(scaled);
        let trimmed = trimmed.trim_end_matches('0').trim_end_matches('.');
        assert_eq!(
            calculate_percentage_fee(base, trimmed).unwrap(),
            fee,
            "spelling {trimmed:?} must price like scaled {scaled}"
        );
        // Monotone in the base: a larger sale never fees less.
        if base < u64::MAX {
            let bigger = calculate_percentage_fee(base + 1, &percent_str(scaled)).unwrap();
            assert!(bigger >= fee, "fee fell as base grew past {base}");
        }
    }

    // Split conservation at realistic magnitudes: tendering one
    // sale as two parts fees the whole amount or one rupiah more.
    for _ in 0..2_000 {
        let a = next() % 500_000_000_000;
        let b = next() % 500_000_000_000;
        let scaled = next() % 1_000_001;
        let pct = percent_str(scaled);
        let whole = calculate_percentage_fee(a + b, &pct).unwrap();
        let parts =
            calculate_percentage_fee(a, &pct).unwrap() + calculate_percentage_fee(b, &pct).unwrap();
        assert!(
            parts == whole || parts == whole + 1,
            "split {a}+{b} at {pct}% fees {parts}, whole fees {whole}"
        );
    }
}
