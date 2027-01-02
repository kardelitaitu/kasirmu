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
    assert_ne!(sale.created_at, "");
    assert_ne!(sale.updated_at, "");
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
    assert_eq!(sale.lines, Vec::new());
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
    assert_ne!(refund.id, "");
}

#[test]
fn refund_line_new_has_unique_id_and_timestamps() {
    let line = RefundLine::new("sl-2", "TEA", 1, Money::zero(usd()), Money::zero(usd()));
    assert_eq!(line.sale_line_id, "sl-2");
    assert_eq!(line.sku, "TEA");
    assert_eq!(line.qty, 1);
    assert_ne!(line.id, "");
    assert_ne!(line.created_at, "");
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

// ── Sale::transition_to exhaustive matrix + twin parity ───────
//
// `Sale::transition_to` and `SaleStatus::can_transition_to` are two
// surfaces over one DAG: the enum guard is what the DB writers check
// (core sales_crud, api pg sales, modules-sales void), the method is
// what checkout drives. They must agree on every pair, a refused
// transition must leave the sale untouched, and the error must name
// the true from/to — a swapped error would misdirect every operator
// log and sync-quarantine record built from it.

#[test]
fn sale_transition_matrix_is_exhaustive_and_matches_enum_guard() {
    let all = [
        SaleStatus::Pending,
        SaleStatus::Active,
        SaleStatus::Completed,
        SaleStatus::Voided,
    ];
    for from in all {
        for to in all {
            let mut sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
            sale.status = from;
            let result = sale.transition_to(to);
            assert_eq!(
                result.is_ok(),
                SaleStatus::can_transition_to(from, to),
                "transition_to({from:?} -> {to:?}) disagrees with enum guard"
            );
            match result {
                Ok(()) => assert_eq!(sale.status, to, "{from:?} -> {to:?}"),
                Err(err) => {
                    assert_eq!(
                        sale.status, from,
                        "refused {from:?} -> {to:?} must not move the sale"
                    );
                    assert_eq!(
                        err,
                        InvalidTransition { from, to },
                        "error must name the attempted {from:?} -> {to:?}"
                    );
                }
            }
            assert_eq!(sale.is_terminal(), sale.status.is_terminal());
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]

    /// Any sequence of attempted transitions, however adversarial:
    /// at most two ever succeed (Pending→Active→terminal), a terminal
    /// status never changes again, and the sale never returns to
    /// Pending once it has left it.
    #[test]
    fn sale_transition_sequences_never_resurrect_or_overrun(
        targets in proptest::collection::vec(0usize..4, 0..32),
    ) {
        let all = [
            SaleStatus::Pending,
            SaleStatus::Active,
            SaleStatus::Completed,
            SaleStatus::Voided,
        ];
        let mut sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
        let mut successes = 0usize;
        let mut left_pending = false;
        for idx in targets {
            let before = sale.status;
            if sale.transition_to(all[idx]).is_ok() {
                successes += 1;
                proptest::prop_assert!(
                    !before.is_terminal(),
                    "terminal {before:?} transitioned to {:?}",
                    sale.status
                );
            } else {
                proptest::prop_assert_eq!(sale.status, before);
            }
            if before != SaleStatus::Pending {
                left_pending = true;
            }
            if left_pending {
                proptest::prop_assert_ne!(sale.status, SaleStatus::Pending);
            }
        }
        proptest::prop_assert!(successes <= 2, "{successes} successes");
    }
}

// ── Refund stamping invariant ─────────────────────────────────
//
// Every line of a refund must carry the refund's id: a line left
// unattached (or carrying a stale preset id) would persist as an
// orphan or join to the wrong refund, breaking refund totals and
// stock-credit reconciliation downstream.

#[test]
fn refund_new_stamps_every_line_and_overwrites_preset_ids() {
    let mut preset = RefundLine::new("sl-1", "COFFEE", 1, Money::zero(usd()), Money::zero(usd()));
    preset.refund_id = "stale-refund".to_string();
    let lines = vec![
        preset,
        RefundLine::new("sl-2", "CAKE", 1, Money::zero(usd()), Money::zero(usd())),
        RefundLine::new("sl-3", "TEA", 2, Money::zero(usd()), Money::zero(usd())),
    ];
    // A fresh line starts unattached; only Refund::new attaches it.
    assert_eq!(lines[1].refund_id, "");

    let refund = Refund::new(
        "sale-1",
        Money::zero(usd()),
        "damaged",
        "note",
        "staff-1",
        lines,
    );
    assert_eq!(refund.lines.len(), 3);
    for line in &refund.lines {
        assert_eq!(line.refund_id, refund.id);
    }
    // Line identities stay distinct after stamping.
    let mut ids: Vec<&str> = refund.lines.iter().map(|l| l.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 3);
}

// ── Sale validation (moved with the validators from kasirmu-core) ──

fn valid_sale() -> Sale {
    let mut sale = Sale::from_cart(&cart_with_two_lines()).unwrap();
    sale.subtotal = sale.total;
    sale
}

fn refusal_field(result: Result<(), ValidationError>) -> &'static str {
    result.expect_err("the sale must be refused").field
}

#[test]
fn validate_sale_money_accepts_a_well_formed_sale() {
    let mut sale = valid_sale();
    // Exercise the optional-amount ceiling arms and a complete, consistent
    // tender-conversion triple on the happy path too.
    sale.tendered_minor = Some(1200);
    sale.base_currency = Some("USD".into());
    sale.base_total_minor = Some(1200);
    sale.tender_rate_millionths = Some(1_000_000);
    validate_sale_money(&sale).unwrap();
    validate_sale_charges(&sale).unwrap();
    validate_tender_currency_metadata(&sale).unwrap();
}

#[test]
fn validate_sale_money_refuses_non_positive_qty_and_negative_line_money() {
    let mut sale = valid_sale();
    sale.lines[0].qty = 0;
    assert_eq!(refusal_field(validate_sale_money(&sale)), "qty");

    let mut sale = valid_sale();
    sale.lines[0].line_total.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_money(&sale)), "line_total");

    let mut sale = valid_sale();
    sale.lines[0].tax_amount.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_money(&sale)), "tax_amount");
}

