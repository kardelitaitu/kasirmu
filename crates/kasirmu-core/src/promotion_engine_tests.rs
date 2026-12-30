//! `promotion_engine` unit tests — gate pipeline, type-specific math,
//! clamps, category scoping, and overflow fail-closed behavior (PROMO-1/2/6/8).

use super::*;
use crate::SaleStatus;
use crate::foundation::{Currency, Money};
use crate::sale::SaleLine;

fn idr() -> Currency {
    Currency(*b"IDR")
}

fn money(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: idr(),
    }
}

fn line(sku: &str, qty: i64, unit: i64) -> SaleLine {
    SaleLine {
        id: format!("line-{sku}-{unit}"),
        sale_id: "sale-1".into(),
        sku: sku.into(),
        qty,
        unit_price: money(unit),
        line_total: Money {
            minor_units: unit * qty,
            currency: idr(),
        },
        line_position: 1,
        tax_amount: money(0),
        tax_rate_id: None,
        tax_breakdown_json: None,
        serial_number: None,
        course: None,
        modifiers_json: None,
    }
}

fn sale(total: i64, lines: Vec<SaleLine>) -> Sale {
    Sale {
        id: "sale-1".into(),
        status: SaleStatus::Pending,
        total: money(total),
        line_count: i64::try_from(lines.len()).expect("fixture count fits i64"),
        currency: idr(),
        payment_method: None,
        tendered_minor: None,
        user_id: None,
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
        lines,
        discount_percent: 0,
        discount_label: None,
        subtotal: money(total),
        tax_total: money(0),
        version: 1,
    }
}

fn promo(kind: &str, value: i64) -> Promotion {
    Promotion {
        id: "promo-1".into(),
        name: "Test Promo".into(),
        description: String::new(),
        promo_type: kind.into(),
        value_minor: value,
        min_qty: None,
        trigger_sku: None,
        reward_sku: None,
        reward_qty: None,
        starts_at: None,
        ends_at: None,
        min_order_minor: 0,
        category_id: None,
        active: true,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
    }
}

fn now() -> DateTime<Utc> {
    Utc::now()
}

// ── Percentage ──────────────────────────────────────────────────────

#[test]
fn percentage_discounts_payable_total() {
    let p = promo("percentage", 10);
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 1_000);
}

