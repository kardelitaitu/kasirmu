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
        currency,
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
            sale_id: String::default(), // will be set by create_sale
            sku: sku.to_string(),
            qty: 1,
            unit_price: money(line_total_minor, currency),
            line_total: money(line_total_minor, currency),
            line_position: 1,
            tax_amount: money(0, currency),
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
        breakdown[0]["is_inclusive"].as_bool(),
        Some(false),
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

/// AGENT3-1953-LUA-DUP-OVERRIDE-01: overrides are produced per cart line
/// but consumed per SKU (first match), so two same-SKU lines whose plugin
/// verdicts differ would silently tax both at the first verdict. Conflicting
/// duplicates must refuse in the pre-pass, leaving the sale unmutated;
/// identical duplicates are the normal duplicate-SKU cart shape and stay
/// accepted.
#[test]
fn conflicting_duplicate_lua_overrides_refuse_identical_ones_apply() {
    let conn = fresh();
    let s = store(&conn);
    let sku = "DUP-OVERRIDE-SKU";
    for conflicting in [
        vec![
            (sku.to_string(), 1000, false),
            (sku.to_string(), 1500, false),
        ],
        vec![
            (sku.to_string(), 1000, false),
            (sku.to_string(), 1000, true),
        ],
    ] {
        let mut sale = make_test_sale_with_line("line-dup", sku, 10000, idr());
        let err = s
            .compute_sale_tax(&mut sale, &conflicting, RoundingMode::HalfUp)
            .unwrap_err();
        assert!(
            matches!(
                err,
                crate::CoreError::Validation {
                    field: "lua_overrides",
                    ..
                }
            ),
            "conflicting duplicates must refuse, got {err:?}"
        );
        assert_eq!(sale.lines[0].tax_amount.minor_units, 0, "sale unmutated");
        assert!(sale.lines[0].tax_breakdown_json.is_none());
    }
    let mut sale = make_test_sale_with_line("line-dup-ok", sku, 10000, idr());
    let identical = vec![
        (sku.to_string(), 1000, false),
        (sku.to_string(), 1000, false),
    ];
    s.compute_sale_tax(&mut sale, &identical, RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale.lines[0].tax_amount.minor_units, 1000);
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

// ── Wave-2 money cluster: charge refusals, overflow doors, fallthrough ──

/// A negative tip/service charge is refused at the tax boundary, and the
/// refusal must leave the hand-built `Sale` exactly as it arrived: the
/// caller still owns it and may correct the charge and retry, so a
/// half-taxed sale (line tax stamped, exclusive tax already folded into
/// `total`) would double-count on the retry. Same pre-pass contract the
/// negative-line-total and Lua-bps refusals already document.
#[test]
fn negative_charge_refusal_leaves_the_sale_unmutated() {
    for field in ["tip_minor", "service_charge_minor"] {
        let conn = fresh();
        let s = store(&conn);
        create_tax_rate_with_rounding(&s, "VAT 10%", 1000, true, false, None);
        let currency = idr();
        let mut sale = make_test_sale_with_line("line-neg-charge", "SKU-NEG", 10_000, currency);
        if field == "tip_minor" {
            sale.tip_minor = -1;
        } else {
            sale.service_charge_minor = -1;
        }

        let err = s
            .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
            .unwrap_err();
        assert!(
            matches!(err, crate::CoreError::Validation { field: f, .. } if f == field),
            "{field}: expected Validation on {field}, got {err:?}"
        );
        assert_eq!(sale.total.minor_units, 10_000, "{field}: total untouched");
        assert_eq!(sale.subtotal.minor_units, 10_000, "{field}");
        assert_eq!(sale.tax_total.minor_units, 0, "{field}");
        assert_eq!(sale.lines[0].tax_amount.minor_units, 0, "{field}");
        assert!(sale.lines[0].tax_breakdown_json.is_none(), "{field}");
        assert!(sale.lines[0].tax_rate_id.is_none(), "{field}");
    }
}

/// The two charge-overflow doors: tip + service itself, and folding a
/// fitting charge sum into a near-maximum total. Both refuse as
/// Validation on `total` rather than wrapping the collectible amount.
#[test]
fn charge_overflow_doors_refuse_as_validation() {
    // tip + service overflows before it ever reaches the total.
    let conn = fresh();
    let s = store(&conn);
    let mut sale = make_test_sale_with_line("line-chg-of", "SKU-CHG", 10_000, idr());
    sale.tip_minor = i64::MAX;
    sale.service_charge_minor = 1;
    let err = s
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(err, crate::CoreError::Validation { field: "total", .. }),
        "tip+service overflow: got {err:?}"
    );

    // Charges fit, but total + charges does not.
    let conn = fresh();
    let s = store(&conn);
    let mut sale = make_test_sale_with_line("line-chg-of2", "SKU-CHG", 10_000, idr());
    sale.total = money(i64::MAX - 10, idr());
    sale.tip_minor = 100;
    let err = s
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(err, crate::CoreError::Validation { field: "total", .. }),
        "total+charges overflow: got {err:?}"
    );
}

/// Exclusive tax that fits on its own still refuses when folding it into
/// the sale total would overflow (TAX-06 correction door).
#[test]
fn exclusive_tax_total_overflow_refuses_as_validation() {
    let conn = fresh();
    let s = store(&conn);
    create_tax_rate_with_rounding(&s, "VAT 10%", 1000, true, false, None);
    let mut sale = make_test_sale_with_line("line-excl-of", "SKU-EXCL", 10_000, idr());
    sale.total = money(i64::MAX - 10, idr());

    let err = s
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(err, crate::CoreError::Validation { field: "total", .. }),
        "expected Validation on total, got {err:?}"
    );
}