#[test]
fn validate_sale_money_refuses_negative_header_money() {
    let mut sale = valid_sale();
    sale.total.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_money(&sale)), "total");

    let mut sale = valid_sale();
    sale.subtotal.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_money(&sale)), "subtotal");

    let mut sale = valid_sale();
    sale.tax_total.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_money(&sale)), "tax_total");
}

#[test]
fn validate_sale_charges_refuses_amounts_over_the_money_ceiling() {
    let mut sale = valid_sale();
    sale.total.minor_units = crate::money::MAX_MINOR_UNITS + 1;
    let err = validate_sale_charges(&sale).expect_err("over-ceiling total must be refused");
    assert_eq!(err.field, "total");
    assert!(
        err.message.contains("exceeds the maximum"),
        "got: {}",
        err.message
    );
}

#[test]
fn validate_sale_charges_refuses_negative_header_and_line_money() {
    // The settlement doors call only this validator, so the sign class
    // `validate_sale_money` guards on the create doors must refuse here
    // too — header amounts first, so a negative-qty sale (whose totals are
    // negative as well) is refused naming the total.
    let mut sale = valid_sale();
    sale.total.minor_units = -1;
    sale.lines[0].line_total.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_charges(&sale)), "total");

    let mut sale = valid_sale();
    sale.subtotal.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_charges(&sale)), "subtotal");

    let mut sale = valid_sale();
    sale.tax_total.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_charges(&sale)), "tax_total");

    let mut sale = valid_sale();
    sale.lines[0].line_total.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_charges(&sale)), "line_total");

    let mut sale = valid_sale();
    sale.lines[0].tax_amount.minor_units = -1;
    assert_eq!(refusal_field(validate_sale_charges(&sale)), "tax_amount");

    let mut sale = valid_sale();
    sale.base_total_minor = Some(-1);
    assert_eq!(
        refusal_field(validate_sale_charges(&sale)),
        "base_total_minor"
    );
}