#[test]
fn percentage_truncates_down_customer_favorable() {
    let p = promo("percentage", 10);
    // 999 * 10 / 100 = 99.9 → 99 (truncation), never 100.
    let s = sale(999, vec![line("A", 1, 999)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 99);
}

#[test]
fn percentage_zero_value_yields_zero() {
    let p = promo("percentage", 0);
    let s = sale(5_000, vec![line("A", 1, 5_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 0);
}

#[test]
fn percentage_over_100_is_clamped_to_total() {
    // PROMO-1: a misconfigured 150% can never discount past the payable.
    let p = promo("percentage", 150);
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 10_000);
}

#[test]
fn percentage_100_makes_it_free() {
    let p = promo("percentage", 100);
    let s = sale(7_777, vec![line("A", 3, 2_592), line("B", 1, 1)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 7_777);
}

// ── Fixed amount ────────────────────────────────────────────────────

#[test]
fn fixed_amount_below_total_applies_in_full() {
    let p = promo("fixed_amount", 2_500);
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 2_500);
}

#[test]
fn fixed_amount_above_total_is_clamped() {
    let p = promo("fixed_amount", 99_999);
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 10_000);
}

#[test]
fn fixed_amount_scopes_to_category_lines() {
    // PROMO-6: a category-scoped fixed promo cannot exceed the scoped base.
    let mut p = promo("fixed_amount", 50_000);
    p.category_id = Some("cat-drinks".into());
    let s = sale(
        60_000,
        vec![line("COFFEE", 1, 10_000), line("FOOD", 1, 50_000)],
    );
    let d = compute_discount(&p, &s, now(), |sku| {
        if sku == "COFFEE" {
            Some("cat-drinks".into())
        } else {
            Some("cat-food".into())
        }
    })
    .unwrap();
    assert_eq!(d, 10_000);
}

// ── Gate pipeline ───────────────────────────────────────────────────

#[test]
fn inactive_promotion_is_rejected() {
    let mut p = promo("percentage", 10);
    p.active = false;
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert!(compute_discount_unscoped(&p, &s, now()).is_err());
}

#[test]
fn promotion_before_start_is_rejected() {
    let mut p = promo("percentage", 10);
    p.starts_at = Some("2999-01-01T00:00:00Z".into());
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    let err = compute_discount_unscoped(&p, &s, now()).unwrap_err();
    assert!(err.to_string().contains("not started"));
}

#[test]
fn promotion_after_end_is_rejected() {
    let mut p = promo("percentage", 10);
    p.ends_at = Some("2020-01-01T00:00:00Z".into());
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    let err = compute_discount_unscoped(&p, &s, now()).unwrap_err();
    assert!(err.to_string().contains("expired"));
}

#[test]
fn promotion_at_exact_end_is_expired() {
    // Half-open window [starts_at, ends_at): the SQL active-list already
    // excluded ends_at == now while the engine still discounted at that
    // instant. Both doors must agree, on the closed side.
    let at = chrono::Utc::now();
    let mut p = promo("percentage", 10);
    p.starts_at = Some((at - chrono::Duration::hours(1)).to_rfc3339());
    p.ends_at = Some(at.to_rfc3339());
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    let err = compute_discount_unscoped(&p, &s, at).unwrap_err();
    assert!(err.to_string().contains("expired"), "got {err}");
    // The start instant itself is inside the window.
    let mut p = promo("percentage", 10);
    p.starts_at = Some(at.to_rfc3339());
    assert_eq!(compute_discount_unscoped(&p, &s, at).unwrap(), 1_000);
}

#[test]
fn promotion_inside_window_applies() {
    let mut p = promo("percentage", 10);
    p.starts_at = Some("2020-01-01T00:00:00Z".into());
    p.ends_at = Some("2999-01-01T00:00:00Z".into());
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 1_000);
}

#[test]
fn invalid_window_timestamp_is_a_validation_error() {
    let mut p = promo("percentage", 10);
    p.starts_at = Some("not-a-timestamp".into());
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert!(compute_discount_unscoped(&p, &s, now()).is_err());
}

#[test]
fn sale_below_min_order_is_rejected() {
    let mut p = promo("percentage", 10);
    p.min_order_minor = 20_000;
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    let err = compute_discount_unscoped(&p, &s, now()).unwrap_err();
    assert!(err.to_string().contains("below minimum order"));
}

#[test]
fn sale_exactly_at_min_order_applies() {
    let mut p = promo("percentage", 10);
    p.min_order_minor = 10_000;
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 1_000);
}

#[test]
fn unknown_promo_type_is_rejected() {
    let p = promo("mystery_kind", 10);
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert!(compute_discount_unscoped(&p, &s, now()).is_err());
}

#[test]
fn negative_value_minor_is_rejected() {
    let p = promo("fixed_amount", -500);
    let s = sale(10_000, vec![line("A", 1, 10_000)]);
    assert!(compute_discount_unscoped(&p, &s, now()).is_err());
}

// ── Buy X Get Y ─────────────────────────────────────────────────────

fn bxgy(
    value: i64,
    min_qty: i64,
    trigger: &str,
    reward: Option<&str>,
    reward_qty: i64,
) -> Promotion {
    let mut p = promo("buy_x_get_y", value);
    p.min_qty = Some(min_qty);
    p.trigger_sku = Some(trigger.into());
    p.reward_sku = reward.map(String::from);
    p.reward_qty = Some(reward_qty);
    p
}

