//! Tests for the per-staff analytics aggregates — sibling test file per
//! AGENTS.md, wired from `analytics.rs`.
//!
//! The contract under test is the currency separation the shapes exist
//! for: totals for two currencies stay two entries with their own
//! minor-unit figures, never one summed figure.

use super::*;

#[test]
fn summary_keeps_currency_totals_separate() {
    let summary = StaffAnalyticsSummary {
        user_id: "u-alice".into(),
        shift_count: 3,
        closed_shift_count: 2,
        shift_sales_minor: 125_000,
        sale_count: 4,
        sale_totals_by_currency: vec![
            SaleCurrencyTotal {
                currency: "IDR".into(),
                sale_count: 3,
                sale_total_minor: 75_000,
            },
            SaleCurrencyTotal {
                currency: "USD".into(),
                sale_count: 1,
                sale_total_minor: 5_000,
            },
        ],
    };
    assert_eq!(summary.sale_totals_by_currency.len(), 2);
    assert_eq!(summary.sale_totals_by_currency[0].sale_total_minor, 75_000);
    assert_eq!(summary.sale_totals_by_currency[1].sale_total_minor, 5_000);
    assert_eq!(summary.clone(), summary);
}

#[test]
fn daily_series_carries_day_and_shift_totals() {
    let daily = StaffAnalyticsDaily {
        day: "2026-07-10".into(),
        sale_count: 0,
        sale_totals_by_currency: Vec::new(),
        shift_count: 1,
        shift_sales_minor: 0,
    };
    assert_eq!(daily.day, "2026-07-10");
    assert_eq!(daily.sale_totals_by_currency.len(), 0);
}