/// Unlike money must never be summed: a line denominated in a different
/// currency than the sale refuses on both the DB-rate arm and the Lua
/// override arm, including when a clean first line precedes it.
#[test]
fn mixed_currency_lines_refuse_instead_of_summing_unlike_tax() {
    let usd = Currency::from_str("USD").unwrap();

    // Single line, DB arm: line currency != sale currency.
    let conn = fresh();
    let s = store(&conn);
    create_tax_rate_with_rounding(&s, "VAT 10%", 1000, true, false, None);
    let mut sale = make_test_sale_with_line("line-mix-db", "SKU-MIX", 10_000, idr());
    sale.lines[0].line_total = money(10_000, usd);
    let err = s
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(err, crate::CoreError::Validation { field: "tax", .. }),
        "DB arm mixed currency: got {err:?}"
    );

    // Single line, Lua arm.
    let conn = fresh();
    let s = store(&conn);
    let mut sale = make_test_sale_with_line("line-mix-lua", "SKU-MIX", 10_000, idr());
    sale.lines[0].line_total = money(10_000, usd);
    let err = s
        .compute_sale_tax(
            &mut sale,
            &[("SKU-MIX".to_string(), 1000, false)],
            RoundingMode::HalfUp,
        )
        .unwrap_err();
    assert!(
        matches!(err, crate::CoreError::Validation { field: "tax", .. }),
        "Lua arm mixed currency: got {err:?}"
    );

    // Two lines, the second foreign: the first line taxes cleanly, then
    // the foreign line refuses instead of joining the sale tax total.
    let conn = fresh();
    let s = store(&conn);
    let mut sale = make_test_sale_with_line("line-mix-a", "SKU-A", 10_000, idr());
    let mut second = sale.lines[0].clone();
    second.id = "line-mix-b".to_string();
    second.sku = "SKU-B".to_string();
    second.line_position = 2;
    // Keep the second line in the sale currency so its line_tax succeeds;
    // flip only via a Lua override is not possible, so this arm pins the
    // DB accumulation with a default rate and a foreign second line whose
    // line_tax refusal is itself the unlike-money guard.
    sale.lines.push(second);
    sale.line_count = 2;
    create_tax_rate_with_rounding(&s, "VAT 10%", 1000, true, false, None);
    sale.lines[1].line_total = money(10_000, usd);
    let err = s
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(err, crate::CoreError::Validation { field: "tax", .. }),
        "second-line mixed currency: got {err:?}"
    );
}

/// Cart-tax accumulation overflow: each line's tax is bounded by the
/// numerator ceiling, so the guard is only reachable across many lines.
/// At the bps ceiling one 9e12 line yields 9e14 tax; 10_300 such lines
/// cross i64::MAX and must refuse rather than wrap to a negative preview.
#[test]
fn cart_tax_accumulation_overflow_refuses_as_validation() {
    let conn = fresh();
    let s = store(&conn);
    create_tax_rate_with_rounding(
        &s,
        "Ceiling rate",
        crate::db::tax::MAX_TAX_RATE_BPS,
        true,
        false,
        None,
    );
    let lines: Vec<CartLineTaxInput> = (0..10_300)
        .map(|_| CartLineTaxInput {
            sku: "SKU-CART-OF".to_string(),
            qty: 9_000_000_000_000,
            unit_price_minor: 1,
        })
        .collect();

    let err = s
        .compute_cart_tax(&lines, idr(), RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(err, crate::CoreError::Validation { field: "tax", .. }),
        "expected Validation on tax, got {err:?}"
    );
}

/// An assigned rate that is no longer active (archived after assignment,
/// or a legacy junction row) must not zero the line's tax: resolution
/// falls through product → category → default exactly as if that level
/// had no usable rate.
#[test]
fn inactive_assigned_rates_fall_through_to_the_default() {
    let conn = fresh();
    let s = store(&conn);
    create_tax_rate_with_rounding(&s, "Default 5%", 500, true, false, None);

    // Product level: assigned rate deactivated after assignment.
    let product_rate = create_tax_rate_with_rounding(&s, "Product 10%", 1000, false, false, None);
    create_product_with_tax_rate(&s, "SKU-FALL", "Fallthrough", 10_000, idr(), &product_rate);
    conn.execute(
        "UPDATE tax_rates SET is_active = 0 WHERE id = ?1",
        rusqlite::params![product_rate],
    )
    .unwrap();

    let mut sale = make_test_sale_with_line("line-fall", "SKU-FALL", 10_000, idr());
    s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(
        sale.tax_total.minor_units, 500,
        "inactive product rate falls through to the 5% default, not to zero"
    );

    // Category level: same fallthrough one level down.
    let conn = fresh();
    let s = store(&conn);
    create_tax_rate_with_rounding(&s, "Default 5%", 500, true, false, None);
    let cat_rate = create_tax_rate_with_rounding(&s, "Category 8%", 800, false, false, None);
    s.create_category("cat-fall", "Beverages", "#fff", "")
        .unwrap();
    s.set_category_tax_rates("cat-fall", std::slice::from_ref(&cat_rate))
        .unwrap();
    let product = s
        .create_product(
            "SKU-CAT-FALL",
            "Cat Fallthrough",
            money(10_000, idr()),
            Some("cat-fall"),
            None,
            0,
            None,
        )
        .unwrap();
    let _ = product;
    conn.execute(
        "UPDATE tax_rates SET is_active = 0 WHERE id = ?1",
        rusqlite::params![cat_rate],
    )
    .unwrap();

    let mut sale = make_test_sale_with_line("line-cat-fall", "SKU-CAT-FALL", 10_000, idr());
    s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(
        sale.tax_total.minor_units, 500,
        "inactive category rate falls through to the 5% default, not to zero"
    );
}
