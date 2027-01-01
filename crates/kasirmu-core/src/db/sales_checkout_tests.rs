//! Unit tests for the checkout settlement door (complete_sale_deduction_with_locations_and_estimate).
//!
//! In-transaction audit row coverage (PCI 10.2.1): the audit row is
//! written at the outbox seat, inside the settlement transaction, so it
//! commits or rolls back with the sale, and AuditLogHandler's
//! has_audit_row_for probe keeps the post-commit handler from doubling it.

use super::*;
use crate::migrations;
use crate::{Cart, CartLine, Sku};
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

fn audit_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
        .unwrap()
}

fn sale_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap()
}

/// Seed a stocked retail product at the canonical default location, so the
/// door's Phase-1 stock check passes without shortfalls.
fn seed_stocked_product(conn: &Connection, sku: &str) {
    let product_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, ?2, 1000, 'USD', 'retail')",
        rusqlite::params![product_id, sku],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, 'Default', 'store')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 10)",
        rusqlite::params![
            product_id,
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID
        ],
    )
    .unwrap();
}

fn single_line_sale(sku: &str, actor: Option<&str>) -> Sale {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), 1, price(1000)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.user_id = actor.map(std::string::ToString::to_string);
    sale
}

/// Seed a terminal row so the receipt-code mint has a known terminal to
/// resolve (and lazily allocate an index_id for). `device_id` is UNIQUE, so
/// the id doubles as the device id for the test row.
fn seed_terminal(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id) VALUES (?1, ?1, ?1)",
        rusqlite::params![id],
    )
    .unwrap();
}

fn tender(amount_minor: i64) -> Vec<crate::PaymentSplitArg> {
    vec![crate::PaymentSplitArg {
        method: "cash".into(),
        amount_minor,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }]
}

/// Two halves with the SAME idempotency key: the second payments insert
/// always collides with idx_payments_idempotency_key, which fails the whole
/// transaction AFTER the audit seat - the rollback property, testable
/// because the seat precedes the payment inserts.
fn tender_with_colliding_keys(total: i64) -> Vec<crate::PaymentSplitArg> {
    let half = total / 2;
    let mk = |amount_minor: i64| crate::PaymentSplitArg {
        method: "cash".into(),
        amount_minor,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: Some("dup-key".into()),
    };
    vec![mk(half), mk(total - half)]
}

// ── Split marker vs the rail surface ─────────────────────────────

/// The UI writes the header `payment_method` as the MARKER "split" whenever a sale
/// is split across rails (the payment modal's `storedMethod`), and the per-rail
/// truth lives in `payment_splits`. The checkout's rail re-validation walked BOTH
/// the header and every split row, so a site with a configured rail surface
/// refused the marker itself ("split" is not a rail) — every split sale at a
/// market-configured store. This pins that the marker validates the SPLITS.
#[test]
fn split_sale_is_not_refused_when_the_site_configures_rails() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SPLIT-RAIL-SKU");
    conn.execute(
        "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name, legal_name,
                registration_number, tax_id, status, country_code, locale,
                timezone, currency, created_at, updated_at)
         VALUES ('ent-split', 'default', 'ent-split', '', '', '', 'active', 'ID', '', '', '',
                 '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    // A provisioned store has a `locations` row for the canonical default id
    // (fresh_db seeds only the legacy 'default' row), and the market link lives
    // on that row — without it the surface lookup answers "no location".
    conn.execute(
        "INSERT OR IGNORE INTO locations (id, name, legal_entity_id, currency, timezone, locale)
         VALUES (?1, 'Split Probe', 'ent-split', 'IDR', 'UTC', '')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    conn.execute(
        "UPDATE locations SET legal_entity_id = 'ent-split' WHERE id = ?1",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    s.replace_local_payment_methods(
        "legal_entity",
        "ent-split",
        &[crate::db::payment_methods::NewPaymentRail {
            rail_code: "cash".into(),
            label: "Cash".into(),
            is_enabled: true,
            parameters: "{}".into(),
        }],
        "2026-12-24T00:00:00.000Z",
    )
    .unwrap();

    let mut sale = single_line_sale("SPLIT-RAIL-SKU", Some("cashier-1"));
    sale.payment_method = Some("split".into());
    let outcome = s.complete_sale_deduction(&sale, None, &tender(1000), "cashier-1", None);
    assert!(
        outcome.is_ok(),
        "the header carries the split MARKER; the splits carry the rails: {:?}",
        outcome.err()
    );
}

/// The exemption above is narrow: a header that says "split" with NO split rows is
/// not a split sale, and the marker must not become a free pass through the rail
/// surface. The site offers `cash` only, so an unsplit "split" header is refused.
#[test]
fn a_split_marker_without_splits_is_still_refused_by_the_rail_surface() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SPLIT-RAIL-SKU-2");
    conn.execute(
        "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name, legal_name,
                registration_number, tax_id, status, country_code, locale,
                timezone, currency, created_at, updated_at)
         VALUES ('ent-split-2', 'default', 'ent-split-2', '', '', '', 'active', 'ID', '', '', '',
                 '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO locations (id, name, legal_entity_id, currency, timezone, locale)
         VALUES (?1, 'Split Probe 2', 'ent-split-2', 'IDR', 'UTC', '')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    s.replace_local_payment_methods(
        "legal_entity",
        "ent-split-2",
        &[crate::db::payment_methods::NewPaymentRail {
            rail_code: "cash".into(),
            label: "Cash".into(),
            is_enabled: true,
            parameters: "{}".into(),
        }],
        "2026-12-24T00:00:00.000Z",
    )
    .unwrap();

    let mut sale = single_line_sale("SPLIT-RAIL-SKU-2", Some("cashier-1"));
    sale.payment_method = Some("split".into());
    let err = s
        .complete_sale_deduction(&sale, None, &[], "cashier-1", None)
        .unwrap_err();
    let message = format!("{err:?}");
    assert!(
        message.contains("split") && message.contains("not offered"),
        "an unsplit marker must still be refused as a rail: got {message}"
    );
}

/// Seed a configured rail surface (the named rails, enabled) on the canonical
/// default location, the shape the two split-marker tests above build inline.
fn seed_rail_surface(conn: &Connection, entity: &str, rails: &[&str]) {
    conn.execute(
        "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name, legal_name,
                registration_number, tax_id, status, country_code, locale,
                timezone, currency, created_at, updated_at)
         VALUES (?1, 'default', ?1, '', '', '', 'active', 'ID', '', '', '',
                 '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z')",
        rusqlite::params![entity],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO locations (id, name, legal_entity_id, currency, timezone, locale)
         VALUES (?1, 'Split Probe', ?2, 'IDR', 'UTC', '')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID, entity],
    )
    .unwrap();
    conn.execute(
        "UPDATE locations SET legal_entity_id = ?2 WHERE id = ?1",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID, entity],
    )
    .unwrap();
    let rails: Vec<crate::db::payment_methods::NewPaymentRail> = rails
        .iter()
        .map(|code| crate::db::payment_methods::NewPaymentRail {
            rail_code: (*code).into(),
            label: (*code).into(),
            is_enabled: true,
            parameters: "{}".into(),
        })
        .collect();
    store(conn)
        .replace_local_payment_methods("legal_entity", entity, &rails, "2026-12-24T00:00:00.000Z")
        .unwrap();
}

fn split_legs(legs: &[(&str, i64)]) -> Vec<crate::PaymentSplitArg> {
    legs.iter()
        .map(|(method, amount_minor)| crate::PaymentSplitArg {
            method: (*method).into(),
            amount_minor: *amount_minor,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        })
        .collect()
}

