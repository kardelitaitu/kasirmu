//! Sibling unit tests for `sales.rs` (AGENTS.md: no tests in production files).
//!
//! Moved here with the types from `modules/sales/src/models_tests.rs`; the assertions are
//! unchanged, and `foundation::` paths became `crate::` because a crate cannot name itself by path.

use super::*;

use crate::{Cart, CartLine, Percentage, Sku};

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn cart_with_two_lines() -> Cart {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("COFFEE"),
        2,
        Money {
            minor_units: 350,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.add_line(CartLine::new(
        Sku::new("CAKE"),
        1,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    cart
}

// ── Sale::from_cart ───────────────────────────────────────────

#[test]
fn sale_from_cart_builds_lines_and_totals() {
    let sale = Sale::from_cart(&cart_with_two_lines()).unwrap();

    assert_eq!(sale.status, SaleStatus::Pending);
    assert_eq!(sale.currency, usd());
    assert_eq!(sale.line_count, 2);
    // 2 × 350 + 1 × 500 = 1200
    assert_eq!(sale.total.minor_units, 1200);
    assert_eq!(sale.lines.len(), 2);
    assert_eq!(sale.lines[0].sku, "COFFEE");
    assert_eq!(sale.lines[0].qty, 2);
    assert_eq!(sale.lines[0].line_position, 1);
    assert_eq!(sale.lines[0].unit_price.minor_units, 350);
    assert_eq!(sale.lines[0].line_total.minor_units, 700);
    assert_eq!(sale.lines[1].sku, "CAKE");
    assert_eq!(sale.lines[1].line_position, 2);
    assert_eq!(sale.lines[1].line_total.minor_units, 500);
    // Every line belongs to the sale.
    for line in &sale.lines {
        assert_eq!(line.sale_id, sale.id);
    }
    assert_eq!(sale.version, 1);
    assert!(sale.payment_method.is_none());
    assert!(sale.user_id.is_none());
    assert!(!sale.created_at.is_empty());
    assert!(!sale.updated_at.is_empty());
}

#[test]
fn sale_from_cart_with_user() {
    let sale = Sale::from_cart_with_user(&cart_with_two_lines(), Some("u-1".to_string())).unwrap();
    assert_eq!(sale.user_id.as_deref(), Some("u-1"));
}

#[test]
fn sale_from_cart_empty_yields_zero_line_sale() {
    // An empty cart produces a sale with a zero total and no lines.
    let empty = Cart::new(usd());
    let sale = Sale::from_cart(&empty).unwrap();
    assert_eq!(sale.line_count, 0);
    assert!(sale.lines.is_empty());
    assert_eq!(sale.total.minor_units, 0);
}

#[test]
fn sale_from_cart_preserves_discount_fields() {
    let mut cart = cart_with_two_lines();
    cart.set_discount(Percentage::new(10).unwrap(), Some("Senior 10%".into()));
    let sale = Sale::from_cart(&cart).unwrap();
    assert_eq!(sale.discount_percent, 10);
    assert_eq!(sale.discount_label.as_deref(), Some("Senior 10%"));
    // Discounted total: 1200 × 0.9 = 1080
    assert_eq!(sale.total.minor_units, 1080);
}

#[test]
fn sale_from_cart_line_total_matches_qty_times_unit() {
    let sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    for line in &sale.lines {
        assert_eq!(
            line.line_total.minor_units,
            line.unit_price.minor_units * line.qty
        );
    }
}

// ── Sale::transition_to ───────────────────────────────────────

#[test]
fn sale_valid_transition_path() {
    let mut sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    assert!(sale.transition_to(SaleStatus::Active).is_ok());
    assert_eq!(sale.status, SaleStatus::Active);
    assert!(sale.transition_to(SaleStatus::Completed).is_ok());
    assert_eq!(sale.status, SaleStatus::Completed);
}

#[test]
fn sale_skipping_pending_rejected() {
    let mut sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    assert!(sale.transition_to(SaleStatus::Completed).is_err());
    assert_eq!(sale.status, SaleStatus::Pending);
}

#[test]
fn sale_terminal_states_cannot_advance() {
    let mut sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    sale.transition_to(SaleStatus::Active).unwrap();
    sale.transition_to(SaleStatus::Voided).unwrap();
    assert!(sale.is_terminal());
    assert!(sale.transition_to(SaleStatus::Completed).is_err());
    assert_eq!(sale.status, SaleStatus::Voided);
}

#[test]
fn sale_is_terminal() {
    let pending = Sale::from_cart(&cart_with_two_lines()).unwrap();
    assert!(!pending.is_terminal());
    assert!(!SaleStatus::Active.is_terminal());
    assert!(SaleStatus::Completed.is_terminal());
    assert!(SaleStatus::Voided.is_terminal());
}

#[test]
fn sale_from_cart_pending_is_not_terminal() {
    let sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    assert!(!sale.is_terminal());
}

// ── Refund / RefundLine ───────────────────────────────────────

#[test]
fn refund_new_stamps_id_on_lines() {
    let line = RefundLine::new("sl-1", "COFFEE", 2, Money::zero(usd()), Money::zero(usd()));
    let refund = Refund::new(
        "sale-1",
        Money::zero(usd()),
        "damaged",
        "customer complaint",
        "staff-1",
        vec![line],
    );
    assert_eq!(refund.sale_id, "sale-1");
    assert_eq!(refund.reason, "damaged");
    assert_eq!(refund.note, "customer complaint");
    assert_eq!(refund.processed_by, "staff-1");
    assert_eq!(refund.lines.len(), 1);
    assert_eq!(refund.lines[0].refund_id, refund.id);
    assert!(!refund.id.is_empty());
}

#[test]
fn refund_line_new_has_unique_id_and_timestamps() {
    let line = RefundLine::new("sl-2", "TEA", 1, Money::zero(usd()), Money::zero(usd()));
    assert_eq!(line.sale_line_id, "sl-2");
    assert_eq!(line.sku, "TEA");
    assert_eq!(line.qty, 1);
    assert!(!line.id.is_empty());
    assert!(!line.created_at.is_empty());
}

#[test]
fn refund_line_preserves_money_fields() {
    let unit = Money {
        minor_units: 350,
        currency: usd(),
    };
    let total = Money {
        minor_units: 700,
        currency: usd(),
    };
    let line = RefundLine::new("sl-3", "COFFEE", 2, unit, total);
    assert_eq!(line.unit_price, unit);
    assert_eq!(line.line_total, total);
}

#[test]
fn default_version_is_one() {
    assert_eq!(default_version(), 1);
}

// ── Row types ─────────────────────────────────────────────────

#[test]
fn sale_serde_roundtrip() {
    let sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    let json = serde_json::to_string(&sale).unwrap();
    let back: Sale = serde_json::from_str(&json).unwrap();
    assert_eq!(back, sale);
}

#[test]
fn sale_line_serde_roundtrip() {
    let sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    let line = &sale.lines[0];
    let json = serde_json::to_string(line).unwrap();
    let back: SaleLine = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, line);
}

#[test]
fn refund_serde_roundtrip() {
    let line = RefundLine::new("sl-9", "SKU", 1, Money::zero(usd()), Money::zero(usd()));
    let refund = Refund::new("s-1", Money::zero(usd()), "r", "n", "u", vec![line]);
    let json = serde_json::to_string(&refund).unwrap();
    let back: Refund = serde_json::from_str(&json).unwrap();
    assert_eq!(back.sale_id, refund.sale_id);
    assert_eq!(back.lines.len(), 1);
}

// ── Sale::complete_sale_sync_payload (ARCH-01 D-A) ─────────────

fn enriched_sale() -> Sale {
    let mut sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    sale.payment_method = Some("qris".into());
    sale.created_at = "2026-12-25T04:00:00.000Z".into();
    sale.subtotal = Money {
        minor_units: 1200,
        currency: usd(),
    };
    sale.tax_total = Money {
        minor_units: 132,
        currency: usd(),
    };
    sale.lines[0].tax_amount = Money {
        minor_units: 132,
        currency: usd(),
    };
    sale.tip_minor = 50;
    sale.service_charge_minor = 25;
    // 1200 + 132 - 107 + 50 + 25 = 1300.
    sale.total = Money {
        minor_units: 1300,
        currency: usd(),
    };
    sale
}

#[test]
fn complete_sale_sync_payload_is_enriched_and_exact() {
    let payload = enriched_sale().complete_sale_sync_payload("USD");
    assert_eq!(payload["total_minor"], 1300);
    assert_eq!(payload["currency"], "USD");
    assert_eq!(payload["customer_id"], serde_json::Value::Null);
    assert_eq!(payload["payment_method"], "qris");
    assert_eq!(payload["created_at"], "2026-12-25T04:00:00.000Z");
    assert_eq!(payload["subtotal_minor"], 1200);
    assert_eq!(payload["tax_total_minor"], 132);
    assert_eq!(payload["discount_minor"], 107);
    assert_eq!(payload["tip_minor"], 50);
    assert_eq!(payload["service_minor"], 25);
    assert_eq!(payload["line_items"][0]["sku"], "COFFEE");
    assert_eq!(payload["line_items"][0]["tax_minor"], 132);
    // Key-set pin: the cloud fixture pins the same set from its side.
    let mut keys: Vec<&str> = payload
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "created_at",
            "currency",
            "customer_id",
            "discount_minor",
            "line_items",
            "payment_method",
            "sale_id",
            "service_minor",
            "subtotal_minor",
            "tax_total_minor",
            "tip_minor",
            "total_minor",
        ]
    );
}

