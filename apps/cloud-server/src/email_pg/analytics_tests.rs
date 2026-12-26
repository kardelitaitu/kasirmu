//! Pins for the pure analytics arithmetic: profit/margin derivation,
//! per-currency category normalisation, and strict date parsing. The
//! Postgres queries themselves are covered by `email_pg_tests.rs`
//! under the `pg-tests` feature; these arms need no database.

use super::*;

fn category(currency: &str, total_minor: i64) -> CategoryBreakdownRow {
    CategoryBreakdownRow {
        category_id: None,
        category_name: "Cat".into(),
        total_minor,
        sale_count: 1,
        percentage: 0.0,
        currency: currency.into(),
    }
}

#[test]
fn profit_is_measured_against_revenue_net_of_refunds() {
    // REP-08: gross 100_000, refunds 25_000, cogs (already net of
    // returned cost) 30_000 -> net revenue 75_000, profit 45_000, 60%.
    let (total, cogs, profit, margin) = revenue_profit_fields(100_000, 30_000, 25_000);
    assert_eq!((total, cogs, profit), (100_000, 30_000, 45_000));
    assert!((margin - 60.0).abs() < 1e-9, "margin {margin}");
}

#[test]
fn refund_only_bucket_reports_zero_margin_not_a_division() {
    // Refunds exceed sales: net revenue negative, profit negative,
    // margin pinned at 0 rather than a sign-flipped percentage.
    let (_, _, profit, margin) = revenue_profit_fields(0, 0, 50_000);
    assert_eq!(profit, -50_000);
    assert_eq!(margin, 0.0);
    assert_eq!(margin_percent(10_000, 0), 0.0);
    assert_eq!(margin_percent(10_000, -5), 0.0);
    assert!((margin_percent(-25_000, 100_000) + 25.0).abs() < 1e-9);
}

#[test]
fn extreme_aggregates_saturate_instead_of_panicking_or_wrapping() {
    // PG bigint sums can sit at the i64 edge; plain subtraction would
    // panic in debug and wrap to a plausible profit in release.
    let (_, _, profit, margin) = revenue_profit_fields(i64::MIN, 1, 1);
    assert_eq!(profit, i64::MIN);
    assert_eq!(margin, 0.0);
    let (_, _, profit, _) = revenue_profit_fields(i64::MAX, -1, -1);
    assert_eq!(profit, i64::MAX);
}

#[test]
fn category_percentages_normalise_within_each_currency() {
    let mut rows = vec![
        category("IDR", 75_000),
        category("IDR", 25_000),
        category("USD", 10_000),
        category("USD", 30_000),
    ];
    normalise_category_percentages(&mut rows);
    let pct: Vec<f64> = rows.iter().map(|r| r.percentage).collect();
    assert_eq!(pct, [75.0, 25.0, 25.0, 75.0]);
}

#[test]
fn category_bucket_with_non_positive_total_stays_at_zero() {
    // Refund-heavy bucket netting negative, and an all-zero bucket:
    // percentages stay 0, never NaN or a share of a negative total.
    let mut rows = vec![
        category("IDR", -10_000),
        category("IDR", 5_000),
        category("USD", 0),
    ];
    normalise_category_percentages(&mut rows);
    assert!(rows.iter().all(|r| r.percentage == 0.0));
    let mut empty: Vec<CategoryBreakdownRow> = Vec::new();
    normalise_category_percentages(&mut empty);
    assert!(empty.is_empty());
}

#[test]
fn parse_date_accepts_only_real_yyyy_mm_dd_dates() {
    assert_eq!(
        parse_date("2026-02-28").unwrap(),
        NaiveDate::from_ymd_opt(2026, 2, 28).unwrap()
    );
    for bad in [
        "2026-02-30", // not a real day
        "2026/01/01", // wrong separators
        "2026-01-01T00:00:00Z",
        "",
        "not-a-date",
        "2026-13-01", // month out of range
    ] {
        let err = parse_date(bad).unwrap_err();
        assert!(err.contains("invalid date"), "{bad:?}: {err}");
    }
}