/// ADR-73 D3, the other half: accepting the marker must not stop the SPLITS
/// being validated. A split sale whose card leg is not offered at a
/// cash-only site is refused for the leg, exactly as a single card sale is.
#[test]
fn a_split_sale_with_an_unoffered_leg_is_refused() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SPLIT-LEG-SKU");
    seed_rail_surface(&conn, "ent-split-leg", &["cash"]);

    let mut sale = single_line_sale("SPLIT-LEG-SKU", Some("cashier-1"));
    sale.payment_method = Some("split".into());
    let err = s
        .complete_sale_deduction(
            &sale,
            None,
            &split_legs(&[("cash", 600), ("card", 400)]),
            "cashier-1",
            None,
        )
        .unwrap_err();
    let message = format!("{err:?}");
    assert!(
        message.contains("card") && message.contains("not offered"),
        "the unoffered split leg must be named: got {message}"
    );
    assert_eq!(sale_count(&conn), 0, "a refused split writes no sale");
}

/// ADR-73 D3 is an IFF: `split` with no splits is refused even where no rail
/// surface is configured. "No surface means no opinion" is about RAILS; the
/// marker without legs is not a tender at all, and accepting it files the
/// sale under a bucket nothing can decompose.
#[test]
fn a_split_marker_without_splits_is_refused_without_a_rail_surface() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SPLIT-BARE-SKU");

    let mut sale = single_line_sale("SPLIT-BARE-SKU", Some("cashier-1"));
    sale.payment_method = Some("split".into());
    let err = s
        .complete_sale_deduction(&sale, None, &[], "cashier-1", None)
        .unwrap_err();
    let message = format!("{err:?}");
    assert!(
        message.contains("split") && message.contains("not offered"),
        "the bare marker must be refused as a rail: got {message}"
    );
}

/// The marker is not a rail on a LEG either: a split whose leg method is
/// itself `split` would decompose into the marker again, forever.
#[test]
fn a_split_leg_named_split_is_refused() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SPLIT-LEG-MARKER-SKU");

    let mut sale = single_line_sale("SPLIT-LEG-MARKER-SKU", Some("cashier-1"));
    sale.payment_method = Some("split".into());
    let err = s
        .complete_sale_deduction(
            &sale,
            None,
            &split_legs(&[("split", 1000)]),
            "cashier-1",
            None,
        )
        .unwrap_err();
    let message = format!("{err:?}");
    assert!(
        message.contains("split") && message.contains("not offered"),
        "a marker leg must be refused: got {message}"
    );
}

/// The shortfall-retry door settles the same split sale, so it owes the same
/// validation: marker accepted with legs, every leg checked against the
/// surface. Before ADR-73 this door checked no tender at all, so a split
/// retry could settle a rail the main door had just refused.
#[test]
fn the_shortfall_door_validates_split_legs_like_the_main_door() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SPLIT-SF-SKU");
    seed_rail_surface(&conn, "ent-split-sf", &["cash"]);

    let mut sale = single_line_sale("SPLIT-SF-SKU", Some("cashier-1"));
    sale.payment_method = Some("split".into());
    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &split_legs(&[("cash", 600), ("card", 400)]),
            "cashier-1",
            None,
            &[],
            &[],
        )
        .unwrap_err();
    let message = format!("{err:?}");
    assert!(
        message.contains("card") && message.contains("not offered"),
        "the shortfall door must refuse the unoffered leg: got {message}"
    );
    assert_eq!(sale_count(&conn), 0, "a refused split writes no sale");
}

// ── In-transaction audit row (door seat) ────────────────────────

/// HEAD-failure: FAILS AGAINST HEAD. Before this change the wired door
/// wrote no audit row at all (the handler wrote it later, off-transaction),
/// so the audit_count assertion sees 0 at HEAD and 1 here.
#[test]
fn checkout_settlement_writes_one_audit_row_with_real_actor() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CHECKOUT-SKU");
    let sale = single_line_sale("CHECKOUT-SKU", Some("cashier-1"));

    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &tender(1000),
        "cashier-1",
        None,
        &[],
        false,
    )
    .unwrap();

    assert_eq!(audit_count(&conn), 2);
    let entries = store(&conn).list_audit_entries(10, 0).unwrap();
    let sale_entry = entries
        .iter()
        .find(|e| e.action == "sale.completed")
        .unwrap();
    assert_eq!(sale_entry.action, "sale.completed");
    // PCI 10.2.1: the REAL actor, not the handler's empty string.
    assert_eq!(sale_entry.user_id, "cashier-1");
    assert_eq!(sale_entry.target_type.as_deref(), Some("sale"));
    assert_eq!(sale_entry.target_id.as_deref(), Some(sale.id.as_str()));
    assert_eq!(sale_entry.outcome, "success");
    assert!(sale_entry.details.contains("\"sale_id\":\""));
    assert!(sale_entry.details.contains("\"line_count\":1"));
    assert!(entries.iter().any(|e| e.action == "stock.adjust"));
}

/// HEAD-failure: explicitly NOT a HEAD-failure - passes at HEAD trivially,
/// because HEAD wrote no audit row at all. It guards the rollback property
/// going forward: the audit seat sits before the payment inserts, so the
/// UNIQUE collision takes the audit row down with the sale.
#[test]
fn checkout_settlement_rollback_leaves_no_audit_row() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "ROLLBACK-SKU");
    let sale = single_line_sale("ROLLBACK-SKU", Some("cashier-1"));

    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &tender_with_colliding_keys(1000),
            "cashier-1",
            None,
            &[],
            false,
        )
        .unwrap_err();

    assert!(err.to_string().contains("idempotency_key"));
    assert_eq!(audit_count(&conn), 0);
    assert_eq!(sale_count(&conn), 0);
}

/// HEAD-failure: FAILS AGAINST HEAD (no audit row existed at all).
///
/// Redaction/sanitize on the door path: the door's payload keys are fixed
/// (sale_id/total_minor/currency/line_count), so no caller-injectable
/// sensitive KEY exists today and the redaction branch cannot be triggered
/// through the door. This test proves the payload still goes through
/// sanitize_details - the same single call site that redacts - via its
/// truncation branch: an oversized sale id inflates details past
/// MAX_DETAIL_LEN and must land capped with the truncation marker.
#[test]
fn checkout_audit_details_pass_sanitize_on_door_path() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SANITIZE-SKU");
    let mut sale = single_line_sale("SANITIZE-SKU", Some("cashier-1"));
    sale.id = "x".repeat(4100);
    // Re-key the lines to the oversized id: sale_lines.sale_id carries an
    // FK to sales.id, and the mutation must stay internally consistent for
    // the door to reach the audit seat at all.
    for line in &mut sale.lines {
        line.sale_id = sale.id.clone();
    }

    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &tender(1000),
        "cashier-1",
        None,
        &[],
        false,
    )
    .unwrap();

    let entries = store(&conn).list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 2);
    let sale_entry = entries
        .iter()
        .find(|e| e.action == "sale.completed")
        .unwrap();
    assert!(sale_entry.details.chars().count() <= 4012);
    assert!(sale_entry.details.ends_with("[truncated]"));
}

/// Phase 3/4: with a terminal known, the frozen 22-char receipt hierarchy code
/// is minted, frozen into `sales.display_code`, returned on
/// `CompleteSaleResult.receipt_number`, and readable via the narrow
/// `sale_display_code` / `sale_display_codes` accessors — without widening the
/// `Sale` struct (the `sale_tax_estimate_note` precedent).
#[test]
fn checkout_freezes_receipt_hierarchy_code_and_it_is_readable() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CODE-SKU");
    seed_terminal(&conn, "TERM-1");
    let sale = single_line_sale("CODE-SKU", Some("cashier-1"));

    let result = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &tender(1000),
            "cashier-1",
            Some("TERM-1"),
            &[],
            false,
        )
        .unwrap();

    // 22 chars, four hyphens, the agreed assembly shape.
    let code = result.receipt_number;
    assert_eq!(code.len(), 22, "expected 22-char code, got {code}");
    assert_eq!(code.matches('-').count(), 4);

    // Frozen into the row.
    let stored: Option<String> = conn
        .query_row(
            "SELECT display_code FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored.as_deref(), Some(code.as_str()));

    // Readable via the narrow accessor (single + batch), no Sale churn.
    assert_eq!(
        s.sale_display_code(&sale.id).unwrap().as_deref(),
        Some(code.as_str())
    );
    let batch = s
        .sale_display_codes(std::slice::from_ref(&sale.id))
        .unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].1.as_deref(), Some(code.as_str()));
}