#[test]
fn validate_sale_charges_refuses_negative_unit_price_but_allows_zero() {
    let mut sale = valid_sale();
    sale.lines[0].unit_price.minor_units = -100;
    assert_eq!(refusal_field(validate_sale_charges(&sale)), "unit_price");

    sale.lines[0].unit_price.minor_units = 0;
    validate_sale_charges(&sale).unwrap();
}

#[test]
fn validate_sale_charges_refuses_negative_charges_and_bad_discount() {
    let mut sale = valid_sale();
    sale.tip_minor = -1;
    assert_eq!(refusal_field(validate_sale_charges(&sale)), "tip_minor");

    let mut sale = valid_sale();
    sale.service_charge_minor = -1;
    assert_eq!(
        refusal_field(validate_sale_charges(&sale)),
        "service_charge_minor"
    );

    let mut sale = valid_sale();
    sale.discount_percent = 101;
    assert_eq!(
        refusal_field(validate_sale_charges(&sale)),
        "discount_percent"
    );

    let mut sale = valid_sale();
    sale.tendered_minor = Some(-1);
    assert_eq!(
        refusal_field(validate_sale_charges(&sale)),
        "tendered_minor"
    );
}

#[test]
fn validate_tender_currency_metadata_refuses_a_partial_triple() {
    // TENDER-CONVERSION-PARTIAL-01: an unproven base total must not pass as
    // "no conversion" — loyalty awards read it on its own.
    let mut sale = valid_sale();
    sale.base_currency = Some("USD".into());
    sale.base_total_minor = Some(i64::MAX - 1);
    sale.tender_rate_millionths = None;
    let err = validate_tender_currency_metadata(&sale)
        .expect_err("a base total without its rate must not be accepted");
    assert_eq!(err.field, "tender_rate_millionths");
    assert!(err.message.contains("all three"), "got: {}", err.message);
}

#[test]
fn validate_tender_currency_metadata_refuses_bad_code_rate_and_mismatch() {
    let mut sale = valid_sale();
    sale.base_currency = Some("US".into());
    sale.base_total_minor = Some(1200);
    sale.tender_rate_millionths = Some(1_000_000);
    assert_eq!(
        refusal_field(validate_tender_currency_metadata(&sale)),
        "base_currency"
    );

    let mut sale = valid_sale();
    sale.base_currency = Some("USD".into());
    sale.base_total_minor = Some(1200);
    sale.tender_rate_millionths = Some(0);
    assert_eq!(
        refusal_field(validate_tender_currency_metadata(&sale)),
        "tender_rate_millionths"
    );

    let mut sale = valid_sale();
    sale.base_currency = Some("USD".into());
    sale.base_total_minor = Some(9999);
    sale.tender_rate_millionths = Some(1_000_000);
    assert_eq!(
        refusal_field(validate_tender_currency_metadata(&sale)),
        "base_total_minor"
    );
}

#[test]
fn validate_tender_currency_metadata_scales_by_the_exponent_gap() {
    // USD sale (exp 2) into an IDR base (exp 0): gap -2, so at rate 1.0 the
    // expected base is 1200 / 100 = 12.
    let mut sale = valid_sale();
    sale.base_currency = Some("IDR".into());
    sale.base_total_minor = Some(12);
    sale.tender_rate_millionths = Some(1_000_000);
    validate_tender_currency_metadata(&sale).unwrap();

    // IDR sale (exp 0) into a USD base (exp 2): gap +2, expected base is
    // 1200 * 100 = 120_000; one minor unit of rounding slack is allowed.
    let mut sale = valid_sale();
    sale.currency = "IDR".parse().unwrap();
    sale.base_currency = Some("USD".into());
    sale.base_total_minor = Some(120_001);
    sale.tender_rate_millionths = Some(1_000_000);
    validate_tender_currency_metadata(&sale).unwrap();
}