#[test]
fn complete_sale_sync_payload_stays_thin_when_identity_unprovable() {
    // Tax never computed: subtotal/tax_total are still zero while the
    // total is real, so the residual discount would be negative. The
    // money block is omitted whole; payment_method/created_at still ride.
    let sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    let payload = sale.complete_sale_sync_payload("USD");
    for key in [
        "subtotal_minor",
        "tax_total_minor",
        "discount_minor",
        "tip_minor",
        "service_minor",
    ] {
        assert!(payload.get(key).is_none(), "{key} must be omitted");
    }
    assert_eq!(payload["payment_method"], serde_json::Value::Null);
    assert!(payload.get("created_at").is_some());

    // A negative charge is likewise unprovable, never a negative discount.
    let mut sale = enriched_sale();
    sale.tip_minor = -1;
    let payload = sale.complete_sale_sync_payload("USD");
    assert!(payload.get("discount_minor").is_none());

    // Header tax contradicting the lines stays thin: the cloud refuses
    // that enriched shape, so emitting it would poison the sale.
    let mut sale = enriched_sale();
    sale.tax_total.minor_units += 1;
    let payload = sale.complete_sale_sync_payload("USD");
    assert!(payload.get("discount_minor").is_none());

    // Overflow refuses the block instead of wrapping.
    let mut sale = enriched_sale();
    sale.lines[0].line_total.minor_units = i64::MAX;
    sale.subtotal.minor_units = i64::MAX;
    let payload = sale.complete_sale_sync_payload("USD");
    assert!(payload.get("discount_minor").is_none());
}