/// Restaurant menu items (product_type = 'restaurant') are prepared on demand
/// and do not track finished-goods inventory. A checkout for an item with 0 stock
/// and no recipe must succeed without generating a shortfall.
#[test]
fn checkout_restaurant_product_without_recipe_succeeds_without_shortfall() {
    let conn = fresh();
    let s = store(&conn);
    let product_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'TEA-01', 'Ice Lemon Tea', 1000, 'USD', 'restaurant')",
        rusqlite::params![product_id],
    )
    .unwrap();

    let sale = single_line_sale("TEA-01", Some("cashier-1"));
    let result = s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &tender(1000),
        "cashier-1",
        None,
        &[],
        false,
    );

    assert!(
        result.is_ok(),
        "restaurant sale should complete without shortfall: {result:?}"
    );
    assert_eq!(sale_count(&conn), 1);
}

fn credit_tender(amount_minor: i64, customer_name: Option<&str>) -> Vec<crate::PaymentSplitArg> {
    vec![crate::PaymentSplitArg {
        method: "credit".into(),
        amount_minor,
        gateway_reference: customer_name.map(str::to_string),
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }]
}

/// CREDIT-LIMIT-ANONYMOUS-BYPASS-01. The outstanding-credit query matched on
/// `s.customer_id` or the credit split's `gateway_reference`. With NEITHER set it
/// matched no row at all, so `outstanding_minor` was 0 on every anonymous credit sale
/// and a configured ceiling could be exceeded indefinitely — one sale at a time, each
/// one individually under the limit.
#[test]
fn credit_checkout_applies_the_limit_to_anonymous_credit_sales() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CREDIT-SKU-ANON");
    crate::Settings::set_credit_enabled(&conn, true).unwrap();
    crate::Settings::set_credit_max_limit(&conn, 5000).unwrap();

    let complete = |total: i64| {
        let mut sale = single_line_sale("CREDIT-SKU-ANON", Some("cashier-1"));
        sale.total = price(total);
        s.complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &credit_tender(total, None),
            "cashier-1",
            None,
            &[],
            false,
        )
    };

    complete(3000).expect("the first anonymous credit sale is within the ceiling");
    let err = complete(3000).unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "credit_limit", "got: {message}");
            assert!(message.contains("credit limit exceeded"), "got: {message}");
        }
        other => panic!("expected a credit_limit refusal, got {other:?}"),
    }
}

/// CREDIT-LIMIT-UNREADABLE-MEANS-UNLIMITED-01. The typed getter parsed the stored value
/// with `unwrap_or(0)`, and `0` is the value that means "no ceiling". A single corrupt
/// settings row therefore removed the credit ceiling for the whole store — silently, and
/// in the direction that extends credit.
#[test]
fn credit_checkout_refuses_when_the_stored_limit_cannot_be_read() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CREDIT-SKU-CORRUPT");
    crate::Settings::set_credit_enabled(&conn, true).unwrap();
    crate::Settings::set_credit_max_limit(&conn, 5000).unwrap();
    // A hand edit, a migration, or an import writes something that is not an integer.
    conn.execute(
        "UPDATE settings SET value = '5,000' WHERE key = 'credit.max_limit'",
        [],
    )
    .unwrap();

    let mut sale = single_line_sale("CREDIT-SKU-CORRUPT", Some("cashier-1"));
    sale.total = price(9_000_000);
    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &credit_tender(9_000_000, Some("Customer C")),
            "cashier-1",
            None,
            &[],
            false,
        )
        .unwrap_err();
    let message = format!("{err:?}");
    assert!(
        message.contains("credit.max_limit") || message.contains("credit limit"),
        "an unreadable limit must refuse the sale, not lift the ceiling: got {message}"
    );
}

#[test]
fn credit_checkout_rejects_when_credit_facility_is_disabled() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CREDIT-SKU-1");
    // Ensure credit is disabled (default)
    crate::Settings::set_credit_enabled(&conn, false).unwrap();

    let sale = single_line_sale("CREDIT-SKU-1", Some("cashier-1"));
    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &credit_tender(1000, Some("Customer A")),
            "cashier-1",
            None,
            &[],
            false,
        )
        .unwrap_err();

    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "payment_method");
            assert!(message.contains("store credit facility is not enabled"));
        }
        other => panic!("expected Validation error, got {other:?}"),
    }
}

#[test]
fn credit_checkout_enforces_max_credit_limit_ceiling() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CREDIT-SKU-2");
    crate::Settings::set_credit_enabled(&conn, true).unwrap();
    crate::Settings::set_credit_max_limit(&conn, 5000).unwrap();

    // 1. Credit sale above ceiling (6000 > 5000) is rejected immediately
    let mut sale_large = single_line_sale("CREDIT-SKU-2", Some("cashier-1"));
    sale_large.total = price(6000);
    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale_large,
            None,
            &[],
            &credit_tender(6000, Some("Customer B")),
            "cashier-1",
            None,
            &[],
            false,
        )
        .unwrap_err();

    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "credit_limit");
            assert!(message.contains("credit limit exceeded"));
        }
        other => panic!("expected Validation error, got {other:?}"),
    }

    // 2. Credit sale within ceiling (3000 <= 5000) succeeds
    let mut sale_1 = single_line_sale("CREDIT-SKU-2", Some("cashier-1"));
    sale_1.total = price(3000);
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale_1,
        None,
        &[],
        &credit_tender(3000, Some("Customer B")),
        "cashier-1",
        None,
        &[],
        false,
    )
    .expect("first credit sale within limit must succeed");

    // 3. Second credit sale for 3000 exceeds remaining ceiling (3000 + 3000 = 6000 > 5000)
    let mut sale_2 = single_line_sale("CREDIT-SKU-2", Some("cashier-1"));
    sale_2.total = price(3000);
    let err2 = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale_2,
            None,
            &[],
            &credit_tender(3000, Some("Customer B")),
            "cashier-1",
            None,
            &[],
            false,
        )
        .unwrap_err();

    match err2 {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "credit_limit");
            assert!(
                message.contains(
                    "outstanding balance 3000 + attempted credit 3000 exceeds ceiling 5000"
                )
            );
        }
        other => panic!("expected Validation error, got {other:?}"),
    }

    // 4. Settle the first credit payment -> available limit resets
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE payments SET settled_at = ?1 WHERE sale_id = ?2 AND method = 'credit'",
        rusqlite::params![now, sale_1.id],
    )
    .unwrap();

    // 5. Retry second credit sale -> now succeeds!
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale_2,
        None,
        &[],
        &credit_tender(3000, Some("Customer B")),
        "cashier-1",
        None,
        &[],
        false,
    )
    .expect("credit sale after settlement must succeed");
}

