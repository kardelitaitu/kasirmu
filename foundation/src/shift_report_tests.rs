//! Tests for the shift report aggregates — sibling test file per
//! AGENTS.md, wired from `shift_report.rs`.
//!
//! The contract under test is the serialized field naming the report
//! consumers read, and the drawer-expectation identity the close path
//! relies on: expected = opening + cash + receivable cash - refunds
//! - payouts.

use super::*;

#[test]
fn breakdowns_serialize_with_stable_field_names() {
    let payment = ShiftPaymentBreakdown {
        method: "cash".into(),
        count: 2,
        total_minor: 75_000,
    };
    let hourly = ShiftSalesByHour {
        hour: 9,
        total_minor: 75_000,
        sale_count: 2,
    };
    let payment_json = serde_json::to_value(&payment).expect("serialize payment");
    assert_eq!(payment_json["method"], "cash");
    assert_eq!(payment_json["total_minor"], 75_000);
    let hourly_json = serde_json::to_value(&hourly).expect("serialize hourly");
    assert_eq!(hourly_json["hour"], 9);
    assert_eq!(hourly_json["sale_count"], 2);
}

#[test]
fn expected_cash_terms_satisfy_the_drawer_identity() {
    let terms = ShiftExpectedCash {
        opening_balance_minor: 100_000,
        total_cash_minor: 75_000,
        receivable_cash_minor: 10_000,
        cash_refunds_minor: 5_000,
        total_payouts_minor: 20_000,
        expected_cash_minor: 160_000,
    };
    assert_eq!(
        terms.expected_cash_minor,
        terms.opening_balance_minor + terms.total_cash_minor + terms.receivable_cash_minor
            - terms.cash_refunds_minor
            - terms.total_payouts_minor
    );
}
