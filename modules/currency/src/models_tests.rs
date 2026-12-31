//! Sibling unit tests for `models.rs` (AGENTS.md: no tests in production files).

use super::*;

#[test]
fn exchange_rate_row_construction() {
    let row = ExchangeRateRow {
        id: "rate-1".into(),
        from_currency: "USD".into(),
        to_currency: "EUR".into(),
        rate_millionths: 920_000,
        source: "ECB".into(),
        effective_date: "2026-06-01".into(),
        created_at: "2026-06-01T12:00:00.000Z".into(),
    };
    assert_eq!(row.id, "rate-1");
    assert_eq!(row.from_currency, "USD");
    assert_eq!(row.to_currency, "EUR");
    assert_eq!(row.rate_millionths, 920_000);
    assert_eq!(row.source, "ECB");
    assert_eq!(row.effective_date, "2026-06-01");
}

#[test]
fn exchange_rate_row_serde_roundtrip() {
    let row = ExchangeRateRow {
        id: "rate-2".into(),
        from_currency: "GBP".into(),
        to_currency: "JPY".into(),
        rate_millionths: 185_420_000,
        source: "manual".into(),
        effective_date: "2026-06-15".into(),
        created_at: "2026-06-15T08:00:00.000Z".into(),
    };
    let json = serde_json::to_string(&row).unwrap();
    let deserialized: ExchangeRateRow = serde_json::from_str(&json).unwrap();
    assert_eq!(deserialized.id, row.id);
    assert_eq!(deserialized.from_currency, row.from_currency);
    assert_eq!(deserialized.to_currency, row.to_currency);
    assert_eq!(deserialized.rate_millionths, row.rate_millionths);
    assert_eq!(deserialized.source, row.source);
    assert_eq!(deserialized.effective_date, row.effective_date);
    assert_eq!(deserialized.created_at, row.created_at);
}

#[test]
fn exchange_rate_row_json_field_names() {
    let row = ExchangeRateRow {
        id: "r1".into(),
        from_currency: "USD".into(),
        to_currency: "EUR".into(),
        rate_millionths: 850_000,
        source: "ECB".into(),
        effective_date: "2026-07-01".into(),
        created_at: "2026-07-01T00:00:00.000Z".into(),
    };
    let json = serde_json::to_value(&row).unwrap();
    assert_eq!(json["id"], "r1");
    assert_eq!(json["from_currency"], "USD");
    assert_eq!(json["to_currency"], "EUR");
    assert_eq!(json["rate_millionths"].as_i64().unwrap(), 850_000);
    assert_eq!(json["source"], "ECB");
    assert_eq!(json["effective_date"], "2026-07-01");
    assert_eq!(json["created_at"], "2026-07-01T00:00:00.000Z");
}

#[test]
fn exchange_rate_row_partial_eq() {
    let a = ExchangeRateRow {
        id: "r1".into(),
        from_currency: "USD".into(),
        to_currency: "EUR".into(),
        rate_millionths: 920_000,
        source: "ECB".into(),
        effective_date: "2026-06-01".into(),
        created_at: "2026-06-01T12:00:00.000Z".into(),
    };
    let b = a.clone();
    assert_eq!(a, b);
    let c = ExchangeRateRow {
        rate_millionths: 910_000,
        ..a.clone()
    };
    assert_ne!(a, c);
}

#[test]
fn display_rate_zero() {
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "USD".into(),
        to_currency: "USD".into(),
        rate_millionths: 0,
        source: "manual".into(),
        effective_date: "2026-01-01".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "0");
}

#[test]
fn display_rate_integer_value() {
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "BTC".into(),
        to_currency: "USD".into(),
        rate_millionths: 50_000_000,
        source: "market".into(),
        effective_date: "2026-06-20".into(),
        created_at: "2026-06-20T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "50");
}

#[test]
fn display_rate_two_decimals() {
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "USD".into(),
        to_currency: "EUR".into(),
        rate_millionths: 920_000,
        source: "ECB".into(),
        effective_date: "2026-06-28".into(),
        created_at: "2026-06-28T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "0.92");
}

#[test]
fn display_rate_three_decimals() {
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "USD".into(),
        to_currency: "JPY".into(),
        rate_millionths: 149_500_000,
        source: "ecb".into(),
        effective_date: "2026-06-28".into(),
        created_at: "2026-06-28T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "149.5");
}

#[test]
fn display_rate_six_decimals_kept() {
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "JPY".into(),
        to_currency: "KWD".into(),
        rate_millionths: 250,
        source: "manual".into(),
        effective_date: "2026-01-01".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "0.00025");
}

#[test]
fn display_rate_negative_is_formatted_with_sign() {
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "USD".into(),
        to_currency: "EUR".into(),
        rate_millionths: -500_000,
        source: "manual".into(),
        effective_date: "2026-01-01".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "-0.5");
}