#[test]
fn checkout_restaurant_product_with_recipe_deducts_ingredients() {
    let conn = fresh();
    let s = store(&conn);

    let ing_id = uuid::Uuid::now_v7().to_string();
    let ing_sku = "RAW-EGG";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Raw Egg', 200, 'USD', 'retail')",
        rusqlite::params![ing_id, ing_sku],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, 'Default', 'store')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 10)",
        rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();

    let dish_id = uuid::Uuid::now_v7().to_string();
    let dish_sku = "DISH-OMELET";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Cheese Omelet', 500, 'USD', 'restaurant')",
        rusqlite::params![dish_id, dish_sku],
    )
    .unwrap();

    s.set_recipe(
        &dish_id,
        &[crate::recipe::RecipeIngredientInput {
            ingredient_product_id: ing_id.clone(),
            quantity_required: 2,
            unit: "pcs".to_string(),
        }],
    )
    .expect("set_recipe must succeed");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(dish_sku), 2, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &tender(2000),
        "cashier-1",
        None,
        &[],
        false,
    )
    .expect("sale with recipe must succeed");

    let remaining_stock: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining_stock, 6, "ingredient stock must be deducted by 4");

    s.set_recipe(
        &dish_id,
        &[crate::recipe::RecipeIngredientInput {
            ingredient_product_id: ing_id.clone(),
            quantity_required: 5,
            unit: "pcs".to_string(),
        }],
    )
    .expect("updating recipe must succeed");

    let post_edit_stock: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        post_edit_stock, 6,
        "modifying recipe later must not retroactively change stock of past sales"
    );
}

#[test]
fn checkout_restaurant_product_with_recipe_shortfalls_on_ingredient() {
    let conn = fresh();
    let s = store(&conn);

    let ing_id = uuid::Uuid::now_v7().to_string();
    let ing_sku = "RAW-CHICKEN";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Raw Chicken', 1000, 'USD', 'retail')",
        rusqlite::params![ing_id, ing_sku],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, 'Default', 'store')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 2)",
        rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();

    let dish_id = uuid::Uuid::now_v7().to_string();
    let dish_sku = "DISH-ROAST-CHICKEN";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Roast Chicken', 1500, 'USD', 'restaurant')",
        rusqlite::params![dish_id, dish_sku],
    )
    .unwrap();

    s.set_recipe(
        &dish_id,
        &[crate::recipe::RecipeIngredientInput {
            ingredient_product_id: ing_id.clone(),
            quantity_required: 1,
            unit: "pcs".to_string(),
        }],
    )
    .expect("set_recipe must succeed");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(dish_sku), 5, price(1500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    let result = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &tender(7500),
            "cashier-1",
            None,
            &[],
            false,
        )
        .expect("kitchen stock shortfall must not block menu item from being ordered");

    assert_eq!(result.sale_id, sale.id);
    assert_eq!(result.stock_warnings.len(), 1);
    let warning = &result.stock_warnings[0];
    assert_eq!(warning.sku, ing_sku);
    assert_eq!(warning.requested_qty, 5);
    assert_eq!(warning.qty_available, 2);
    assert_eq!(warning.deficit, 3);

    // Available ingredient stock (2) was deducted; remaining is 0.
    let remaining_ing: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = ?1",
            rusqlite::params![ing_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(remaining_ing, 0, "available ingredient stock deducted");
}

/// Twin-parity with the inventory handler's conservation pin: planned
/// deductions inside one checkout must COMPOSE. Two different dishes
/// sharing one ingredient each fit the shelf alone (8 of 10), but
/// together they need 16. Phase 1 used to check each line against the
/// untouched DB stock, plan -8 + -8, and let `adjust_stock_batch`
/// refuse the whole sale with InsufficientStockAtLocation — blocking a
/// menu order the kitchen contract says must proceed with a warning
/// (deduct what is available, warn on the deficit).
#[test]
fn checkout_two_dishes_sharing_ingredient_deducts_available_and_warns() {
    let conn = fresh();
    let s = store(&conn);

    let ing_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'RAW-CHEESE', 'Cheese', 100, 'USD', 'retail')",
        rusqlite::params![ing_id],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, 'Default', 'store')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 10)",
        rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();

    for (sku, name) in [("DISH-A", "Dish A"), ("DISH-B", "Dish B")] {
        let dish_id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
             VALUES (?1, ?2, ?3, 1000, 'USD', 'restaurant')",
            rusqlite::params![dish_id, sku, name],
        )
        .unwrap();
        s.set_recipe(
            &dish_id,
            &[crate::recipe::RecipeIngredientInput {
                ingredient_product_id: ing_id.clone(),
                quantity_required: 2,
                unit: "pcs".to_string(),
            }],
        )
        .expect("set_recipe must succeed");
    }

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("DISH-A"), 4, price(1000)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("DISH-B"), 4, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    let result = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &tender(8000),
            "cashier-1",
            None,
            &[],
            false,
        )
        .expect("shared-ingredient shortfall must warn, not block the menu order");

    assert_eq!(
        result.stock_warnings.len(),
        1,
        "{:?}",
        result.stock_warnings
    );
    let warning = &result.stock_warnings[0];
    assert_eq!(warning.sku, "RAW-CHEESE");
    assert_eq!(warning.requested_qty, 8);
    assert_eq!(
        warning.qty_available, 2,
        "second dish sees stock net of the first dish's planned deduction"
    );
    assert_eq!(warning.deficit, 6);

    let remaining: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        remaining, 0,
        "all 10 available cheese deducted exactly once"
    );
    assert_eq!(sale_count(&conn), 1);
}

/// Same composition rule on the retail arm: duplicate lines for one SKU
/// (6 + 6 against 10 on hand) must aggregate into the shortfall dialog
/// a single line of 12 would produce, not slip Phase 1 line-by-line and
/// die in `adjust_stock_batch` with a bare InsufficientStockAtLocation
/// the cashier cannot resolve. Stock stays untouched either way.
#[test]
fn checkout_duplicate_retail_lines_aggregate_into_shortfall() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "RETAIL-DUP");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("RETAIL-DUP"), 6, price(1000)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let mut second = sale.lines[0].clone();
    second.id = uuid::Uuid::now_v7().to_string();
    second.line_position = 2;
    sale.lines.push(second);
    sale.total = price(12000);

    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &tender(12000),
            "cashier-1",
            None,
            &[],
            false,
        )
        .expect_err("6 + 6 against 10 on hand must refuse");
    let CoreError::Validation { field, message } = err else {
        panic!("expected PartialStockResult validation, got {err:?}");
    };
    assert_eq!(field, "stock");
    let partial: serde_json::Value = serde_json::from_str(&message).unwrap();
    assert_eq!(partial["requiresResolution"], true);
    let shortfalls = partial["shortfalls"].as_array().unwrap();
    assert_eq!(shortfalls.len(), 1, "{partial}");
    assert_eq!(shortfalls[0]["sku"], "RETAIL-DUP");
    assert_eq!(shortfalls[0]["requestedQty"], 6);
    assert_eq!(shortfalls[0]["primaryQtyAvailable"], 4);
    assert_eq!(shortfalls[0]["deficit"], 2);

    let remaining: i64 = conn
        .query_row("SELECT qty FROM stock_summary", [], |r| r.get(0))
        .unwrap();
    assert_eq!(remaining, 10, "refused checkout leaves stock untouched");
    assert_eq!(sale_count(&conn), 0);
}

#[test]
fn checkout_snapshots_bom_cost_for_recipe_product() {
    let conn = fresh();
    let s = store(&conn);

    let ing_id = uuid::Uuid::now_v7().to_string();
    let ing_sku = "ING-BOM-COST-1";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, cost_minor, currency, product_type) \
         VALUES (?1, ?2, 'Ingredient Cost', 1000, 750, 'USD', 'retail')",
        rusqlite::params![ing_id, ing_sku],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 100)",
        rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();

    let dish_id = uuid::Uuid::now_v7().to_string();
    let dish_sku = "DISH-BOM-COST-1";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, cost_minor, currency, product_type) \
         VALUES (?1, ?2, 'Dish Cost', 3000, 0, 'USD', 'restaurant')",
        rusqlite::params![dish_id, dish_sku],
    )
    .unwrap();

    // Dish requires 2 units of the 750-cost ingredient (total BOM cost = 1500)
    s.set_recipe(
        &dish_id,
        &[crate::recipe::RecipeIngredientInput {
            ingredient_product_id: ing_id.clone(),
            quantity_required: 2,
            unit: "pcs".to_string(),
        }],
    )
    .expect("set_recipe must succeed");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(dish_sku), 1, price(3000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &tender(3000),
        "cashier-1",
        None,
        &[],
        false,
    )
    .expect("checkout must succeed");

    // Verify sale_lines snapshot has BOM cost = 1500
    let cost: Option<i64> = conn
        .query_row(
            "SELECT cost_minor FROM sale_lines WHERE sale_id = ?1 AND sku = ?2",
            rusqlite::params![sale.id, dish_sku],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(
        cost,
        Some(1500),
        "sale line cost_minor must snapshot the BOM recipe cost of 1500"
    );
}