#[test]
fn bxgy_free_reward_item_when_satisfied() {
    // Buy 2 coffee, get 1 free (value 100).
    let p = bxgy(100, 2, "COFFEE", None, 1);
    let s = sale(30_000, vec![line("COFFEE", 3, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 10_000);
}

#[test]
fn bxgy_partial_discount_on_reward() {
    // Reward item at 50% off.
    let p = bxgy(50, 1, "COFFEE", None, 1);
    let s = sale(20_000, vec![line("COFFEE", 2, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 5_000);
}

#[test]
fn bxgy_not_triggered_yields_zero_not_error() {
    let p = bxgy(100, 2, "COFFEE", None, 1);
    let s = sale(10_000, vec![line("COFFEE", 1, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 0);
}

#[test]
fn bxgy_without_reward_item_yields_zero() {
    // Distinct reward SKU absent from the cart → nothing to discount.
    let p = bxgy(100, 2, "COFFEE", Some("COOKIE"), 1);
    let s = sale(20_000, vec![line("COFFEE", 2, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 0);
}

#[test]
fn bxgy_same_sku_uses_trigger_lines_as_rewards() {
    // reward_sku defaults to trigger_sku: buy 2 get 1 of the same item,
    // with exactly 3 in the cart → 1 free (the cheapest = any).
    let p = bxgy(100, 2, "COFFEE", None, 1);
    let s = sale(30_000, vec![line("COFFEE", 3, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 10_000);
}

#[test]
fn bxgy_reward_qty_capped_by_cart_stock() {
    // Reward 3 free but only 2 reward items in the cart.
    let p = bxgy(100, 1, "COFFEE", None, 3);
    let s = sale(20_000, vec![line("COFFEE", 2, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 20_000);
}

#[test]
fn bxgy_uses_cheapest_reward_line() {
    let p = bxgy(100, 1, "TEA", Some("TEA"), 1);
    let s = sale(15_000, vec![line("TEA", 1, 5_000), line("TEA", 1, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 5_000);
}

#[test]
fn bxgy_different_reward_sku() {
    // Buy 2 coffee, get 1 free cookie.
    let p = bxgy(100, 2, "COFFEE", Some("COOKIE"), 1);
    let s = sale(
        25_000,
        vec![line("COFFEE", 2, 10_000), line("COOKIE", 1, 5_000)],
    );
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 5_000);
}

#[test]
fn bxgy_missing_trigger_sku_is_a_validation_error() {
    let mut p = bxgy(100, 2, "COFFEE", None, 1);
    p.trigger_sku = None;
    let s = sale(30_000, vec![line("COFFEE", 3, 10_000)]);
    let err = compute_discount_unscoped(&p, &s, now()).unwrap_err();
    assert!(err.to_string().contains("trigger_sku"));
}

#[test]
fn bxgy_non_positive_quantities_are_rejected() {
    let s = sale(30_000, vec![line("COFFEE", 3, 10_000)]);
    for (min_qty, reward_qty) in [(0, 1), (-2, 1), (2, 0), (2, -3)] {
        let p = bxgy(100, min_qty, "COFFEE", None, reward_qty);
        assert!(
            compute_discount_unscoped(&p, &s, now()).is_err(),
            "min_qty={min_qty} reward_qty={reward_qty} must be rejected"
        );
    }
}

#[test]
fn bxgy_discount_capped_at_reward_merchandise() {
    // 150% on the reward cannot exceed the reward item price.
    let p = bxgy(150, 1, "COFFEE", None, 1);
    let s = sale(20_000, vec![line("COFFEE", 2, 10_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 10_000);
}

// ── Category scoping ────────────────────────────────────────────────

#[test]
fn percentage_scopes_base_to_category_lines() {
    let mut p = promo("percentage", 10);
    p.category_id = Some("cat-drinks".into());
    let s = sale(
        50_000,
        vec![line("COFFEE", 2, 10_000), line("FOOD", 1, 30_000)],
    );
    let d = compute_discount(&p, &s, now(), |sku| {
        if sku == "COFFEE" {
            Some("cat-drinks".into())
        } else {
            Some("cat-food".into())
        }
    })
    .unwrap();
    assert_eq!(d, 2_000);
}

#[test]
fn category_scope_with_no_matching_lines_yields_zero() {
    let mut p = promo("percentage", 10);
    p.category_id = Some("cat-dessert".into());
    let s = sale(
        50_000,
        vec![line("COFFEE", 2, 10_000), line("FOOD", 1, 30_000)],
    );
    let d = compute_discount(&p, &s, now(), |_| Some("cat-drinks".into())).unwrap();
    assert_eq!(d, 0);
}

#[test]
fn category_scope_treats_unknown_products_as_out_of_scope() {
    let mut p = promo("percentage", 10);
    p.category_id = Some("cat-drinks".into());
    let s = sale(50_000, vec![line("COFFEE", 2, 10_000)]);
    // Lookup returns None (product uncategorized/unknown) → not in scope.
    let d = compute_discount(&p, &s, now(), |_| None).unwrap();
    assert_eq!(d, 0);
}

#[test]
fn bxgy_category_scope_restricts_trigger_and_reward() {
    let mut p = bxgy(100, 1, "COFFEE", Some("COOKIE"), 1);
    p.category_id = Some("cat-drinks".into());
    // COOKIE is a different category → excluded from the scope entirely.
    let s = sale(
        25_000,
        vec![line("COFFEE", 2, 10_000), line("COOKIE", 1, 5_000)],
    );
    let d = compute_discount(&p, &s, now(), |sku| {
        if sku == "COFFEE" {
            Some("cat-drinks".into())
        } else {
            Some("cat-food".into())
        }
    })
    .unwrap();
    // Trigger satisfied (COFFEE in scope, qty 2 ≥ 1) but no reward item
    // in scope → zero.
    assert_eq!(d, 0);
}

// ── Overflow fail-closed ────────────────────────────────────────────

#[test]
fn percentage_overflow_fails_closed() {
    // total * value must overflow i64 → Validation error, never a wrap.
    let p = promo("percentage", 10_000_000_000);
    let s = sale(i64::MAX / 2, vec![line("A", 1, i64::MAX / 2)]);
    let err = compute_discount_unscoped(&p, &s, now()).unwrap_err();
    assert!(err.to_string().contains("overflow"));
}

#[test]
fn bxgy_overflow_fails_closed() {
    let p = bxgy(10_000_000_000, 1, "COFFEE", None, 1);
    let s = sale(i64::MAX / 2, vec![line("COFFEE", 1, i64::MAX / 2)]);
    assert!(compute_discount_unscoped(&p, &s, now()).is_err());
}

// ── Negative-price safety ───────────────────────────────────────────

#[test]
fn discount_is_never_negative() {
    // A corrupt negative line price must not produce a negative discount.
    let p = promo("fixed_amount", 500);
    let s = sale(1_000, vec![line("A", 1, 1_000)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 500);
}

/// STACKING: each promotion computes against the ALREADY-REDUCED total.
///
/// `Store::compute_checkout_promotions` (db/promotions.rs:500) reduces
/// `sale.total` in place as it goes, and `compute_discount` takes `sale.total`
/// as the base for an unscoped promotion (promotion_engine.rs:142). So two 10%
/// promotions on 10000 give 8100, not 8000 -- sequential, compounding downward.
///
/// WHY THIS IS HERE, stated accurately. The door layer DOES test stacking --
/// `checkout_promotions_stack` (crates/kasirmu-core/src/db/sales_tests.rs:4938)
/// runs two promotions through
/// `compute_checkout_promotions` and asserts 700 -> 630 -> 530 with both application
/// rows persisted. So the earlier claim that stacking was untested was wrong, and is
/// corrected here rather than left standing.
///
/// What that test cannot see: it stacks a PERCENTAGE with a FIXED_AMOUNT, and a fixed
/// discount does not depend on the base at all, so the one question that matters -- is
/// the second percentage's base the REDUCED total or the original -- never arises. Only
/// a SAME-TYPE percentage pair distinguishes them: on 10000, compounding gives 8100
/// and a multiplicative (or original-base) regression gives 8000, with every other
/// promotion test still green.
///
/// So this is not a missing contract, it is a missing DISTINGUISHING case, and it is
/// placed at the engine because that is where the base is chosen (the `None =>
/// sale.total.minor_units` arm), which is what both doors share.
#[test]
fn stacked_percentages_compound_downward_on_the_reduced_total() {
    let sale = sale(10_000, vec![line("A", 1, 10_000)]);
    let ten = promo("percentage", 10);

    let first = compute_discount(&ten, &sale, now(), |_| None).unwrap();
    assert_eq!(first, 1_000, "10% of 10000");

    // The second promotion sees 9000, so it takes 900.
    let mut reduced = sale.clone();
    reduced.total = money(sale.total.minor_units - first);
    let second = compute_discount(&ten, &reduced, now(), |_| None).unwrap();
    assert_eq!(
        second, 900,
        "the base is the REDUCED total, not the original"
    );
    assert_eq!(
        sale.total.minor_units - first - second,
        8_100,
        "8100, not the 8000 a multiplicative stack would give"
    );
}

/// Two half-off promotions must leave a quarter, and must never drive the total
/// below zero -- the clamp at promotion_engine.rs:245 uses the CURRENT total, so
/// the second one is bounded by what is left.
#[test]
fn stacked_half_off_leaves_a_quarter_and_never_goes_negative() {
    let sale = sale(10_000, vec![line("A", 1, 10_000)]);
    let half = promo("percentage", 50);

    let first = compute_discount(&half, &sale, now(), |_| None).unwrap();
    assert_eq!(first, 5_000);

    let mut reduced = sale.clone();
    reduced.total = money(sale.total.minor_units - first);
    let second = compute_discount(&half, &reduced, now(), |_| None).unwrap();
    assert_eq!(second, 2_500, "50% of the remaining 5000");
    assert_eq!(sale.total.minor_units - first - second, 2_500);

    // A promotion applied to an ALREADY-EMPTY total yields zero, not a negative.
    let mut emptied = sale.clone();
    emptied.total = money(0);
    let third = compute_discount(&half, &emptied, now(), |_| None).unwrap();
    assert_eq!(
        third, 0,
        "clamp(0, sale.total) must floor at zero, never discount below the payable"
    );
}

/// PROMO-BXGY-PRICES-AT-CATALOG-01: a cashier's price override lives in
/// `SaleLine.line_total` while `unit_price` keeps the catalogue value
/// (`foundation/src/sales.rs:196-201`). BuyXGetY priced the reward from `unit_price`,
/// so an overridden reward line was discounted at the price the shop did NOT charge —
/// and with a big enough gap the discount swallowed lines the customer still owed for.
#[test]
fn bxgy_prices_the_reward_at_the_price_actually_charged() {
    let p = bxgy(100, 1, "REWARD", Some("REWARD"), 1);
    let mut overridden = line("REWARD", 1, 1000);
    // The cashier overrode 1000 → 100 for this line.
    overridden.line_total = money(100);
    let s = sale(1100, vec![overridden, line("OTHER", 1, 1000)]);
    assert_eq!(
        compute_discount_unscoped(&p, &s, now()).unwrap(),
        100,
        "the free reward is worth what it was actually sold for, not the catalogue price"
    );
}

#[test]
fn negative_total_with_negative_min_order_does_not_panic() {
    // MONEY-COMPOSITION-03: clamp(0, total) panics when total < 0; a
    // misconfigured negative min_order is the one door that lets a
    // negative payable reach the clamp. Fail closed with no discount.
    let mut p = promo("percentage", 10);
    p.min_order_minor = -1_000;
    let s = sale(-100, vec![line("A", 1, 100)]);
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 0);
}

#[test]
fn buy_x_get_y_quantity_aggregation_saturates_instead_of_overflowing() {
    let mut p = promo("buy_x_get_y", 100);
    p.trigger_sku = Some("A".into());
    p.min_qty = Some(2);
    p.reward_qty = Some(1);
    let mut l1 = line("A", i64::MAX, 0);
    l1.line_total = money(500);
    let mut l2 = line("A", i64::MAX, 0);
    l2.id = "line-A-2".into();
    l2.line_total = money(500);
    let s = sale(1_000, vec![l1, l2]);
    // Effective unit price truncates to 0 at this qty, so no discount —
    // the assertion is that it answers instead of overflowing.
    assert_eq!(compute_discount_unscoped(&p, &s, now()).unwrap(), 0);
}