#[test]
fn display_rate_large_value_trims_to_clean_form() {
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "BTC".into(),
        to_currency: "USD".into(),
        rate_millionths: 102_345_670_000,
        source: "market".into(),
        effective_date: "2026-06-20".into(),
        created_at: "2026-06-20T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "102345.67");
}

#[test]
fn display_rate_negative_integer_value() {
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "USD".into(),
        to_currency: "EUR".into(),
        rate_millionths: -1_000_000,
        source: "manual".into(),
        effective_date: "2026-01-01".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "-1");
}

#[test]
fn display_rate_negative_with_trailing_zero_fraction() {
    // -920_000 millionths = -0.92; the fraction must be trimmed to
    // "92", not left as "920000" or "92" without the dot.
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "USD".into(),
        to_currency: "EUR".into(),
        rate_millionths: -920_000,
        source: "manual".into(),
        effective_date: "2026-01-01".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "-0.92");
}

#[test]
fn display_rate_negative_with_integer_and_fraction() {
    // -1_500_000 millionths = -1.5 (int part -1, fraction 500_000).
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "USD".into(),
        to_currency: "JPY".into(),
        rate_millionths: -1_500_000,
        source: "manual".into(),
        effective_date: "2026-01-01".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "-1.5");
}

#[test]
fn display_rate_negative_six_decimal_fraction() {
    // -250 millionths = -0.00025; six-decimal fraction kept, zeros trimmed.
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "JPY".into(),
        to_currency: "KWD".into(),
        rate_millionths: -250,
        source: "manual".into(),
        effective_date: "2026-01-01".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "-0.00025");
}

#[test]
fn display_rate_i64_min_does_not_panic() {
    // The rate is stored as i64; the formatter must not panic on the
    // most negative value (the .abs() path in format_rate would
    // overflow if applied to i64::MIN itself).
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "USD".into(),
        to_currency: "EUR".into(),
        rate_millionths: i64::MIN,
        source: "manual".into(),
        effective_date: "2026-01-01".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    // Exact value, not just the sign: i64::MIN / 1_000_000 truncates
    // toward zero to -9223372036854 with remainder -775808.
    assert_eq!(row.display_rate(), "-9223372036854.775808");
}

#[test]
fn display_rate_i64_max_exact() {
    let row = ExchangeRateRow {
        id: "r".into(),
        from_currency: "USD".into(),
        to_currency: "EUR".into(),
        rate_millionths: i64::MAX,
        source: "manual".into(),
        effective_date: "2026-01-01".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(row.display_rate(), "9223372036854.775807");
}

#[test]
fn display_rate_round_trips_through_independent_parser() {
    // Property pin: the point cases sample scale, sign, and trimming,
    // but the display form is the backoffice rendering of a money
    // rate, so it must be lossless for every stored value -- parsing
    // it back at the millionths scale must reproduce the exact i64,
    // with no trailing-zero fraction and no "-0" form.
    fn parse_display(s: &str) -> i128 {
        let (sign, body) = match s.strip_prefix('-') {
            Some(rest) => (-1i128, rest),
            None => (1i128, s),
        };
        let (int_part, frac_part) = match body.split_once('.') {
            Some((int_part, frac_part)) => (int_part, frac_part),
            None => (body, ""),
        };
        assert!(
            !frac_part.ends_with('0'),
            "fraction must be trimmed in {s:?}"
        );
        assert_ne!(s, "-0", "zero must not carry a sign");
        let int_value: i128 = int_part.parse().unwrap();
        let frac_value: i128 = if frac_part.is_empty() {
            0
        } else {
            frac_part.parse::<i128>().unwrap() * 10i128.pow(6 - frac_part.len() as u32)
        };
        sign * (int_value * 1_000_000 + frac_value)
    }

    let mut values: Vec<i64> = vec![
        0,
        1,
        -1,
        250,
        -250,
        999_999,
        -999_999,
        1_000_000,
        -1_000_000,
        920_000,
        -920_000,
        149_500_000,
        i64::MIN,
        i64::MIN + 1,
        i64::MAX,
        i64::MAX - 1,
    ];
    // Deterministic full-range sweep (splitmix-style LCG); no rand dep,
    // same values on every run.
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..512 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        values.push(state as i64);
        values.push((state >> 23) as i64 - (1i64 << 40));
    }

    for rate_millionths in values {
        let row = ExchangeRateRow {
            id: "r".into(),
            from_currency: "USD".into(),
            to_currency: "EUR".into(),
            rate_millionths,
            source: "manual".into(),
            effective_date: "2026-01-01".into(),
            created_at: "2026-01-01T00:00:00.000Z".into(),
        };
        let display = row.display_rate();
        assert_eq!(
            parse_display(&display),
            i128::from(rate_millionths),
            "display {display:?} must round-trip to {rate_millionths}"
        );
    }
}