// ── CHECKOUT-BLIND-ON-LEGACY-STOCK-01: the availability read consulted
//    `stock_summary` ONLY, while the product list COALESCEs onto legacy
//    `inventory.qty` and the adjust path reads legacy-aware. A store whose
//    stock lives in the legacy table therefore listed stock and refused to
//    sell it. The demo seeder writes exactly that shape (inventory rows, no
//    summary rows), so the state is one `kasir seed-demo` away.

#[test]
fn availability_sees_stock_that_only_the_legacy_table_holds() {
    let conn = fresh();
    let pid = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'LEGACY', 'Legacy', 1000, 'USD', 'retail')",
        rusqlite::params![pid],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, 'Default', 'store')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    // The legacy shape: an inventory row and NOTHING in stock_summary.
    conn.execute(
        "INSERT INTO inventory (product_id, qty, updated_at) VALUES (?1, 5, '2026-12-22T00:00:00.000Z')",
        rusqlite::params![pid],
    )
    .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let loc = crate::inventory::LocationId::from(crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID);
    let availability = stock_at_locations(&tx, &pid, &[loc]).unwrap();

    assert_eq!(
        availability[0].qty_available, 5,
        "the availability read must see legacy inventory stock, or the till \
         refuses a sale of stock the product list says the store owns"
    );
}

// ── Exponent hardening on the settlement path. The UI's money-input sweep
//    (ui/src/__tests__/domain-parse-money.test.ts) cannot reach this layer;
//    a 3-exponent currency going through cart → sale → settlement → payments
//    is where a hardcoded /100 would show up.

#[test]
fn a_three_exponent_currency_settles_in_its_own_minor_units() {
    let conn = fresh();
    let kwd: Currency = "KWD".parse().unwrap();
    let pid = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'DINAR', 'Dinar', 1234, 'KWD', 'retail')",
        rusqlite::params![pid],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, 'Default', 'store')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 3)",
        rusqlite::params![pid, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();

    let mut cart = Cart::new(kwd);
    cart.add_line(CartLine::new(
        Sku::new("DINAR"),
        1,
        Money {
            minor_units: 1234,
            currency: kwd,
        },
    ))
    .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.user_id = Some("cashier-1".to_owned());

    let s = store(&conn);
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &[crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: 1234,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        }],
        "cashier-1",
        None,
        &[],
        false,
    )
    .unwrap();

    let stored = s.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(
        stored.total.minor_units, 1234,
        "the sale total is 1.234 KWD"
    );
    assert_eq!(stored.total.currency, kwd);
    assert_eq!(
        foundation::money::format_minor(stored.total.minor_units, kwd),
        "1.234",
        "the display form of a 3-exponent total must keep three decimals"
    );

    let paid: i64 = conn
        .query_row(
            "SELECT SUM(amount_minor) FROM payments WHERE sale_id = ?1",
            rusqlite::params![sale.id.as_str()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(paid, 1234, "the tender row must stay in KWD minor units");
}

// ── The production two-step lane, end to end. The legacy settlement door
//    commits the sale as `pending` and the caller finalizes it; LOY-06 hangs
//    the loyalty award and the customer's lifetime-spend accrual on that
//    transition (`finalize_sale`). Nothing pinned the seam between the two:
//    the door alone MUST accrue nothing (it returns a pending sale that a
//    reaper could still void), and the finalize MUST accrue exactly once even
//    when the caller retries.

#[test]
fn the_pending_then_finalize_lane_accrues_lifetime_spend_once() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let usd: Currency = "USD".parse().unwrap();

    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('ff-1', 'FF-1', 'Item', 1000, 'USD', 'retail');
         INSERT INTO customers (id, name, notes, created_at, updated_at) \
         VALUES ('ff-cust', 'Lane Customer', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('ff-1', ?1, 10)",
        rusqlite::params![loc],
    )
    .unwrap();

    let mut cart = Cart::new(usd);
    cart.add_line(CartLine::new(
        Sku::new("FF-1"),
        2,
        Money {
            minor_units: 500,
            currency: usd,
        },
    ))
    .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.customer_id = Some("ff-cust".into());
    sale.user_id = Some("u1".into());

    let res = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[crate::inventory::LocationId::from(loc)],
            &[crate::PaymentSplitArg {
                method: "cash".into(),
                amount_minor: 1000,
                gateway_reference: None,
                gateway_status: None,
                gateway_response: None,
                idempotency_key: None,
            }],
            "u1",
            Some("term-1"),
            &[],
            false,
        )
        .unwrap();
    assert_eq!(
        res.status,
        SaleStatus::Pending,
        "the settlement door hands back a pending sale for the caller to finalize"
    );

    let spent = || -> i64 {
        conn.query_row(
            "SELECT COALESCE(total_spent_minor, 0) FROM customers WHERE id = 'ff-cust'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        spent(),
        0,
        "an unfinalized (still pending) sale must not accrue lifetime spend"
    );

    s.finalize_sale(&sale.id).unwrap();
    assert_eq!(spent(), 1000, "finalize accrues the sale total");

    // A retried finalize is a no-op: `WHERE status = 'pending'` matches nothing.
    s.finalize_sale(&sale.id).unwrap();
    assert_eq!(spent(), 1000, "a retried finalize must not double-accrue");
}

// ── LOYALTY-SPEND-NEGATIVE-BASE-01. `base_total_minor` is client-supplied and
//    the server does not re-derive it; before this guard a negative value flew
//    straight into `total_spent_minor + ?`, so one crafted checkout could run a
//    customer's recorded spend DOWNWARD (or to zero) through the path whose only
//    job is to add to it. Points were already floored (earn_points returns None
//    for a non-positive award); spend was not. Pins the floor: a non-positive
//    base is not believed, and the server-re-derived total is the basis instead.

#[test]
fn a_negative_client_base_total_cannot_reduce_lifetime_spend() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let usd: Currency = "USD".parse().unwrap();

    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('nb-1', 'NB-1', 'Item', 1000, 'USD', 'retail');
         INSERT INTO customers (id, name, notes, created_at, updated_at) \
         VALUES ('nb-cust', 'Neg Customer', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('nb-1', ?1, 10)",
        rusqlite::params![loc],
    )
    .unwrap();

    let mut cart = Cart::new(usd);
    cart.add_line(CartLine::new(
        Sku::new("NB-1"),
        1,
        Money {
            minor_units: 1000,
            currency: usd,
        },
    ))
    .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.customer_id = Some("nb-cust".into());
    sale.user_id = Some("u1".into());
    // TENDER-CONVERSION-PARTIAL-01 made a partial triple a refusal, so this test
    // now carries a COMPLETE one: a negative base total can no longer be accepted
    // at all — the conversion gate refuses it, which is a strictly stronger
    // defence than the spend fallback it used to rely on.
    sale.base_currency = Some("USD".into());
    sale.base_total_minor = Some(-1000);
    sale.tender_rate_millionths = Some(1_000_000);

    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[crate::inventory::LocationId::from(loc)],
        &[crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: 1000,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        }],
        "u1",
        None,
        &[],
        false,
    )
    .expect_err("a negative base total must be refused by the conversion gate");

    let spent: i64 = conn
        .query_row(
            "SELECT COALESCE(total_spent_minor, 0) FROM customers WHERE id = 'nb-cust'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        spent, 0,
        "a refused sale must not move lifetime spend at all"
    );
    let earns: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM loyalty_transactions WHERE txn_type = 'earn'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(earns, 0, "and it must mint no points");
}

