//! Test suite for `sales_tax.rs` — tax computation with statutory rounding mode override.
//!
//! Focus areas:
//! - E1 ruling: statutory rounding directive (`tax_rates.rounding_mode`) outranks store preference
//! - Per-rate rounding in multi-rate scenarios
//! - Lua override integration with statutory rounding
//! - `compute_sale_tax`, `compute_sale_tax_for_location`, `compute_cart_tax`

use super::*;
use crate::migrations;
use crate::tax_rate::RoundingMode;
use foundation::{Currency, SaleStatus};
use rusqlite::Connection;
use std::str::FromStr;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn idr() -> Currency {
    Currency::from_str("IDR").unwrap()
}

fn money(minor: i64, currency: Currency) -> Money {
    Money {
        minor_units: minor,
        currency,
    }
}

fn make_test_sale_with_line(
    line_id: &str,
    sku: &str,
    line_total_minor: i64,
    currency: Currency,
) -> Sale {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Sale {
        id: uuid::Uuid::now_v7().to_string(),
        status: SaleStatus::Pending,
        total: money(line_total_minor, currency),
        line_count: 1,
        currency: currency.clone(),
        payment_method: None,
        tendered_minor: None,
        user_id: None,
        created_at: now.clone(),
        updated_at: now,
        discount_percent: 0,
        discount_label: None,
        subtotal: money(line_total_minor, currency),
        tax_total: money(0, currency),
        customer_id: None,
        lines: vec![SaleLine {
            id: line_id.to_string(),
            sale_id: "".to_string(), // will be set by create_sale
            sku: sku.to_string(),
            qty: 1,
            unit_price: money(line_total_minor, currency.clone()),
            line_total: money(line_total_minor, currency.clone()),
            line_position: 1,
            tax_amount: money(0, currency.clone()),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
    }
}

// ── Helper for tax rate setup ────────────────────────────────────────

fn create_tax_rate_with_rounding(
    s: &Store<'_>,
    name: &str,
    rate_bps: i64,
    is_default: bool,
    is_inclusive: bool,
    rounding_mode: Option<RoundingMode>,
) -> String {
    let rate = s
        .create_tax_rate(name, rate_bps, is_default, is_inclusive)
        .unwrap();
    if let Some(mode) = rounding_mode {
        s.set_tax_rate_rounding_mode(&rate.id, mode).unwrap();
    }
    rate.id
}

fn create_product_with_tax_rate(
    s: &Store<'_>,
    sku: &str,
    name: &str,
    price_minor: i64,
    currency: Currency,
    rate_id: &str,
) -> String {
    let product = s
        .create_product(sku, name, money(price_minor, currency), None, None, 0, None)
        .unwrap();
    s.set_product_tax_rates(sku, &[rate_id.to_string()])
        .unwrap();
    product.id
}

// ── E1 Statutory Rounding Mode Override ───────────────────────────────

/// Test: Verify that a tax rate with statutory rounding mode overrides the store preference.
///
/// This is the core E1 ruling behavior: when a `tax_rates.rounding_mode` is set,
/// it outranks the `mode` argument passed to `effective_rounding_for_rate` for that rate's contribution.
#[test]
fn effective_rounding_for_rate_returns_statutory_when_present() {
    let conn = fresh();
    let s = store(&conn);

    // Create a tax rate with truncate rounding mode
    let rate_id = create_tax_rate_with_rounding(
        &s,
        "Statutory Truncate",
        1000,
        true,
        false,
        Some(RoundingMode::Truncate),
    );

    // Verify that effective_rounding_for_rate returns the statutory mode
    // even when preference is HalfUp
    let (effective, source) = s
        .effective_rounding_for_rate(&rate_id, RoundingMode::HalfUp)
        .unwrap();

    assert_eq!(effective, RoundingMode::Truncate);
    assert_eq!(source, "statutory");
}

/// Test: Verify that when no statutory rounding mode is set, the preference is used.
#[test]
fn effective_rounding_for_rate_falls_back_to_preference() {
    let conn = fresh();
    let s = store(&conn);

    // Create a tax rate without statutory rounding mode
    let rate_id = create_tax_rate_with_rounding(&s, "No Statutory", 1000, true, false, None);

    // Verify that effective_rounding_for_rate returns the preference
    let (effective, source) = s
        .effective_rounding_for_rate(&rate_id, RoundingMode::HalfUp)
        .unwrap();

    assert_eq!(effective, RoundingMode::HalfUp);
    assert_eq!(source, "preference");
}

/// Test: Verify that compute_sale_tax uses statutory rounding for each rate.
///
/// This tests the full integration: create a sale with a line that has a tax rate
/// with statutory rounding mode, and verify the breakdown JSON contains the
/// correct rounding and rounding_source.
#[test]
fn compute_sale_tax_respects_statutory_rounding_in_breakdown() {
    let conn = fresh();
    let s = store(&conn);

    let currency = idr();

    // Create a tax rate with statutory Truncate mode
    let rate_id = create_tax_rate_with_rounding(
        &s,
        "Stat Truncate",
        1000,
        true,
        false,
        Some(RoundingMode::Truncate),
    );

    // Assign it to a product
    let sku = "STAT-TRUNC-SKU";
    create_product_with_tax_rate(
        &s,
        sku,
        "Statutory Truncate Product",
        10000,
        currency,
        &rate_id,
    );

    // Create a sale with a line that should use this rate
    let mut sale = make_test_sale_with_line("line-001", sku, 10000, currency);

    // Compute tax with HalfUp preference (should be overridden by statutory Truncate)
    s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();

    // Verify the breakdown contains statutory rounding
    let line = &sale.lines[0];
    assert!(
        line.tax_breakdown_json.is_some(),
        "breakdown must be present"
    );

    let breakdown: Vec<serde_json::Value> =
        serde_json::from_str(line.tax_breakdown_json.as_ref().unwrap()).unwrap();

    assert_eq!(breakdown.len(), 1, "should have one rate in breakdown");
    assert_eq!(
        breakdown[0]["rounding"], "truncate",
        "rounding should be truncate from statutory"
    );
    assert_eq!(
        breakdown[0]["rounding_source"], "statutory",
        "rounding_source should be statutory"
    );
}

/// Test: Verify mixed rounding modes in a single line with multiple rates.
///
/// A line can have multiple tax rates (e.g., state + local). Each rate can have
/// its own statutory rounding mode, and each should be respected independently.
#[test]
fn compute_sale_tax_handles_mixed_statutory_modes_per_line() {
    let conn = fresh();
    let s = store(&conn);

    let currency = idr();

    // Create two rates: one with statutory Truncate, one with statutory HalfUp
    let rate_truncate = create_tax_rate_with_rounding(
        &s,
        "Rate Truncate",
        500,
        false,
        false,
        Some(RoundingMode::Truncate),
    );
    let rate_halfup = create_tax_rate_with_rounding(
        &s,
        "Rate HalfUp",
        500,
        false,
        false,
        Some(RoundingMode::HalfUp),
    );

    // Assign both to the same product (multi-rate scenario)
    let sku = "MULTI-RATE-SKU";
    s.create_product(
        sku,
        "Multi Rate Product",
        money(10000, currency),
        None,
        None,
        0,
        None,
    )
    .unwrap();
    s.set_product_tax_rates(sku, &[rate_truncate.clone(), rate_halfup.clone()])
        .unwrap();

    // Create a sale
    let mut sale = make_test_sale_with_line("line-002", sku, 10000, currency);

    // Compute tax with Truncate preference (both rates should use their statutory modes)
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();

    // Verify breakdown has both rates with their respective statutory modes
    let line = &sale.lines[0];
    assert!(line.tax_breakdown_json.is_some());

    let breakdown: Vec<serde_json::Value> =
        serde_json::from_str(line.tax_breakdown_json.as_ref().unwrap()).unwrap();

    assert_eq!(breakdown.len(), 2, "should have two rates");

    // Find each rate's breakdown entry
    let truncate_entry = breakdown
        .iter()
        .find(|r| r["rate_id"] == rate_truncate)
        .expect("truncate rate should be in breakdown");
    let halfup_entry = breakdown
        .iter()
        .find(|r| r["rate_id"] == rate_halfup)
        .expect("halfup rate should be in breakdown");

    assert_eq!(truncate_entry["rounding"], "truncate");
    assert_eq!(truncate_entry["rounding_source"], "statutory");
    assert_eq!(halfup_entry["rounding"], "half_up");
    assert_eq!(halfup_entry["rounding_source"], "statutory");
}

/// Test: Verify that when a rate has NO statutory mode, it uses the preference.
#[test]
fn compute_sale_tax_uses_preference_when_no_statutory_mode() {
    let conn = fresh();
    let s = store(&conn);

    let currency = idr();

    // Create a rate WITHOUT statutory rounding mode
    let rate_id = create_tax_rate_with_rounding(&s, "No Statutory", 1000, true, false, None);

    let sku = "NO-STAT-SKU";
    create_product_with_tax_rate(&s, sku, "No Statutory Product", 10000, currency, &rate_id);

    let mut sale = make_test_sale_with_line("line-003", sku, 10000, currency);

    // Compute with HalfUp preference
    s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();

    let line = &sale.lines[0];
    assert!(line.tax_breakdown_json.is_some());

    let breakdown: Vec<serde_json::Value> =
        serde_json::from_str(line.tax_breakdown_json.as_ref().unwrap()).unwrap();

    assert_eq!(breakdown[0]["rounding"], "half_up");
    assert_eq!(breakdown[0]["rounding_source"], "preference");
}

// ── Lua Override Integration ──────────────────────────────────────────

/// Test: Verify Lua override respects statutory rounding of the winning rate.
///
/// When a Lua plugin provides an override for a SKU, the tax is computed using
/// the override's rate, but the rounding should still come from the winning
/// rate's statutory directive (D89-1 Option B).
#[test]
fn lua_override_uses_winning_rate_statutory_rounding() {
    let conn = fresh();
    let s = store(&conn);

    let currency = idr();

    // Create a rate with statutory Truncate mode
    let rate_id = create_tax_rate_with_rounding(
        &s,
        "Override Base",
        1000,
        false,
        false,
        Some(RoundingMode::Truncate),
    );

    let sku = "LUA-OVERRIDE-SKU";
    create_product_with_tax_rate(&s, sku, "Lua Override Product", 10000, currency, &rate_id);

    let mut sale = make_test_sale_with_line("line-004", sku, 10000, currency);

    // Lua override: 1500 bps, exclusive
    let lua_overrides = vec![(sku.to_string(), 1500, false)];

    // Compute with HalfUp preference, but statutory Truncate should win
    s.compute_sale_tax(&mut sale, &lua_overrides, RoundingMode::HalfUp)
        .unwrap();

    let line = &sale.lines[0];
    assert!(line.tax_breakdown_json.is_some());

    let breakdown: Vec<serde_json::Value> =
        serde_json::from_str(line.tax_breakdown_json.as_ref().unwrap()).unwrap();

    assert_eq!(breakdown.len(), 1);
    assert_eq!(breakdown[0]["rate_bps"], 1500, "should use override rate");
    assert_eq!(
        breakdown[0]["is_inclusive"], false,
        "should use override inclusive"
    );
    assert_eq!(
        breakdown[0]["rate_source"], "lua_override",
        "should mark as lua_override"
    );
    assert_eq!(
        breakdown[0]["rounding"], "truncate",
        "should use statutory Truncate"
    );
    assert_eq!(breakdown[0]["rounding_source"], "statutory");
}

// ── Edge Cases ───────────────────────────────────────────────────────

/// Test: Verify empty lua_overrides slice doesn't break tax computation.
#[test]
fn compute_sale_tax_with_empty_lua_overrides() {
    let conn = fresh();
    let s = store(&conn);

    let currency = idr();

    let rate_id = create_tax_rate_with_rounding(&s, "Empty Override", 1000, true, false, None);

    let sku = "EMPTY-OVERRIDE-SKU";
    create_product_with_tax_rate(&s, sku, "Empty Override", 10000, currency, &rate_id);

    let mut sale = make_test_sale_with_line("line-005", sku, 10000, currency);

    // Empty overrides
    let lua_overrides: Vec<(String, i64, bool)> = vec![];

    let result = s.compute_sale_tax(&mut sale, &lua_overrides, RoundingMode::HalfUp);
    assert!(result.is_ok(), "empty overrides should not cause error");
}