// ── NEGATIVE-CHARGE-UNDERCHARGE-01. `tip_minor`/`service_charge_minor` are
//    ADDED to the collectible total (`compute_sale_tax_for_location`) and are
//    client-supplied on the checkout args. Before the guard a negative tip was
//    a discount the cashier never granted: measured, a 1000-minor cart with
//    tip -500 and service -300 settled at a stored total of 200. The doors now
//    refuse the sign, and the tax step that turns it into a total refuses first.

#[test]
fn negative_surcharges_cannot_reduce_the_amount_collected() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let usd: Currency = "USD".parse().unwrap();

    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('nc-1', 'NC-1', 'Item', 1000, 'USD', 'retail');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('nc-1', ?1, 10)",
        rusqlite::params![loc],
    )
    .unwrap();

    let cart = || {
        let mut cart = Cart::new(usd);
        cart.add_line(CartLine::new(
            Sku::new("NC-1"),
            1,
            Money {
                minor_units: 1000,
                currency: usd,
            },
        ))
        .unwrap();
        cart
    };

    // 1. The tax step (which ADDS the charges) refuses the sign.
    let mut sale = Sale::from_cart(&cart()).unwrap();
    sale.tip_minor = -500;
    let err = s
        .compute_sale_tax_for_location(&mut sale, &[], crate::tax_rate::RoundingMode::HalfUp, None)
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "tip_minor"),
        "the tax step must refuse a negative tip, got {err:?}"
    );

    // 2. The settlement door refuses it as well, even when the split covers the
    //    unadjusted cart total, and nothing is persisted or deducted.
    let mut sale = Sale::from_cart(&cart()).unwrap();
    sale.tip_minor = -500;
    sale.service_charge_minor = -300;
    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[crate::inventory::LocationId::from(loc)],
            &[crate::PaymentSplitArg {
                method: "cash".into(),
                amount_minor: 1000,
                gateway_reference: None,
                gateway_status: None,
                gateway_response: None,
                idempotency_key: None,
            }],
            "u1",
            None,
            &[],
            false,
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "tip_minor"),
        "the settlement door must refuse a negative tip, got {err:?}"
    );

    let sales_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sales_rows, 0, "a refused sale persists no row");
    let stock: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 'nc-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 10, "a refused sale deducts no stock");

    // 3. Discount percent is documented 0-100; outside the range is refused.
    let mut sale = Sale::from_cart(&cart()).unwrap();
    sale.discount_percent = 101;
    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[crate::inventory::LocationId::from(loc)],
            &[crate::PaymentSplitArg {
                method: "cash".into(),
                amount_minor: 1000,
                gateway_reference: None,
                gateway_status: None,
                gateway_response: None,
                idempotency_key: None,
            }],
            "u1",
            None,
            &[],
            false,
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "discount_percent"),
        "an out-of-range discount must be refused, got {err:?}"
    );

    // 4. A non-negative tip still settles (the guard is a sign check, not a ban).
    let mut sale = Sale::from_cart(&cart()).unwrap();
    sale.tip_minor = 500;
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[crate::inventory::LocationId::from(loc)],
        &[crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: 1000,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        }],
        "u1",
        None,
        &[],
        false,
    )
    .expect("a positive tip must keep settling");
}

/// A tender cannot be negative, and the legacy `create_sale` door has said so all
/// along (`validate_sale_money`, `crates/kasirmu-core/src/db/sales_crud.rs:83-91`).
/// The two SETTLEMENT doors deliberately do not call that function — their own
/// comment says so — and they called only `validate_sale_charges`, which checks
/// tip/service/percent but NOT the tender. `sales.tendered_minor` has no CHECK
/// (`20260813_init.sql:609`), so the value was stored verbatim: the receipt and
/// history read back a negative tender, and the repair report has no way to tell
/// it from a real one.
#[test]
fn settlement_refuses_a_negative_tendered_amount() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "NEG-TENDER-SKU");
    let mut sale = single_line_sale("NEG-TENDER-SKU", Some("cashier-1"));
    sale.tendered_minor = Some(-500);

    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &tender(1000),
            "cashier-1",
            None,
            &[],
            false,
        )
        .expect_err("a negative tender must be refused");

    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "tendered_minor"),
        other => panic!("expected Validation{{field: tendered_minor}}, got {other:?}"),
    }

    // Refused before any row: the sale never happened and the stock was not touched.
    let sales: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sales, 0, "a refused settlement writes no sale row");
}

/// RECEIVABLE-PAID-BUT-CREDIT-STILL-CONSUMED-01 (sales-level pin): the ceiling must
/// be released by the SAME act that collects the debt. Before the fix, paying the
/// receivable left `payments.settled_at` NULL and the next credit sale was refused
/// against an outstanding balance the customer had already cleared.
#[test]
fn credit_ceiling_reopens_once_the_receivable_is_paid_in_full() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CREDIT-SKU-3");
    crate::Settings::set_credit_enabled(&conn, true).unwrap();
    crate::Settings::set_credit_max_limit(&conn, 5000).unwrap();
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at)
         VALUES ('cust-c', 'Customer C', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let mut sale_1 = single_line_sale("CREDIT-SKU-3", Some("cashier-1"));
    sale_1.total = price(3000);
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale_1,
        None,
        &[],
        &credit_tender(3000, Some("Customer C")),
        "cashier-1",
        None,
        &[],
        false,
    )
    .expect("first credit sale within the limit must succeed");

    // The checkout door writes the sale `pending`; the lifecycle completes it. The
    // credit-limit query counts every non-voided status, so pending is the right row
    // to attach the kasbon to.
    let sale_id: String = conn
        .query_row(
            "SELECT id FROM sales ORDER BY rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let receivable = s
        .create_receivable(&crate::receivable::NewReceivable {
            tenant_id: "default".into(),
            customer_id: "cust-c".into(),
            sale_id: Some(sale_id),
            source: "pos".into(),
            reference: "KASBON-1".into(),
            amount: price(3000),
            due_date: None,
            note: String::default(),
        })
        .unwrap();
    s.record_receivable_payment(
        "default",
        &receivable.id,
        price(3000),
        "cash",
        Some("cashier-1"),
        "",
    )
    .expect("collecting the kasbon must succeed");

    let mut sale_2 = single_line_sale("CREDIT-SKU-3", Some("cashier-1"));
    sale_2.total = price(3000);
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale_2,
        None,
        &[],
        &credit_tender(3000, Some("Customer C")),
        "cashier-1",
        None,
        &[],
        false,
    )
    .expect("a cleared kasbon must free the ceiling for the next credit sale");
}

/// A debt the shop has WRITTEN OFF is gone from the AR book (`get_ar_aging_report`
/// selects only open/partial) — but the credit ceiling still counted it, because the
/// ceiling reads `payments.settled_at` and a write-off never stamps it. The customer
/// stayed blocked by a debt nobody can collect and no screen shows.
#[test]
fn credit_ceiling_ignores_a_receivable_that_was_written_off() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CREDIT-SKU-4");
    crate::Settings::set_credit_enabled(&conn, true).unwrap();
    crate::Settings::set_credit_max_limit(&conn, 5000).unwrap();
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at)
         VALUES ('cust-w', 'Customer W', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let mut sale_1 = single_line_sale("CREDIT-SKU-4", Some("cashier-1"));
    sale_1.total = price(3000);
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale_1,
        None,
        &[],
        &credit_tender(3000, Some("Customer W")),
        "cashier-1",
        None,
        &[],
        false,
    )
    .expect("first credit sale within the limit must succeed");

    let sale_id: String = conn
        .query_row(
            "SELECT id FROM sales ORDER BY rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let receivable = s
        .create_receivable(&crate::receivable::NewReceivable {
            tenant_id: "default".into(),
            customer_id: "cust-w".into(),
            sale_id: Some(sale_id),
            source: "pos".into(),
            reference: "KASBON-W".into(),
            amount: price(3000),
            due_date: None,
            note: String::default(),
        })
        .unwrap();
    s.write_off_receivable("default", &receivable.id)
        .expect("write-off must succeed");

    let mut sale_2 = single_line_sale("CREDIT-SKU-4", Some("cashier-1"));
    sale_2.total = price(3000);
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale_2,
        None,
        &[],
        &credit_tender(3000, Some("Customer W")),
        "cashier-1",
        None,
        &[],
        false,
    )
    .expect("a written-off debt cannot keep consuming the ceiling");
}

/// CREDIT-CEILING-SUMS-CURRENCIES-01: the outstanding-credit query is a
/// `SUM(p.amount_minor)` with no currency predicate, compared against one
/// `credit.max_limit` figure. A customer's USD credit and IDR credit are minor units
/// of different currencies, so the sum is meaningless in either denomination — here it
/// blocks a USD sale that is comfortably inside the ceiling because an unrelated IDR
/// debt is added to it.
#[test]
fn the_credit_ceiling_does_not_add_a_debt_in_another_currency() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CREDIT-SKU-MIXED");
    crate::Settings::set_credit_enabled(&conn, true).unwrap();
    crate::Settings::set_credit_max_limit(&conn, 50_000).unwrap();

    // An old, still-unsettled credit sale denominated in IDR — 40,000 IDR minor units.
    conn.execute(
        "INSERT INTO sales (id, customer_id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('credit-legacy-idr', NULL, 40000, 'IDR', 0, 'completed', '2026-07-01T00:00:00Z', '2026-07-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at, gateway_reference)
         VALUES ('pay-legacy-idr', 'credit-legacy-idr', 'credit', 40000, 'IDR', '2026-07-01T00:00:00Z', 'Customer C')",
        [],
    )
    .unwrap();

    // A new USD credit sale of 20,000 USD minor is inside a 50,000 ceiling on its own.
    let mut sale = single_line_sale("CREDIT-SKU-MIXED", Some("cashier-1"));
    sale.total = price(20_000);
    let result = s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &credit_tender(20_000, Some("Customer C")),
        "cashier-1",
        None,
        &[],
        false,
    );
    assert!(
        result.is_ok(),
        "an IDR debt must not consume a USD ceiling: {result:?}"
    );
}

fn seed_customer(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES (?1, 'Kasbon Customer', '2025-01-01', '2025-01-01')",
        rusqlite::params![id],
    )
    .unwrap();
}

fn pay_later_tender(amount_minor: i64) -> Vec<crate::PaymentSplitArg> {
    vec![crate::PaymentSplitArg {
        method: "pay_later".into(),
        amount_minor,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }]
}

#[test]
fn a_pay_later_settlement_records_the_debt_in_its_own_transaction() {
    // RECEIVABLE-WRITTEN-AFTER-COMMIT-01: the POS created the receivable with a
    // SECOND IPC after the sale committed and swallowed the failure, so a shop
    // whose receivables:create was revoked mid-shift completed a kasbon sale that
    // no customer ever owed — invisible to the Kasbon screen, uncollectable, and
    // still counted by the checkout credit ceiling.
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CHECKOUT-SKU");
    seed_customer(&conn, "cust-kasbon");
    let mut sale = single_line_sale("CHECKOUT-SKU", Some("cashier-1"));
    sale.customer_id = Some("cust-kasbon".into());

    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &pay_later_tender(1000),
        "cashier-1",
        None,
        &[],
        false,
    )
    .unwrap();

    let (amount, currency, sale_id): (i64, String, String) = conn
        .query_row(
            "SELECT amount_minor, currency, sale_id FROM receivables WHERE customer_id = 'cust-kasbon'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("the deferred tender must have raised a receivable");
    assert_eq!(amount, 1000, "the debt is the deferred portion");
    assert_eq!(currency, "USD");
    assert_eq!(sale_id, sale.id);
}

#[test]
fn a_cash_settlement_raises_no_receivable() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "CHECKOUT-SKU");
    seed_customer(&conn, "cust-kasbon");
    let mut sale = single_line_sale("CHECKOUT-SKU", Some("cashier-1"));
    sale.customer_id = Some("cust-kasbon".into());

    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &tender(1000),
        "cashier-1",
        None,
        &[],
        false,
    )
    .unwrap();

    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM receivables", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "collected money owes nothing");
}

// ── ADR-82: gift-card redemption happens inside this settlement ───────────

fn seed_user_row(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT OR IGNORE INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-owner', 'Owner', 'Owner role', '[\"*\"]',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at)
         VALUES (?1, ?2, 'hash', ?3, 'role-owner',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        rusqlite::params![id, id, id],
    )
    .unwrap();
}

/// A tender that carries the card number where every other gateway tender
/// carries its reference — the only channel a settlement has into the card.
fn gift_card_split(card_number: &str, amount_minor: i64) -> crate::PaymentSplitArg {
    crate::PaymentSplitArg {
        method: "gift_card".into(),
        amount_minor,
        gateway_reference: Some(card_number.into()),
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }
}

fn balance_of(conn: &Connection, card_number: &str) -> i64 {
    conn.query_row(
        "SELECT current_balance_minor FROM gift_cards WHERE card_number = ?1",
        rusqlite::params![card_number],
        |r| r.get(0),
    )
    .unwrap()
}

fn redeem_rows(conn: &Connection, sale_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM gift_card_transactions
         WHERE sale_id = ?1 AND txn_type = 'redeem'",
        rusqlite::params![sale_id],
        |r| r.get(0),
    )
    .unwrap()
}

fn payment_rows(conn: &Connection, sale_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM payments WHERE sale_id = ?1",
        rusqlite::params![sale_id],
        |r| r.get(0),
    )
    .unwrap()
}

fn issue_card(conn: &Connection, card_number: &str, amount_minor: i64) {
    store(conn)
        .issue_gift_card(crate::gift_card::IssueGiftCardInput {
            card_number: card_number.into(),
            initial_amount_minor: amount_minor,
            currency: "USD".into(),
            issued_to: None,
            created_by: "cashier-1".into(),
            expiry_date: None,
        })
        .unwrap();
}

/// D1/D2/D4/D5: one settlement transaction debits the card, writes the gift
/// ledger row AND the tender row, and closes the sale's amount due. A card
/// tender outside this transaction cannot exist any more, so this is the whole
/// money path.
#[test]
fn gift_card_tender_debits_the_card_and_writes_one_tender_row() {
    let conn = fresh();
    seed_user_row(&conn, "cashier-1");
    seed_stocked_product(&conn, "SKU-GC-1");
    seed_terminal(&conn, "term-gc");
    issue_card(&conn, "GC-CHK-1", 50_000);

    let sale = single_line_sale("SKU-GC-1", Some("cashier-1"));
    let result = store(&conn)
        .complete_sale_deduction_with_locations(
            &sale,
            None,
            &[],
            &[gift_card_split("GC-CHK-1", 1000)],
            "cashier-1",
            Some("term-gc"),
            &[],
        )
        .expect("a gift-card tender inside an open sale must settle");

    // The card was debited exactly once, and the ledger names this sale.
    assert_eq!(balance_of(&conn, "GC-CHK-1"), 49_000);
    assert_eq!(redeem_rows(&conn, &result.sale_id), 1);
    // Exactly one tender row, method and reference carrying the card.
    assert_eq!(payment_rows(&conn, &result.sale_id), 1);
    let (method, amount, reference, currency): (String, i64, Option<String>, String) = conn
        .query_row(
            "SELECT method, amount_minor, gateway_reference, currency
             FROM payments WHERE sale_id = ?1",
            rusqlite::params![result.sale_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(method, "gift_card");
    assert_eq!(amount, 1000);
    assert_eq!(reference.as_deref(), Some("GC-CHK-1"));
    assert_eq!(currency, "USD");
    // The sale stayed open and its amount due is now zero.
    let (status, due): (String, i64) = conn
        .query_row(
            "SELECT status,
                    total_minor - COALESCE((SELECT SUM(amount_minor) FROM payments p
                                            WHERE p.sale_id = sales.id), 0)
             FROM sales WHERE id = ?1",
            rusqlite::params![result.sale_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, "pending");
    assert_eq!(due, 0, "the tender must close the sale's amount due");
}

/// D2/D6: a gift-card tender with no card number cannot be settled, and a
/// refusal writes nothing at all.
#[test]
fn gift_card_tender_without_a_card_reference_is_refused() {
    let conn = fresh();
    seed_user_row(&conn, "cashier-1");
    seed_stocked_product(&conn, "SKU-GC-2");
    seed_terminal(&conn, "term-gc");
    issue_card(&conn, "GC-CHK-2", 50_000);

    let mut split = gift_card_split("GC-CHK-2", 1000);
    split.gateway_reference = None;
    let sale = single_line_sale("SKU-GC-2", Some("cashier-1"));
    let err = store(&conn)
        .complete_sale_deduction_with_locations(
            &sale,
            None,
            &[],
            &[split],
            "cashier-1",
            Some("term-gc"),
            &[],
        )
        .expect_err("a gift-card tender without a card number must be refused");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "gateway_reference",
                ..
            }
        ),
        "expected the gateway_reference Validation, got: {err}"
    );
    assert_eq!(sale_count(&conn), 0, "a refused tender writes no sale");
    assert_eq!(
        payment_rows(&conn, &sale.id),
        0,
        "no tender row may be written"
    );
    assert_eq!(
        redeem_rows(&conn, &sale.id),
        0,
        "no ledger row may be written"
    );
    assert_eq!(balance_of(&conn, "GC-CHK-2"), 50_000);
}

/// D1's rollback property, measured at the settlement door: the card is debited
/// inside the transaction, a later insert in the SAME transaction fails on a
/// duplicate idempotency key, and the whole thing — debit, ledger, tenders, sale
/// — disappears.
#[test]
fn a_settlement_that_rolls_back_after_the_debit_leaves_the_card_untouched() {
    let conn = fresh();
    seed_user_row(&conn, "cashier-1");
    seed_stocked_product(&conn, "SKU-GC-3");
    seed_terminal(&conn, "term-gc");
    issue_card(&conn, "GC-CHK-3", 50_000);

    // 500 gift card + 500 cash split into two halves sharing one idempotency
    // key: the second insert collides AFTER the gift-card debit.
    let mut splits = vec![gift_card_split("GC-CHK-3", 500)];
    splits.extend(tender_with_colliding_keys(500));
    let sale = single_line_sale("SKU-GC-3", Some("cashier-1"));
    let err = store(&conn)
        .complete_sale_deduction_with_locations(
            &sale,
            None,
            &[],
            &splits,
            "cashier-1",
            Some("term-gc"),
            &[],
        )
        .expect_err("the duplicate idempotency key must fail the settlement");
    assert!(
        format!("{err:?}").to_lowercase().contains("idempotency")
            || matches!(err, CoreError::Db(_)),
        "expected the tender insert to fail, got: {err}"
    );

    assert_eq!(
        balance_of(&conn, "GC-CHK-3"),
        50_000,
        "a rolled-back settlement must leave the card untouched"
    );
    assert_eq!(
        redeem_rows(&conn, &sale.id),
        0,
        "the ledger row rolls back too"
    );
    assert_eq!(
        payment_rows(&conn, &sale.id),
        0,
        "no tender row may survive"
    );
    assert_eq!(sale_count(&conn), 0, "no sale row may survive");
}

/// D6: the shortfall-retry door writes its sale row terminal in the same
/// transaction, so it has no open sale whose due could bound a debit — it
/// refuses a gift-card tender instead of recording one the card never paid.
#[test]
fn the_shortfall_door_refuses_gift_card_tenders() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SKU-GC-4");
    seed_rail_surface(&conn, "ent-gc-sf", &["cash", "gift_card"]);

    let mut sale = single_line_sale("SKU-GC-4", Some("cashier-1"));
    sale.payment_method = Some("split".into());
    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &[gift_card_split("GC-NEVER-DEBITED", 1000)],
            "cashier-1",
            None,
            &[],
            &[],
        )
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "payment_method", "wrong field: {field}");
            assert!(
                message.contains("ADR-82"),
                "the refusal must cite the ruling: {message}"
            );
        }
        other => panic!("expected a Validation, got {other:?}"),
    }
    assert_eq!(sale_count(&conn), 0, "a refused tender writes no sale");
}

// ── ADR-89 capture seat (checkout) ──────────────────────────────

fn webhook_events(conn: &Connection) -> Vec<(String, String, String)> {
    conn.prepare("SELECT type, entity_id, body FROM webhook_events ORDER BY type, entity_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

/// Events of one type only. A stock-deducting sale also captures
/// `stock.changed` (ADR-89 section 9), so the total row count is
/// not the count of any one sale event.
fn webhook_events_of_type(conn: &Connection, event_type: &str) -> Vec<(String, String, String)> {
    webhook_events(conn)
        .into_iter()
        .filter(|event| event.0 == event_type)
        .collect()
}

/// Checkout captures exactly one sale.completed with status pending
/// (plus the deduction's stock.changed, ADR-89 section 9), and
/// finalize (a shared helper) captures nothing more.
#[test]
fn checkout_captures_pending_sale_completed_once_even_after_finalize() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "WH-CHECKOUT-SKU");
    let sale = single_line_sale("WH-CHECKOUT-SKU", Some("cashier-1"));
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &tender(1000),
        "cashier-1",
        None,
        &[],
        false,
    )
    .unwrap();
    let completed = webhook_events_of_type(&conn, "sale.completed");
    assert_eq!(
        completed.len(),
        1,
        "one sale.completed at settlement: {completed:?}"
    );
    assert_eq!(completed[0].1, sale.id);
    let body: serde_json::Value = serde_json::from_str(&completed[0].2).unwrap();
    assert_eq!(body["data"]["status"], "pending");
    // The deduction itself announces too (ADR-89 section 9): one
    // stock.changed for the sold line, absolute qty after the sale.
    let stock = webhook_events_of_type(&conn, "stock.changed");
    assert_eq!(stock.len(), 1, "{stock:?}");
    let stock_body: serde_json::Value = serde_json::from_str(&stock[0].2).unwrap();
    assert_eq!(stock_body["data"]["sku"], "WH-CHECKOUT-SKU");
    assert_eq!(stock_body["data"]["delta"], -1);
    assert_eq!(stock_body["data"]["qty"], 9);
    assert_eq!(stock_body["data"]["reason"], "sale");
    let total_before_finalize = webhook_events(&conn).len();
    s.finalize_sale(&sale.id).unwrap();
    s.finalize_sale(&sale.id).unwrap();
    assert_eq!(
        webhook_events_of_type(&conn, "sale.completed").len(),
        1,
        "finalize captures no second sale.completed"
    );
    assert_eq!(
        webhook_events(&conn).len(),
        total_before_finalize,
        "finalize captures nothing at all"
    );
}

/// A failure after the capture seat rolls the event back with the sale.
#[test]
fn checkout_rollback_leaves_no_webhook_event() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "WH-ROLLBACK-SKU");
    let sale = single_line_sale("WH-ROLLBACK-SKU", Some("cashier-1"));
    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &tender_with_colliding_keys(1000),
            "cashier-1",
            None,
            &[],
            false,
        )
        .unwrap_err();
    assert!(err.to_string().contains("idempotency_key"));
    assert_eq!(webhook_events(&conn).len(), 0);
    assert_eq!(sale_count(&conn), 0);
}
