use super::*;
use crate::db::tax::MAX_TAX_RATE_BPS;
use crate::migrations;
use crate::{Cart, CartLine, Refund, RefundLine, SaleStatus, Sku};
use rusqlite::Connection;
use std::collections::HashSet;

/// A provisioned store database.
///
/// ADR #56 §2.6 stopped the baseline migration seeding the `Default Store`
/// location, the five `default-*` workspaces and the BOOTSTRAP_FREE
/// subscription — `provision_device` creates them now, in one transaction.
/// These tests exercise layers BELOW provisioning, so they run against what
/// provisioning produces. See `migrations::seed_provisioned_baseline`.
fn fresh() -> Connection {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    conn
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

fn make_cart() -> Cart {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, price(350)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("BAGEL"), 1, price(450)))
        .unwrap();
    cart
}

// ── Sale CRUD ────────────────────────────────────────────────

#[test]
fn create_sale_persists_header() {
    let conn = fresh();
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    store(&conn).create_sale(&sale).unwrap();

    let loaded = store(&conn).get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.id, sale.id);
    assert_eq!(loaded.status, SaleStatus::Pending);
    assert_eq!(loaded.total.minor_units, 1150);
    assert_eq!(loaded.line_count, 2);

    // The desktop Store stamps the same identity contract as the cloud
    // REST path: every sale belongs to the `default` tenant.
    let tenant: String = conn
        .query_row(
            "SELECT tenant_id FROM sales WHERE id = ?1",
            [&sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tenant, "default");
}

// F2-7 read half: the F2 audit stamp rides its own column (20260930), and the
// read surface must round-trip it WITHOUT widening the Sale domain struct —
// a getter was chosen deliberately (see sale_tax_estimate_note's doc).
#[test]
fn sale_tax_estimate_note_round_trips_and_defaults_to_none() {
    let conn = fresh();
    let store = store(&conn);
    let sale = Sale::from_cart(&make_cart()).unwrap();
    store.create_sale(&sale).unwrap();

    // An unstamped sale — the shape every pre-F2-5 writer produces — reads
    // back as None: absence is the honest answer, never a claim.
    assert_eq!(store.sale_tax_estimate_note(&sale.id).unwrap(), None);
    // Unknown sale id: None, not an error (the history row may outlive its
    // detail in a concurrent delete; no error path to surface).
    assert_eq!(store.sale_tax_estimate_note("no-such-sale").unwrap(), None);

    // A stamped sale round-trips the free-text note byte-for-byte (the F2-5
    // JSON shape is core-authored prose at rest; the reader does not parse it).
    let stamp = r#"{"estimated":true,"claim":1200,"verified":1180,"delta":-20}"#;
    conn.execute(
        "UPDATE sales SET tax_estimate_note = ?1 WHERE id = ?2",
        rusqlite::params![stamp, sale.id],
    )
    .unwrap();
    assert_eq!(
        store.sale_tax_estimate_note(&sale.id).unwrap().as_deref(),
        Some(stamp)
    );
}

// CUR-02: multi-currency tender metadata must round-trip atomically with
// the sale. Single-currency sales persist NULLs; multi-currency sales
// persist base currency / base total / rate.
#[test]
fn create_sale_persists_tender_currency_metadata() {
    let conn = fresh();
    let store = store(&conn);

    // Multi-currency: USD 11.50 of base money charged in IDR at 1 USD = 16 000 IDR
    // (rate in millionths), i.e. IDR 184 000. The triple must be COHERENT since
    // 2026-12-23 (`validate_tender_currency_metadata`), so the sale currency is
    // the tender currency here, not the base one.
    let idr: Currency = "IDR".parse().unwrap();
    let mut idr_cart = Cart::new(idr);
    idr_cart
        .add_line(CartLine::new(
            Sku::new("COFFEE"),
            2,
            Money {
                minor_units: 80_000,
                currency: idr,
            },
        ))
        .unwrap();
    idr_cart
        .add_line(CartLine::new(
            Sku::new("BAGEL"),
            1,
            Money {
                minor_units: 24_000,
                currency: idr,
            },
        ))
        .unwrap();
    let mut sale = Sale::from_cart(&idr_cart).unwrap();
    sale.base_currency = Some("USD".into());
    sale.base_total_minor = Some(1_150);
    sale.tender_rate_millionths = Some(16_000_000_000);
    store.create_sale(&sale).unwrap();

    let loaded = store.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.base_currency.as_deref(), Some("USD"));
    assert_eq!(loaded.base_total_minor, Some(1_150));
    assert_eq!(loaded.tender_rate_millionths, Some(16_000_000_000));
    assert_eq!(
        loaded.currency, idr,
        "the row is written in its tender currency"
    );

    // Single-currency (default): all three must be None.
    let plain = Sale::from_cart(&make_cart()).unwrap();
    store.create_sale(&plain).unwrap();
    let loaded_plain = store.get_sale(&plain.id).unwrap().unwrap();
    assert_eq!(loaded_plain.base_currency, None);
    assert_eq!(loaded_plain.base_total_minor, None);
    assert_eq!(loaded_plain.tender_rate_millionths, None);
}

#[test]
fn test_sales_history_cap_free_tier() {
    // C1.2: the Free tier caps history to the last 30 days; the list
    // command drops older rows and flags `capped` so the UI can show the
    // upgrade teaser. Unlimited tiers return everything, uncapped.
    let conn = fresh();
    let store = store(&conn);

    let mut recent = Sale::from_cart(&make_cart()).unwrap();
    recent.created_at = chrono::Utc::now().to_rfc3339();
    let mut old = Sale::from_cart(&make_cart()).unwrap();
    old.created_at = (chrono::Utc::now() - chrono::Duration::days(40)).to_rfc3339();
    store.create_sale(&recent).unwrap();
    store.create_sale(&old).unwrap();

    // Capped window (e.g. 30 days for demonstration — the real Free-tier
    // window is 90 days / 3 months): only the recent sale survives, capped=true.
    let (capped_sales, capped) = store.list_sales_with_history_cap(Some(30)).unwrap();
    assert!(
        capped,
        "capped window must flag the history window as capped"
    );
    assert_eq!(capped_sales.len(), 1, "40-day-old sale must be excluded");
    assert_eq!(capped_sales[0].id, recent.id);

    // Plus/Pro/Premium (no window): everything, capped=false.
    let (all_sales, capped) = store.list_sales_with_history_cap(None).unwrap();
    assert!(!capped);
    assert_eq!(all_sales.len(), 2);

    // The plain list_sales() path stays uncapped.
    assert_eq!(store.list_sales().unwrap().len(), 2);
}

#[test]
fn test_sales_history_cap_bounded_respects_limits_and_offsets() {
    let conn = fresh();
    let store = store(&conn);

    for i in 0..5 {
        let mut s = Sale::from_cart(&make_cart()).unwrap();
        s.created_at = (chrono::Utc::now() - chrono::Duration::hours(i)).to_rfc3339();
        store.create_sale(&s).unwrap();
    }

    // Limit 2 without offset
    let (paged, capped) = store
        .list_sales_with_history_cap_bounded(None, Some(2), None)
        .unwrap();
    assert!(!capped);
    assert_eq!(paged.len(), 2);

    // Limit 2 with offset 2
    let (paged2, _) = store
        .list_sales_with_history_cap_bounded(None, Some(2), Some(2))
        .unwrap();
    assert_eq!(paged2.len(), 2);
    assert_ne!(paged[0].id, paged2[0].id);

    // Limit 2 with offset 4
    let (paged3, _) = store
        .list_sales_with_history_cap_bounded(None, Some(2), Some(4))
        .unwrap();
    assert_eq!(paged3.len(), 1);

    // Offset without a limit: every row after the skip, like the other
    // bounded list queries (`LIMIT -1 OFFSET n` in SQLite).
    let (tail, _) = store
        .list_sales_with_history_cap_bounded(None, None, Some(2))
        .unwrap();
    assert_eq!(tail.len(), 3);
    assert_eq!(tail[0].id, paged2[0].id);
}

#[test]
fn create_sale_persists_lines() {
    let conn = fresh();
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    store(&conn).create_sale(&sale).unwrap();

    let loaded = store(&conn).get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.lines.len(), 2);
    assert_eq!(loaded.lines[0].sku, "COFFEE");
    assert_eq!(loaded.lines[0].qty, 2);
    assert_eq!(loaded.lines[0].unit_price.minor_units, 350);
    assert_eq!(loaded.lines[0].line_total.minor_units, 700);
    assert_eq!(loaded.lines[0].line_position, 1);
    assert_eq!(loaded.lines[1].sku, "BAGEL");
    assert_eq!(loaded.lines[1].line_position, 2);
}

#[test]
fn create_sale_snapshots_product_cost_at_checkout() {
    let conn = fresh();
    let s = store(&conn);

    // A product with a known HPP: the snapshot must freeze it into the
    // line at write time (ADR #36 reporting follow-up).
    s.create_product("STEAK", "STEAK", price(2500), None, None, 100, None)
        .unwrap();
    conn.execute(
        "UPDATE products SET cost_minor = 800 WHERE sku = 'STEAK'",
        [],
    )
    .unwrap();
    let sale = make_single_line_sale("STEAK", 2, 2500);
    s.create_sale(&sale).unwrap();

    let cost: Option<i64> = conn
        .query_row(
            "SELECT cost_minor FROM sale_lines WHERE sku = 'STEAK'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        cost,
        Some(800),
        "product cost must be frozen into the line at checkout"
    );

    // A product without a cost set (0 = unset) must snapshot as NULL,
    // never 0 — otherwise the reporting fallback to a later-set product
    // cost would be shadowed.
    s.create_product("FREE", "FREE", price(500), None, None, 100, None)
        .unwrap();
    let sale2 = make_single_line_sale("FREE", 1, 500);
    s.create_sale(&sale2).unwrap();
    let cost2: Option<i64> = conn
        .query_row(
            "SELECT cost_minor FROM sale_lines WHERE sku = 'FREE'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cost2, None, "unset cost must snapshot as NULL, not 0");
}

#[test]
fn create_sale_empty_cart() {
    let conn = fresh();
    let cart = Cart::new(usd());
    let sale = Sale::from_cart(&cart).unwrap();
    store(&conn).create_sale(&sale).unwrap();
    let loaded = store(&conn).get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.line_count, 0);
    assert_eq!(loaded.lines.len(), 0);
    assert_eq!(loaded.total.minor_units, 0);
}

// MONEY-07: create_sale is the legacy global-db import door (kasirmu-cli
// deserializes a Sale straight from JSON payloads, bypassing CartLine's
// qty > 0 assert). Every money/qty field must be validated the same way
// the complete_sale* entry points were in MONEY-06, or a hostile import
// writes negative ledger rows.
#[test]
fn create_sale_rejects_negative_line_qty() {
    let conn = fresh();
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.lines[0].qty = -2;

    let err = store(&conn).create_sale(&sale).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "qty"));
    assert!(store(&conn).get_sale(&sale.id).unwrap().is_none());
}

/// F09 (round 110): ZERO is not a quantity either. Every one of these
/// boundaries tested `< 0` while its own message said "must be positive", so a
/// line with `qty: 0` was accepted -- reachable through `create_sale`, the
/// legacy import door the CLI and the sync drain deserialize into (no
/// `CartLine` assert on that path), which books a zero-quantity sale line, a
/// zero-value ledger row and a receipt line for nothing. Positive means `> 0`.
#[test]
fn create_sale_rejects_zero_line_qty() {
    let conn = fresh();
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.lines[0].qty = 0;

    match store(&conn).create_sale(&sale) {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "qty"),
        other => panic!("a zero-quantity line must be refused on qty, got {other:?}"),
    }
    assert!(store(&conn).get_sale(&sale.id).unwrap().is_none());
}

#[test]
fn create_sale_rejects_negative_line_total() {
    let conn = fresh();
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.lines[0].line_total = price(-500);

    let err = store(&conn).create_sale(&sale).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "line_total"));
    assert!(store(&conn).get_sale(&sale.id).unwrap().is_none());
}

#[test]
fn create_sale_rejects_negative_total() {
    let conn = fresh();
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.total = price(-700);

    let err = store(&conn).create_sale(&sale).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "total"));
    assert!(store(&conn).get_sale(&sale.id).unwrap().is_none());
}

#[test]
fn create_sale_rejects_negative_tendered_minor() {
    let conn = fresh();
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.tendered_minor = Some(-500);

    let err = store(&conn).create_sale(&sale).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "tendered_minor"));
    assert!(store(&conn).get_sale(&sale.id).unwrap().is_none());
}

#[test]
fn create_sale_rejects_negative_subtotal() {
    let conn = fresh();
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.subtotal = price(-1150);

    let err = store(&conn).create_sale(&sale).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "subtotal"));
    assert!(store(&conn).get_sale(&sale.id).unwrap().is_none());
}

#[test]
fn create_sale_rejects_negative_tax_total() {
    let conn = fresh();
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.tax_total = price(-100);

    let err = store(&conn).create_sale(&sale).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "tax_total"));
    assert!(store(&conn).get_sale(&sale.id).unwrap().is_none());
}

#[test]
fn create_sale_rejects_negative_line_tax_amount() {
    let conn = fresh();
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.lines[0].tax_amount = price(-10);

    let err = store(&conn).create_sale(&sale).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "tax_amount"));
    assert!(store(&conn).get_sale(&sale.id).unwrap().is_none());
}

#[test]
fn list_sales_empty_db() {
    let conn = fresh();
    let sales = store(&conn).list_sales().unwrap();
    assert_eq!(sales, []);
}

#[test]
fn list_sales_returns_all() {
    let conn = fresh();
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    store(&conn).create_sale(&sale).unwrap();

    let mut cart2 = Cart::new(usd());
    cart2
        .add_line(CartLine::new(Sku::new("TEA"), 1, price(200)))
        .unwrap();
    let sale2 = Sale::from_cart(&cart2).unwrap();
    store(&conn).create_sale(&sale2).unwrap();

    let sales = store(&conn).list_sales().unwrap();
    assert_eq!(sales.len(), 2);
    // Most recent first.
    assert_eq!(sales[0].id, sale2.id);
    assert_eq!(sales[1].id, sale.id);
    // Lines should be empty (not loaded).
    assert_eq!(sales[0].lines, []);
}

#[test]
fn get_sale_not_found() {
    let conn = fresh();
    let result = store(&conn).get_sale("nope").unwrap();
    assert!(result.is_none());
}

#[test]
fn update_sale_status_active() {
    let conn = fresh();
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    store(&conn).create_sale(&sale).unwrap();

    let updated = store(&conn)
        .update_sale_status(&sale.id, SaleStatus::Active)
        .unwrap();
    assert_eq!(updated.status, SaleStatus::Active);
    assert_ne!(updated.updated_at, "");
}

#[test]
fn update_sale_status_full_flow() {
    let conn = fresh();
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    store(&conn).create_sale(&sale).unwrap();

    // Pending -> Active.
    let s = store(&conn)
        .update_sale_status(&sale.id, SaleStatus::Active)
        .unwrap();
    assert_eq!(s.status, SaleStatus::Active);

    // Active -> Completed.
    let s = store(&conn)
        .update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();
    assert_eq!(s.status, SaleStatus::Completed);

    // Terminal -> rejected (Completed -> Voided is invalid).
    let err = store(&conn)
        .update_sale_status(&sale.id, SaleStatus::Voided)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }));
}

#[test]
fn update_sale_status_not_found() {
    let conn = fresh();
    let err = store(&conn)
        .update_sale_status("nope", SaleStatus::Active)
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn update_sale_status_invalid_transition() {
    let conn = fresh();
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    store(&conn).create_sale(&sale).unwrap();

    // Pending -> Completed is invalid.
    let err = store(&conn)
        .update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }));
}

// ── Export / Report ───────────────────────────────────────────

#[test]
fn product_margins_between_aggregates_cost_and_revenue() {
    let conn = fresh();
    let s = store(&conn);
    s.create_product(
        "SKU-MARGIN",
        "Margin Item",
        price(1000),
        None,
        None,
        100,
        None,
    )
    .unwrap();
    conn.execute(
        "UPDATE products SET cost_minor = 400 WHERE sku = 'SKU-MARGIN'",
        [],
    )
    .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("SKU-MARGIN"), 2, price(1000)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    sale.created_at = now.clone();
    sale.updated_at = now;
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();

    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let rows = s.product_margins_between(&today, &today).unwrap();
    assert_eq!(rows.len(), 1, "one product, one currency: {rows:?}");
    let row = &rows[0];
    assert_eq!(row.sku, "SKU-MARGIN");
    assert_eq!(row.name, "Margin Item");
    assert_eq!(row.currency, "USD");
    assert_eq!(row.qty, 2);
    assert_eq!(row.revenue_minor, 2000);
    assert_eq!(row.cost_minor, 800);
    assert_eq!(row.margin_minor, 1200);
    assert!(
        (row.margin_percent - 60.0).abs() < 1e-9,
        "margin percent: {}",
        row.margin_percent
    );

    let past = s
        .product_margins_between("2000-01-01", "2000-01-02")
        .unwrap();
    assert!(
        past.is_empty(),
        "a far-past window reports nothing: {past:?}"
    );
}

#[test]
fn export_daily_summary_empty() {
    let conn = fresh();
    let rows = store(&conn).export_daily_summary().unwrap();
    assert!(rows.is_empty(), "no sales today → empty");
}

#[test]
fn export_sales_by_hour_empty() {
    let conn = fresh();
    let rows = store(&conn).export_sales_by_hour().unwrap();
    assert!(rows.is_empty());
}

// ── Held Carts ───────────────────────────────────────────────

#[test]
fn hold_cart_creates_and_list() {
    let conn = fresh();
    let s = store(&conn);
    let id = s
        .hold_cart("Cart 1", r#"{"items":[]}"#, 0, 0, "USD", "hold", None, None)
        .unwrap();
    assert_ne!(id, "");

    let carts = s.list_held_carts().unwrap();
    assert_eq!(carts.len(), 1);
    assert_eq!(carts[0].label, "Cart 1");
    assert_eq!(carts[0].total_minor, 0);
}

#[test]
fn hold_cart_roundtrips_deduction_location_id() {
    let conn = fresh();
    let s = store(&conn);
    // Need to insert an inventory location first (FK constraint).
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES ('loc-wh-a', 'Warehouse A', 'warehouse')",
        [],
    )
    .unwrap();

    let id = s
        .hold_cart(
            "Loc-Locked",
            r#"{"items":[{"sku":"COFFEE","qty":2}]}"#,
            2,
            700,
            "USD",
            "hold",
            None,
            Some("loc-wh-a"),
        )
        .unwrap();

    // Verify get_held_cart returns the deduction_location_id.
    let full = s.get_held_cart(&id).unwrap().unwrap();
    assert_eq!(
        full.deduction_location_id.as_deref(),
        Some("loc-wh-a"),
        "deduction_location_id must roundtrip through hold_cart → get_held_cart"
    );
}

#[test]
fn hold_cart_with_items() {
    let conn = fresh();
    let s = store(&conn);
    s.hold_cart(
        "Active Cart",
        r#"{"lines":[{"sku":"COFFEE","qty":2}]}"#,
        2,
        700,
        "USD",
        "hold",
        None,
        None,
    )
    .unwrap();

    let carts = s.list_held_carts().unwrap();
    assert_eq!(carts.len(), 1);
    assert_eq!(carts[0].item_count, 2);
    assert_eq!(carts[0].total_minor, 700);
    assert_eq!(carts[0].currency, "USD");
}

#[test]
fn get_held_cart_found() {
    let conn = fresh();
    let s = store(&conn);
    let id = s
        .hold_cart(
            "Test Cart",
            "{\"data\":\"value\"}",
            3,
            1500,
            "EUR",
            "hold",
            None,
            None,
        )
        .unwrap();

    let full = s.get_held_cart(&id).unwrap().unwrap();
    assert_eq!(full.label, "Test Cart");
    assert_eq!(full.cart_data, "{\"data\":\"value\"}");
    assert_eq!(full.item_count, 3);
    assert_eq!(full.total_minor, 1500);
    assert_eq!(full.currency, "EUR");
    assert_ne!(full.created_at, "");
}

#[test]
fn get_held_cart_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let result = s.get_held_cart("nonexistent-id").unwrap();
    assert!(result.is_none());
}

#[test]
fn list_held_carts_empty() {
    let conn = fresh();
    let s = store(&conn);
    let carts = s.list_held_carts().unwrap();
    assert!(carts.is_empty());
}

#[test]
fn delete_held_cart_removes() {
    let conn = fresh();
    let s = store(&conn);
    let id = s
        .hold_cart("Delete Me", "{}", 0, 0, "USD", "hold", None, None)
        .unwrap();
    s.delete_held_cart(&id).unwrap();
    let result = s.get_held_cart(&id).unwrap();
    assert!(result.is_none());
}

#[test]
fn delete_held_cart_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.delete_held_cart("nope").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "held_cart"));
}

#[test]
fn hold_cart_strips_label_whitespace() {
    let conn = fresh();
    let s = store(&conn);
    let id = s
        .hold_cart("  My Cart  ", "{}", 0, 0, "USD", "hold", None, None)
        .unwrap();
    let full = s.get_held_cart(&id).unwrap().unwrap();
    assert_eq!(full.label, "My Cart", "label should be trimmed");
}

// ── Open Bills ───────────────────────────────────────────────

#[test]
fn open_bill_persists_across_shifts() {
    let conn = fresh();
    let s = store(&conn);

    // Seed two users and a terminal.
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
           ('role-staff', 'staff', 'Staff', '[]', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at) VALUES
           ('user-morning', 'alice', 'hash', 'Alice', 'role-staff', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
           ('user-evening', 'bob', 'hash', 'Bob', 'role-staff', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    ).unwrap();

    // ── Morning shift ──
    let shift_morning = s.open_shift("user-morning", None, 200).unwrap();

    // Create an open bill.
    let _bill_id = s
        .hold_cart(
            "Table 4 — John",
            r#"{"lines":[{"sku":"STEAK","qty":1,"unit_price":1500}]}"#,
            1,
            1500,
            "USD",
            "open_bill",
            Some("John"),
            None,
        )
        .unwrap();

    // Open bill shows up immediately.
    let open = s.list_open_bills().unwrap();
    assert_eq!(open.len(), 1, "open bill visible in same shift");
    assert_eq!(open[0].customer_name.as_deref(), Some("John"));

    // Close morning shift.
    s.close_shift(&shift_morning.id, 1700, None).unwrap();

    // ── Evening shift (different user) ──
    let _shift_evening = s.open_shift("user-evening", None, 500).unwrap();

    // The open bill is still listed — it is NOT scoped to a shift.
    let open = s.list_open_bills().unwrap();
    assert_eq!(open.len(), 1, "open bill visible across shifts");
    assert_eq!(open[0].customer_name.as_deref(), Some("John"));
    assert_eq!(open[0].total_minor, 1500);
    assert_eq!(open[0].currency, "USD");
}

#[test]
fn open_bill_list_excludes_hold_carts() {
    let conn = fresh();
    let s = store(&conn);

    s.hold_cart("Hold 1", "{}", 0, 0, "USD", "hold", None, None)
        .unwrap();
    s.hold_cart("Hold 2", "{}", 0, 0, "USD", "hold", None, None)
        .unwrap();
    s.hold_cart(
        "Table 7 — Mary",
        r#"{"lines":[]}"#,
        2,
        850,
        "USD",
        "open_bill",
        Some("Mary"),
        None,
    )
    .unwrap();

    let open = s.list_open_bills().unwrap();
    assert_eq!(open.len(), 1, "only open bills, not hold carts");
    assert_eq!(open[0].customer_name.as_deref(), Some("Mary"));
}

#[test]
fn open_bill_created_without_customer_name() {
    let conn = fresh();
    let s = store(&conn);

    let id = s
        .hold_cart("Walk-in", "{}", 0, 0, "USD", "open_bill", None, None)
        .unwrap();

    let open = s.list_open_bills().unwrap();
    assert_eq!(open.len(), 1);
    assert!(open[0].customer_name.is_none());
    assert_eq!(open[0].label, "Walk-in");

    // Verify full record.
    let full = s.get_held_cart(&id).unwrap().unwrap();
    assert_eq!(full.bill_type, "open_bill");
    assert!(full.customer_name.is_none());
}

// ── Void Sale ────────────────────────────────────────────────

#[test]
fn void_sale_changes_status_and_logs_audit() {
    let conn = fresh();
    let s = store(&conn);

    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();

    s.void_sale(&sale.id, "user-2", "customer request").unwrap();

    let loaded = s.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.status, SaleStatus::Voided);

    let audit_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'sale.void' AND target_id = ?1",
            rusqlite::params![sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audit_count, 1);
}

#[test]
fn void_sale_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.void_sale("nonexistent", "user-1", "test").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn void_sale_only_active_can_be_voided() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    // Sale is Pending, not Active — void should fail with validation error.
    let err = s.void_sale(&sale.id, "user-1", "test").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn void_sale_completed_cannot_be_voided() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    // Move to Active, then Completed.
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();

    let err = s.void_sale(&sale.id, "user-1", "test").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

/// A second void on an already-voided sale must be REFUSED, not re-applied.
///
/// The guard is in `void_sale` (sales_lifecycle.rs:896-904 pre-check plus the
/// `WHERE id = ?2 AND status = 'active'` compare-and-set at :915-919). The two
/// neighbouring cases pin only that a PENDING and a COMPLETED sale are refused; nothing
/// pinned the re-void, which is the shape a double-clicked Void button produces.
///
/// It matters because the void path WRITES: an audit entry (:916-922) and a void outbox
/// row (`void_sale_writes_one_void_outbox_row`, sales_lifecycle_tests.rs:234). A second
/// pass that slipped through the status guard would append a duplicate audit trail — the
/// record a dispute is settled from — even though the money effect is nil.
#[test]
fn void_sale_refuses_a_second_void_and_writes_no_extra_audit_row() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();

    // The first void is legitimate.
    s.void_sale(&sale.id, "user-1", "first").unwrap();
    let audit_after_first = count_void_audit_rows(&s, &sale.id);
    // Liveness: if the counter reads zero, the equality below is vacuous — it would pass
    // whether or not a second entry were appended.
    assert!(
        audit_after_first > 0,
        "the audit counter saw no void entry at all, so the duplicate check is vacuous",
    );

    // The second must be refused on status, not silently re-applied.
    let err = s.void_sale(&sale.id, "user-1", "second").unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "status"),
        "a re-void must be refused by the status guard, got: {err:?}",
    );

    assert_eq!(
        count_void_audit_rows(&s, &sale.id),
        audit_after_first,
        "a refused re-void must not append a second audit entry",
    );
}

/// How many audit rows record a void of `sale_id`.
///
/// Counted rather than fetched so the assertion is about the DUPLICATE, which is the
/// thing a double-fire would add.
fn count_void_audit_rows(s: &Store, sale_id: &str) -> i64 {
    s.conn
        .query_row(
            // The action string is `sale.void` (sales_lifecycle.rs:1012), not `void`: a
            // first draft used the latter and read 0, which the liveness assertion below
            // is what caught.
            "SELECT COUNT(*) FROM audit_log WHERE target_id = ?1 AND action = 'sale.void'",
            rusqlite::params![sale_id],
            |row| row.get(0),
        )
        .unwrap_or(0)
}

// ── Export with data ─────────────────────────────────────────

#[test]
fn export_daily_summary_with_sales() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    // C5: the export reports COMPLETED sales, so the sale has to be paid
    // before it is revenue. Completing it here rather than asserting on a
    // freshly created (Pending) row is the behaviour change this test used
    // to pin the other way.
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Completed)
        .unwrap();

    // Export uses date('now') so it should find the sale we just created.
    let rows = s.export_daily_summary().unwrap();
    assert!(!rows.is_empty(), "should find today's completed sale");
    assert_eq!(rows[0].total_minor, 1150);
}

#[test]
fn create_sale_with_user_and_discount() {
    let conn = fresh();
    let s = store(&conn);
    let mut cart = make_cart();
    cart.set_discount(
        foundation::Percentage::new(10).unwrap(),
        Some("Loyalty".into()),
    );
    let sale = Sale::from_cart(&cart).unwrap();
    // Add user_id to the sale.
    let sale_with_user = Sale {
        user_id: Some("cashier-1".into()),
        customer_id: None,
        version: 1,
        ..sale
    };
    s.create_sale(&sale_with_user).unwrap();

    let loaded = s.get_sale(&sale_with_user.id).unwrap().unwrap();
    assert_eq!(loaded.user_id, Some("cashier-1".into()));
}

#[test]
fn create_sale_discount_persisted() {
    let conn = fresh();
    let s = store(&conn);
    let mut cart = make_cart();
    cart.set_discount(foundation::Percentage::new(15).unwrap(), Some("VIP".into()));
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let loaded = s.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.discount_percent, 15);
    assert_eq!(loaded.discount_label, Some("VIP".into()));
}

// ── Export with data ─────────────────────────────────────────

// ── C5: revenue is completed sales only ────────────────────────

/// C5. `export_daily_summary` feeds the EOD header's `total_sales` and
/// `total_revenue`, so it may only return COMPLETED sales: a pending sale is
/// not paid yet and a voided one was cancelled — and `void_sale` never clears
/// `total_minor`, so before the status predicate a void's money stayed inside
/// the revenue total while the payment breakdown underneath it excluded it.
#[test]
fn export_daily_summary_counts_completed_sales_only() {
    let conn = fresh();
    let s = store(&conn);

    // 1. A pending sale (created but not paid) is not revenue.
    let pending = Sale::from_cart(&make_cart()).unwrap();
    s.create_sale(&pending).unwrap();
    assert_eq!(pending.status, SaleStatus::Pending);
    assert!(
        s.export_daily_summary().unwrap().is_empty(),
        "a pending sale must not be reported as today's revenue"
    );

    // 2. Neither is an active one (the till is still open on it).
    s.update_sale_status(&pending.id, SaleStatus::Active)
        .unwrap();
    assert!(
        s.export_daily_summary().unwrap().is_empty(),
        "an active sale must not be reported as today's revenue"
    );

    // 3. Completing it makes it revenue.
    s.update_sale_status(&pending.id, SaleStatus::Completed)
        .unwrap();
    let rows = s.export_daily_summary().unwrap();
    assert_eq!(
        rows.len(),
        1,
        "the completed sale is the day's only revenue"
    );
    assert_eq!(rows[0].total_minor, 1150);

    // 4. A second sale, voided through the real lifecycle method — it keeps
    //    its total_minor, so only the status predicate can keep it out.
    let cancelled = Sale::from_cart(&make_cart()).unwrap();
    s.create_sale(&cancelled).unwrap();
    s.update_sale_status(&cancelled.id, SaleStatus::Active)
        .unwrap();
    s.void_sale(&cancelled.id, "user-1", "C5 fixture").unwrap();
    assert_eq!(
        s.get_sale(&cancelled.id).unwrap().unwrap().status,
        SaleStatus::Voided
    );

    let rows = s.export_daily_summary().unwrap();
    assert_eq!(
        rows.len(),
        1,
        "the voided sale must not enter the day's revenue (ids: {:?})",
        rows.iter().map(|r| r.sale_id.clone()).collect::<Vec<_>>()
    );
    assert_eq!(
        rows[0].total_minor, 1150,
        "a voided sale must not change total_revenue — the void's 1150 would otherwise ride inside it"
    );

    // 5. The voided money is still reported, by the query that owns it —
    //    completed-only revenue must not make a void vanish from the sheet.
    let voids = s.export_eod_voids().unwrap();
    let void_row = voids
        .iter()
        .find(|v| v.currency == "USD")
        .expect("the void's currency must be on the row");
    assert_eq!(void_row.void_count, 1);
    assert_eq!(void_row.void_total_minor, 1150);
}

/// C5. The EOD body (`export_eod_breakdown`) and the header
/// (`export_daily_summary`) must answer for the same day, the same sales and
/// the same money — on a fixture carrying a refund and a void, which is the
/// case that used to make the two halves disagree.
#[test]
fn export_eod_breakdown_reconciles_with_the_daily_summary() {
    let conn = fresh();
    let s = store(&conn);

    // A completed discounted CASH sale — the one that will be partly refunded.
    let mut cart = make_cart();
    cart.set_discount(
        foundation::Percentage::new(10).unwrap(),
        Some("Loyalty".into()),
    );
    let cash_sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&cash_sale).unwrap();
    s.update_sale_status(&cash_sale.id, SaleStatus::Active)
        .unwrap();
    s.update_sale_status(&cash_sale.id, SaleStatus::Completed)
        .unwrap();

    // A completed undiscounted CARD sale.
    let card_sale = Sale::from_cart(&make_cart()).unwrap();
    let card_sale = Sale {
        payment_method: Some("card".into()),
        ..card_sale
    };
    s.create_sale(&card_sale).unwrap();
    s.update_sale_status(&card_sale.id, SaleStatus::Active)
        .unwrap();
    s.update_sale_status(&card_sale.id, SaleStatus::Completed)
        .unwrap();

    // A VOIDED sale — cancelled, but it keeps its money.
    let voided_sale = Sale::from_cart(&make_cart()).unwrap();
    s.create_sale(&voided_sale).unwrap();
    s.update_sale_status(&voided_sale.id, SaleStatus::Active)
        .unwrap();
    s.void_sale(&voided_sale.id, "user-1", "C5 fixture")
        .unwrap();

    // A REFUND against the completed cash sale, through the real path (it
    // keeps the sale 'completed', so the sale itself stays revenue).
    let refund = Refund::new(
        &cash_sale.id,
        price(400),
        "customer changed mind",
        "",
        "user-1",
        vec![],
    );
    s.create_refund(&refund)
        .expect("a refund against a completed sale must succeed");

    let daily = s.export_daily_summary().unwrap();
    let breakdown = s.export_eod_breakdown().unwrap();
    let voids = s.export_eod_voids().unwrap();

    // Header and body are the same set of sales.
    let header_count: i64 = i64::try_from(daily.len()).expect("fixture count fits i64");
    let body_count: i64 = breakdown.iter().map(|r| r.sale_count).sum();
    assert_eq!(
        body_count, header_count,
        "the breakdown must count the same completed sales as the header"
    );

    // …and the same money: the merchant's reconciliation closes.
    let header_total: i64 = daily.iter().map(|r| r.total_minor).sum();
    let body_total: i64 = breakdown.iter().map(|r| r.total_minor).sum();
    assert_eq!(
        body_total, header_total,
        "sum(payment breakdown) must equal total_revenue — this is the reconciliation that used to fail"
    );

    // The discount line is a slice of that revenue, not a fourth query's
    // opinion of it.
    let discount_total: i64 = breakdown.iter().map(|r| r.discount_total_minor).sum();
    assert!(
        discount_total > 0 && discount_total <= header_total,
        "discount {discount_total} must sit inside revenue {header_total}"
    );

    // The void is excluded from revenue and still reported on the sheet, in
    // its own currency's row.
    let total_void_count: i64 = voids.iter().map(|v| v.void_count).sum();
    let total_void_minor: i64 = voids.iter().map(|v| v.void_total_minor).sum();
    assert_eq!(total_void_count, 1);
    assert_eq!(total_void_minor, voided_sale.total.minor_units);
    assert_eq!(
        header_total,
        cash_sale.total.minor_units + card_sale.total.minor_units,
        "revenue is the two completed sales — not the void, and not the refund"
    );
}

#[test]
fn export_eod_receivable_collections_aggregates_today() {
    let conn = fresh();
    let s = store(&conn);

    let rec_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute_batch(&format!(
        "INSERT INTO customers (id, name, created_at, updated_at)
         VALUES ('cust-1', 'Alice', '{now}', '{now}');
         INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor, paid_minor, currency, status, note, created_at, updated_at)
         VALUES ('{rec_id}', 'default', 'cust-1', 'pos', 'INV-001', 10000, 10000, 'IDR', 'paid', '', '{now}', '{now}');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at, note)
         VALUES ('pay-1', 'default', '{rec_id}', 6000, 'IDR', 'cash', '{now}', 'Payment 1'),
                ('pay-2', 'default', '{rec_id}', 4000, 'IDR', 'bank_transfer', '{now}', 'Payment 2');"
    ))
    .unwrap();

    let collections = s.export_eod_receivable_collections().unwrap();
    assert_eq!(collections.len(), 2);
    let cash = collections.iter().find(|c| c.method == "cash").unwrap();
    assert_eq!(cash.total_minor, 6000);
    assert_eq!(cash.collection_count, 1);
    let transfer = collections
        .iter()
        .find(|c| c.method == "bank_transfer")
        .unwrap();
    assert_eq!(transfer.total_minor, 4000);
    assert_eq!(transfer.collection_count, 1);
}

#[test]
fn export_sales_by_hour_with_sales() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    // A freshly created sale is Pending; only completed sales are revenue.
    conn.execute(
        "UPDATE sales SET status = 'completed' WHERE id = ?1",
        rusqlite::params![sale.id],
    )
    .unwrap();

    let rows = s.export_sales_by_hour().unwrap();
    assert!(!rows.is_empty(), "should find today's hourly aggregation");
    assert_eq!(rows[0].sale_count, 1);
    assert_eq!(rows[0].total_minor, 1150);
}

/// Only COMPLETED sales are revenue, so the hourly export must exclude a
/// pending or voided row — `void_sale` leaves `total_minor` intact, so an
/// unfiltered SUM reports a cancelled sale as takings.
///
/// This is the same predicate `export_daily_summary` documents as "the whole
/// point of this query" (`crates/kasirmu-core/src/db/sales.rs`), and the EOD
/// screen prints both: the header sums the daily summary while the HOURLY
/// BREAKDOWN bars come from this one, so omitting it here makes the bars
/// disagree with the total printed directly above them.
#[test]
fn export_sales_by_hour_counts_only_completed_sales() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();

    let completed = Sale::from_cart(&cart).unwrap();
    s.create_sale(&completed).unwrap();
    conn.execute(
        "UPDATE sales SET status = 'completed' WHERE id = ?1",
        rusqlite::params![completed.id],
    )
    .unwrap();

    // A voided sale keeps its total, and a pending one never counted.
    let voided = Sale::from_cart(&cart).unwrap();
    s.create_sale(&voided).unwrap();
    conn.execute(
        "UPDATE sales SET status = 'voided' WHERE id = ?1",
        rusqlite::params![voided.id],
    )
    .unwrap();
    let _pending = Sale::from_cart(&cart).unwrap();
    s.create_sale(&_pending).unwrap();

    let rows = s.export_sales_by_hour().unwrap();
    assert_eq!(rows.len(), 1, "all three sales fall in the same hour");
    assert_eq!(
        rows[0].sale_count, 1,
        "only the completed sale may be counted; a voided or pending row is not revenue"
    );
    assert_eq!(
        rows[0].total_minor, 1150,
        "the voided 1150 and the pending 1150 must not be summed as takings"
    );
}

#[test]
fn export_sales_by_hour_keeps_currencies_apart() {
    // HOURLY-EXPORT-MIXED-CURRENCY-01: `sales.currency` is per sale, so one hour
    // can hold takings in two denominations. Summing them produced a bar labelled
    // in the workspace currency that was true in neither.
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();

    let first = Sale::from_cart(&cart).unwrap();
    s.create_sale(&first).unwrap();
    conn.execute(
        "UPDATE sales SET status = 'completed', currency = 'IDR' WHERE id = ?1",
        rusqlite::params![first.id],
    )
    .unwrap();

    let second = Sale::from_cart(&cart).unwrap();
    s.create_sale(&second).unwrap();
    conn.execute(
        "UPDATE sales SET status = 'completed', currency = 'USD' WHERE id = ?1",
        rusqlite::params![second.id],
    )
    .unwrap();

    let rows = s.export_sales_by_hour().unwrap();
    assert_eq!(
        rows.len(),
        2,
        "one row per (hour, currency) — two denominations in one hour are two bars, not one sum"
    );
    let mut codes: Vec<&str> = rows.iter().map(|r| r.currency.as_str()).collect();
    codes.sort_unstable();
    assert_eq!(codes, vec!["IDR", "USD"]);
}

// ── Status transition edge cases ─────────────────────────────

#[test]
fn update_sale_status_invalid_stored_status() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    // Set a status that is valid at the SQL CHECK level ('refunded' is
    // in the CHECK constraint from migration 096) but NOT recognized
    // by SaleStatus::from_stored_str — this tests the Rust-layer
    // defensive guard against unknown stored values.
    conn.execute(
        "UPDATE sales SET status = 'refunded' WHERE id = ?1",
        rusqlite::params![sale.id],
    )
    .unwrap();

    let err = s
        .update_sale_status(&sale.id, SaleStatus::Active)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

// ── Void edge cases ──────────────────────────────────────────

#[test]
fn void_sale_with_unknown_sku() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart(); // COFFEE x 2 (350) + BAGEL x 1 (450)
    let sale = Sale::from_cart(&cart).unwrap();
    // Do NOT create products — product_id_by_sku will return None.
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();

    // Void should succeed and skip stock restoration for unknown SKUs.
    let result = s.void_sale(&sale.id, "user-1", "no product record");
    assert!(
        result.is_ok(),
        "void should succeed even when SKU has no product record"
    );
    let loaded = result.unwrap();
    assert_eq!(loaded.status, SaleStatus::Voided);
}

// ── Tax Computation ─────────────────────────────

fn seed_tax_rate(
    conn: &Connection,
    name: &str,
    rate_bps: i64,
    is_default: bool,
    is_inclusive: bool,
) -> String {
    let s = store(conn);
    s.create_tax_rate(name, rate_bps, is_default, is_inclusive)
        .unwrap()
        .id
}

fn seed_product(conn: &Connection, sku: &str, category_id: Option<&str>) -> String {
    let s = store(conn);
    let currency: crate::money::Currency = "USD".parse().unwrap();
    let money = crate::Money {
        minor_units: 1000,
        currency,
    };
    s.create_product(sku, sku, money, category_id, None, 100, None)
        .unwrap();
    sku.to_string()
}

fn seed_product_with_category(conn: &Connection, sku: &str, category_id: Option<&str>) {
    seed_product(conn, sku, category_id);
}

fn make_single_line_sale(sku: &str, qty: i64, unit_minor: i64) -> Sale {
    let line_id = uuid::Uuid::now_v7().to_string();
    let sale_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Sale {
        id: sale_id.clone(),
        total: price(unit_minor * qty),
        currency: usd(),
        line_count: 1,
        status: SaleStatus::Pending,
        payment_method: None,
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: now.clone(),
        updated_at: now,
        subtotal: price(unit_minor * qty),
        tax_total: price(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
        lines: vec![SaleLine {
            id: line_id,
            sale_id,
            sku: sku.into(),
            qty,
            unit_price: price(unit_minor),
            line_total: price(unit_minor * qty),
            line_position: 1,
            tax_amount: price(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
    }
}

// TAX-05: tests below that call `compute_sale_tax` with
// `RoundingMode::Truncate` pin the historical per-line integer-
// truncation results; new golden tests at the end of this section
// exercise `HalfUp` (the recommended default).
#[test]
fn compute_tax_no_rates() {
    let conn = fresh();
    let s = store(&conn);
    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    assert_eq!(sale.subtotal.minor_units, 700);
    assert_eq!(sale.tax_total.minor_units, 0);
    assert_eq!(sale.lines[0].tax_amount.minor_units, 0);
    assert!(sale.lines[0].tax_rate_id.is_none());
}

#[test]
fn compute_tax_default_rate_exclusive() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    // exclusive: tax = 700 * 1000 / 10000 = 70
    assert_eq!(sale.subtotal.minor_units, 700);
    assert_eq!(sale.tax_total.minor_units, 70);
    assert_eq!(sale.lines[0].tax_amount.minor_units, 70);
    assert!(sale.lines[0].tax_rate_id.is_some());
}

// TAX-06: the sale total must include exclusive tax — the customer pays
// the discounted subtotal PLUS the exclusive tax on top. Before this fix
// `sale.total` stayed at the pre-tax cart total, so the recorded total and
// the payment splits both understated the collectible amount by the tax.
#[test]
fn compute_tax_exclusive_adds_tax_to_sale_total() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);

    let mut sale = make_single_line_sale("COFFEE", 2, 350); // total = 700 (pre-tax)
    assert_eq!(sale.total.minor_units, 700, "cart total starts pre-tax");
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    // subtotal 700 + exclusive tax 70 = 770 collectible
    assert_eq!(
        sale.total.minor_units, 770,
        "total must include exclusive tax"
    );
    assert_eq!(sale.subtotal.minor_units, 700);
    assert_eq!(sale.tax_total.minor_units, 70);
}

// C15: the SAME correction TAX-06 made for exclusive tax is owed to tip and
// service charge. Migration 20260822_sale_charges.sql added the columns with
// the stated purpose that "the recorded sale.total understated collected
// revenue" -- but the term was never added, so the defect the migration names
// is still live: `sale.total` excludes tip + service while the UI total
// (ui/src/features/sales/usePosState.ts:298-302) and therefore the payment
// splits include them.
//
// The customer pays 700 + 100 tip + 50 service = 850. `total` must say 850, or
// revenue, loyalty and the drawer keep disagreeing with the payments table.
#[test]
fn compute_tax_adds_tip_and_service_to_the_sale_total() {
    let conn = fresh();
    let s = store(&conn);

    let mut sale = make_single_line_sale("COFFEE", 2, 350); // total = 700 (pre-tax)
    sale.tip_minor = 100;
    sale.service_charge_minor = 50;
    assert_eq!(
        sale.total.minor_units, 700,
        "cart total starts charges-free"
    );

    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();

    assert_eq!(
        sale.total.minor_units, 850,
        "total must include tip + service: it is what the customer paid"
    );
    // The tax basis is unchanged -- tip and service are not taxable here and
    // must not be folded into subtotal or tax_total.
    assert_eq!(sale.subtotal.minor_units, 700);
    assert_eq!(sale.tax_total.minor_units, 0);
}

#[test]
fn compute_tax_adds_tip_and_service_on_top_of_exclusive_tax() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);

    let mut sale = make_single_line_sale("COFFEE", 2, 350); // 700 + 70 tax
    sale.tip_minor = 100;
    sale.service_charge_minor = 50;
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();

    assert_eq!(
        sale.total.minor_units, 920,
        "700 subtotal + 70 exclusive tax + 150 charges = 920"
    );
    assert_eq!(sale.subtotal.minor_units, 700);
    assert_eq!(sale.tax_total.minor_units, 70);
}

/// The C15 charge adjustment must apply ONCE. `compute_sale_tax` and its
/// scoped twin are also reached from preview paths, so this pins what a second
/// call does: it RE-ADDS the charges, because each call is documented to run on
/// a sale whose `total` still excludes them. The test states that contract
/// rather than leaving it implicit -- if a caller ever feeds back an
/// already-adjusted sale, this is the assertion that goes red.
#[test]
fn compute_tax_reads_charges_from_the_sale_not_from_its_own_output() {
    let conn = fresh();
    let s = store(&conn);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    sale.tip_minor = 100;
    sale.service_charge_minor = 50;
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    assert_eq!(sale.total.minor_units, 850);

    // A second call on the SAME sale re-adds: the charges are read from
    // `tip_minor`/`service_charge_minor`, never from the running total.
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    assert_eq!(
        sale.total.minor_units, 1000,
        "a second call adds the charges again -- callers must not feed back an \
         already-adjusted sale"
    );
}

#[test]
fn compute_tax_inclusive_does_not_inflate_sale_total() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "GST 10%", 1000, true, true);

    let mut sale = make_single_line_sale("COFFEE", 2, 350); // total = 700
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    // inclusive tax is embedded in the price — total stays 700, tax is
    // extracted for reporting only (63).
    assert_eq!(
        sale.total.minor_units, 700,
        "inclusive tax must not inflate total"
    );
    assert_eq!(sale.tax_total.minor_units, 63);
}

#[test]
fn compute_tax_no_rates_keeps_total_unchanged() {
    let conn = fresh();
    let s = store(&conn);

    let mut sale = make_single_line_sale("COFFEE", 2, 350); // total = 700
    s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale.total.minor_units, 700, "no tax, no total change");
    assert_eq!(sale.tax_total.minor_units, 0);
}

// TAX-06: compute_cart_tax must report whether any exclusive rate applied,
// so the frontend knows whether to add the preview tax to the payable total.
#[test]
fn compute_cart_tax_reports_has_exclusive() {
    let conn = fresh();
    let s = store(&conn);
    let lines = vec![CartLineTaxInput {
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: 1000,
    }];

    // Exclusive rate (default) → has_exclusive = true.
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);
    let r = s
        .compute_cart_tax(&lines, usd(), RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(r.tax_minor, 100);
    assert!(r.has_exclusive, "exclusive rate must set has_exclusive");

    // No rates → tax 0, has_exclusive false.
    let conn2 = fresh();
    let s2 = store(&conn2);
    let r2 = s2
        .compute_cart_tax(&lines, usd(), RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(r2.tax_minor, 0);
    assert!(!r2.has_exclusive, "no rates must not report exclusive");
}

#[test]
fn compute_cart_tax_reports_has_exclusive_false_for_inclusive() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "GST 10%", 1000, true, true);
    let lines = vec![CartLineTaxInput {
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: 1000,
    }];
    let r = s
        .compute_cart_tax(&lines, usd(), RoundingMode::HalfUp)
        .unwrap();
    // inclusive: 1000 * 1000 / 11000 = 90.909 → HalfUp → 91
    assert_eq!(r.tax_minor, 91);
    assert!(
        !r.has_exclusive,
        "inclusive-only rates must not report exclusive"
    );
}

#[test]
fn compute_tax_default_rate_inclusive() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "GST 10%", 1000, true, true);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    // inclusive: tax = 700 * 1000 / (10000 + 1000) = 700000 / 11000 = 63
    assert_eq!(sale.subtotal.minor_units, 700);
    assert_eq!(sale.tax_total.minor_units, 63);
    assert_eq!(sale.lines[0].tax_amount.minor_units, 63);
}

#[test]
fn compute_tax_product_level_wins() {
    let conn = fresh();
    let s = store(&conn);
    let _default_id = seed_tax_rate(&conn, "Default 5%", 500, true, false);
    let product_id = seed_tax_rate(&conn, "Product 10%", 1000, false, false);
    seed_product_with_category(&conn, "COFFEE", None);
    s.set_product_tax_rates("COFFEE", std::slice::from_ref(&product_id))
        .unwrap();

    let mut sale = make_single_line_sale("COFFEE", 1, 1000);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    // product rate (10%) wins over default (5%): tax = 1000 * 1000 / 10000 = 100
    assert_eq!(sale.tax_total.minor_units, 100);
    assert_eq!(
        sale.lines[0].tax_rate_id.as_deref(),
        Some(product_id.as_str())
    );
}

#[test]
fn compute_tax_category_level_wins_over_default() {
    let conn = fresh();
    let s = store(&conn);
    let _default_id = seed_tax_rate(&conn, "Default 5%", 500, true, false);
    let cat_id = seed_tax_rate(&conn, "Category 8%", 800, false, false);
    s.create_category("cat-1", "Beverages", "#fff", "").unwrap();
    s.set_category_tax_rates("cat-1", std::slice::from_ref(&cat_id))
        .unwrap();
    seed_product_with_category(&conn, "COFFEE", Some("cat-1"));

    let mut sale = make_single_line_sale("COFFEE", 1, 1000);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    // category rate (8%) wins over default (5%): tax = 1000 * 800 / 10000 = 80
    assert_eq!(sale.tax_total.minor_units, 80);
    assert_eq!(sale.lines[0].tax_rate_id.as_deref(), Some(cat_id.as_str()));
}

#[test]
fn compute_tax_multi_line() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);

    let line1 = SaleLine {
        id: uuid::Uuid::now_v7().to_string(),
        sale_id: "sale-1".into(),
        sku: "COFFEE".into(),
        qty: 2,
        unit_price: price(350),
        line_total: price(700),
        line_position: 1,
        tax_amount: price(0),
        tax_rate_id: None,
        tax_breakdown_json: None,
        serial_number: None,
        course: None,
        modifiers_json: None,
    };
    let line2 = SaleLine {
        id: uuid::Uuid::now_v7().to_string(),
        sale_id: "sale-1".into(),
        sku: "BAGEL".into(),
        qty: 1,
        unit_price: price(450),
        line_total: price(450),
        line_position: 2,
        tax_amount: price(0),
        tax_rate_id: None,
        tax_breakdown_json: None,
        serial_number: None,
        course: None,
        modifiers_json: None,
    };
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut sale = Sale {
        id: "sale-1".into(),
        total: price(1150),
        currency: usd(),
        line_count: 2,
        status: SaleStatus::Pending,
        payment_method: None,
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: now.clone(),
        updated_at: now,
        subtotal: price(1150),
        tax_total: price(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
        lines: vec![line1, line2],
    };

    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    // line1: 700 * 1000 / 10000 = 70
    // line2: 450 * 1000 / 10000 = 45
    // total tax = 115
    assert_eq!(sale.subtotal.minor_units, 1150);
    assert_eq!(sale.tax_total.minor_units, 115);
    assert_eq!(sale.lines[0].tax_amount.minor_units, 70);
    assert_eq!(sale.lines[1].tax_amount.minor_units, 45);
}

#[test]
fn compute_tax_persisted_after_create() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    s.create_sale(&sale).unwrap();

    let loaded = s.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.subtotal.minor_units, 700);
    assert_eq!(loaded.tax_total.minor_units, 70);
    assert_eq!(loaded.lines[0].tax_amount.minor_units, 70);
    assert!(loaded.lines[0].tax_rate_id.is_some());
}

#[test]
fn compute_tax_empty_sale_no_crash() {
    let conn = fresh();
    let s = store(&conn);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut sale = Sale {
        id: "empty".into(),
        total: price(0),
        currency: usd(),
        line_count: 0,
        status: SaleStatus::Pending,
        payment_method: None,
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: now.clone(),
        updated_at: now,
        subtotal: price(0),
        tax_total: price(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
        lines: vec![],
    };
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    assert_eq!(sale.subtotal.minor_units, 0);
    assert_eq!(sale.tax_total.minor_units, 0);
}

// ── TAX-05: Rounding policy golden tests ──────────────────────

#[test]
fn rounding_mode_default_is_half_up() {
    // TAX-05: HalfUp is the recommended default for new sales;
    // Truncate is preserved only for legacy reproduction.
    assert_eq!(RoundingMode::default(), RoundingMode::HalfUp);
}

#[test]
fn compute_line_tax_half_up_rounds_fractional_cents() {
    let c = usd();
    // 3333 * 1000 / 10000 = 333.3 — below the tie, both modes agree.
    assert_eq!(
        compute_line_tax(3333, 1000, false, c, RoundingMode::Truncate)
            .unwrap()
            .minor_units,
        333
    );
    assert_eq!(
        compute_line_tax(3333, 1000, false, c, RoundingMode::HalfUp)
            .unwrap()
            .minor_units,
        333
    );
    // 3335 * 1000 / 10000 = 333.5 — the tie: legacy truncates,
    // HalfUp rounds away from zero to 334.
    assert_eq!(
        compute_line_tax(3335, 1000, false, c, RoundingMode::Truncate)
            .unwrap()
            .minor_units,
        333
    );
    assert_eq!(
        compute_line_tax(3335, 1000, false, c, RoundingMode::HalfUp)
            .unwrap()
            .minor_units,
        334
    );
}

#[test]
fn compute_line_tax_half_up_inclusive() {
    let c = usd();
    // inclusive 10%: 3350 * 1000 / 11000 = 304.545…
    assert_eq!(
        compute_line_tax(3350, 1000, true, c, RoundingMode::Truncate)
            .unwrap()
            .minor_units,
        304
    );
    assert_eq!(
        compute_line_tax(3350, 1000, true, c, RoundingMode::HalfUp)
            .unwrap()
            .minor_units,
        305
    );
}

#[test]
fn compute_tax_multi_rate_line_half_up() {
    let conn = fresh();
    let s = store(&conn);
    let r1 = seed_tax_rate(&conn, "State 3%", 300, false, false);
    let r2 = seed_tax_rate(&conn, "Local 2%", 200, false, false);
    seed_product_with_category(&conn, "COFFEE", None);
    s.set_product_tax_rates("COFFEE", &[r1, r2]).unwrap();

    // base 3335: 3% = 100.05 → 100; 2% = 66.7 → 66 (Truncate) / 67 (HalfUp)
    let mut sale = make_single_line_sale("COFFEE", 1, 3335);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    assert_eq!(sale.tax_total.minor_units, 166);

    let mut sale2 = make_single_line_sale("COFFEE", 1, 3335);
    s.compute_sale_tax(&mut sale2, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale2.tax_total.minor_units, 167);
}

// TAX-02: the full per-rate breakdown survives on the persisted line,
// even though `tax_rate_id` only keeps the first applicable rate.
#[test]
fn compute_tax_multi_rate_persists_breakdown_json() {
    let conn = fresh();
    let s = store(&conn);
    let r1 = seed_tax_rate(&conn, "State 3%", 300, false, false);
    let r2 = seed_tax_rate(&conn, "Local 2%", 200, false, false);
    seed_product_with_category(&conn, "COFFEE", None);
    s.set_product_tax_rates("COFFEE", &[r1.clone(), r2.clone()])
        .unwrap();

    let mut sale = make_single_line_sale("COFFEE", 1, 3335);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();

    // In-memory: breakdown carries BOTH rates with their tax amounts.
    let json = sale.lines[0].tax_breakdown_json.as_deref().unwrap();
    let breakdown: Vec<serde_json::Value> = serde_json::from_str(json).unwrap();
    assert_eq!(breakdown.len(), 2);
    assert_eq!(breakdown[0]["rate_id"], serde_json::json!(r1));
    assert_eq!(breakdown[0]["tax_minor"], 100);
    assert_eq!(breakdown[1]["rate_id"], serde_json::json!(r2));
    assert_eq!(breakdown[1]["tax_minor"], 66);
    // Legacy single-id field still points at the first rate.
    assert_eq!(sale.lines[0].tax_rate_id.as_deref(), Some(r1.as_str()));

    // Persist + reload: breakdown must survive the round-trip.
    s.create_sale(&sale).unwrap();
    let loaded = s.get_sale(&sale.id).unwrap().unwrap();
    let loaded_json = loaded.lines[0].tax_breakdown_json.as_deref().unwrap();
    let loaded_breakdown: Vec<serde_json::Value> = serde_json::from_str(loaded_json).unwrap();
    assert_eq!(loaded_breakdown, breakdown);
}

// TAX-02: Lua override lines get a breakdown entry with a null rate_id.
#[test]
fn compute_tax_override_persists_breakdown_with_null_rate_id() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_category(&conn, "COFFEE", None);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax(
        &mut sale,
        &[("COFFEE".into(), 1000, false)],
        RoundingMode::Truncate,
    )
    .unwrap();

    let json = sale.lines[0].tax_breakdown_json.as_deref().unwrap();
    let breakdown: Vec<serde_json::Value> = serde_json::from_str(json).unwrap();
    assert_eq!(breakdown.len(), 1);
    assert!(breakdown[0]["rate_id"].is_null());
    assert_eq!(breakdown[0]["rate_bps"], 1000);
    assert_eq!(breakdown[0]["tax_minor"], 70);
    assert!(sale.lines[0].tax_rate_id.is_none());
}

#[test]
fn compute_cart_tax_zero_decimal_currency_jpy() {
    let conn = fresh();
    let s = store(&conn);
    let jpy: Currency = "JPY".parse().unwrap();
    seed_tax_rate(&conn, "Consumption Tax 10%", 1000, true, false);

    let lines = vec![CartLineTaxInput {
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: 3335,
    }];
    // JPY has no sub-unit: 3335 yen * 10% = 333.5 yen.
    let half_up = s
        .compute_cart_tax(&lines, jpy, RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(half_up.tax_minor, 334);
    let trunc = s
        .compute_cart_tax(&lines, jpy, RoundingMode::Truncate)
        .unwrap();
    assert_eq!(trunc.tax_minor, 333);
}

// ── MONEY-01: unchecked qty × price overflow in compute_cart_tax ──
//
// CartLineTaxInput comes straight off the IPC boundary (untrusted
// renderer input) and compute_cart_tax runs on the hot path — the
// live tax preview fires on every cart change. The per-line total
// must use checked arithmetic like compute_line_tax (TAX-04); a
// wrap in release would feed a wrong tax to the register, and a
// debug build panics.
#[test]
fn compute_cart_tax_line_total_overflow_returns_validation_error() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);

    // (i64::MAX / 2) * 4 overflows i64.
    let lines = vec![CartLineTaxInput {
        sku: "COFFEE".into(),
        qty: i64::MAX / 2,
        unit_price_minor: 4,
    }];
    match s.compute_cart_tax(&lines, usd(), RoundingMode::HalfUp) {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "tax");
            assert!(
                message.contains("overflow"),
                "unexpected overflow message: {message}"
            );
        }
        Err(other) => panic!("expected Validation overflow error, got: {other:?}"),
        Ok(m) => panic!("overflow must not wrap silently, got Ok({m:?})"),
    }
}

// ── MONEY-02: negative qty / unit price must be rejected ──
//
// CartLineTaxInput comes off the IPC boundary; a hostile renderer can
// send a negative qty or price. That yields a negative line total and a
// negative "tax" preview (the front-end displays it raw). The cart model
// never allows negative qty/price, so fail with a structured Validation
// error naming the offending field.
#[test]
fn compute_cart_tax_rejects_negative_qty_and_price() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);

    let negative_qty = vec![CartLineTaxInput {
        sku: "COFFEE".into(),
        qty: -2,
        unit_price_minor: 350,
    }];
    match s.compute_cart_tax(&negative_qty, usd(), RoundingMode::HalfUp) {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "qty"),
        Err(other) => panic!("expected qty Validation error, got: {other:?}"),
        Ok(m) => panic!("negative qty must be rejected, got Ok({m:?})"),
    }

    let negative_price = vec![CartLineTaxInput {
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: -350,
    }];
    match s.compute_cart_tax(&negative_price, usd(), RoundingMode::HalfUp) {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "price"),
        Err(other) => panic!("expected price Validation error, got: {other:?}"),
        Ok(m) => panic!("negative price must be rejected, got Ok({m:?})"),
    }
}

#[test]
fn refund_full_amount_after_half_up_tax() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);
    // Refund persistence resolves the product by SKU — seed it first.
    seed_product_with_category(&conn, "COFFEE", None);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    s.create_sale(&sale).unwrap();
    // 700 subtotal + 70 tax = 770 total.
    assert_eq!(sale.subtotal.minor_units, 700);
    assert_eq!(sale.tax_total.minor_units, 70);

    let line = crate::RefundLine::new(
        &sale.lines[0].id,
        "COFFEE",
        2,
        price(350),
        sale.lines[0].line_total,
    );
    let refund = crate::Refund::new(
        &sale.id,
        crate::Money {
            minor_units: 770,
            currency: usd(),
        },
        "full refund",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    let refunds = s.list_refunds_for_sale(&sale.id).unwrap();
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0].total.minor_units, 770);
}

/// MONEY-02 follow-up: a hand-built `Sale` with a negative `line_total`
/// flows straight into `compute_line_tax` and records a negative tax on
/// the sale. `Sale::from_cart` only produces non-negative line totals
/// (CartLine asserts qty > 0), but this is the tax boundary — reject it
/// up front so a hostile or malformed sale cannot distort the ledger.
#[test]
fn compute_sale_tax_rejects_negative_line_total() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);
    seed_product_with_category(&conn, "COFFEE", None);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    sale.lines[0].line_total = price(-700);

    let err = s
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation { field, .. } if field == "line_total"
    ));
}

// ── MONEY-AUDIT-1: compute_sale_tax must not silently zero on overflow ──
//
// The subtotal/tax accumulation previously used `acc.checked_add(...)` and
// then folded a `None` (overflow) back into `Money::zero(currency)` — a
// sale whose line totals exceeded i64 would have been recorded with
// subtotal = 0 and tax_total = 0 instead of failing. Overflow must
// propagate as a `Validation` error (same contract as compute_cart_tax).
#[test]
fn compute_sale_tax_subtotal_overflow_returns_validation_error() {
    let conn = fresh();
    let s = store(&conn);
    // No tax rates: the accumulation path is exercised directly.
    seed_product_with_category(&conn, "COFFEE", None);
    seed_product_with_category(&conn, "BAGEL", None);

    let mut sale = make_single_line_sale("COFFEE", 1, i64::MAX);
    // Second line pushes the subtotal sum past i64::MAX.
    let mut line2 = sale.lines[0].clone();
    line2.id = uuid::Uuid::now_v7().to_string();
    line2.sku = "BAGEL".into();
    line2.line_position = 2;
    sale.lines.push(line2);

    let err = s
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert!(
                field == "subtotal" || field == "tax",
                "expected subtotal/tax overflow field, got {field}: {message}"
            );
            assert!(
                message.contains("overflow"),
                "expected overflow message, got: {message}"
            );
        }
        other => panic!("overflow must not silently zero, got: {other:?}"),
    }
    // The sale must not have been partially mutated into zero totals.
    assert_eq!(
        sale.subtotal.minor_units,
        i64::MAX,
        "subtotal not clobbered"
    );
}

/// MONEY-AUDIT-2: `compute_sale_tax` must propagate overflow from the
/// *line tax* accumulation too (the per-line `line_tax.checked_add` path).
#[test]
fn compute_sale_tax_line_tax_overflow_returns_validation_error() {
    let conn = fresh();
    let s = store(&conn);
    // Max legal rate (1_000_000 bps) over a huge base overflows the
    // tax product: (i64::MAX/1000) * 1_000_000 > i64::MAX.
    seed_tax_rate(&conn, "VAT huge", 1_000_000, true, false);
    seed_product_with_category(&conn, "COFFEE", None);

    let mut sale = make_single_line_sale("COFFEE", 1, i64::MAX / 1000);
    let err = s
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation { field, .. } if field == "tax"
    ));
}

#[test]
fn void_sale_succeeds_regardless_of_stock() {
    let conn = fresh();
    let s = store(&conn);

    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, SaleStatus::Active).unwrap();

    // Void succeeds without touching stock at all.
    s.void_sale(&sale.id, "user-1", "no stock impact").unwrap();

    let loaded = s.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.status, SaleStatus::Voided);
}

// ── complete_sale_deduction (ADR-19) ─────────────────────────

/// Seed a product and stock so that complete_sale_deduction can succeed.
fn seed_product_with_stock(conn: &Connection, sku: &str, qty: i64) -> String {
    use crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let product_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, ?3, 1000, 'USD', 'retail')",
        rusqlite::params![product_id, sku, sku],
    )
    .unwrap();
    // Seed stock at the canonical default location so the resolver finds it.
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) \
         VALUES (?1, ?2, ?3)",
        rusqlite::params![product_id, CANONICAL_DEFAULT_LOCATION_UUID, qty],
    )
    .unwrap();
    product_id
}

/// Seed a composite `service` product with a BOM recipe whose ingredient
/// tracks inventory. The composite does not track inventory itself, so
/// only the ingredient deduction path runs. Returns (parent, ingredient)
/// product ids.
fn seed_bom_composite(
    conn: &Connection,
    parent_sku: &str,
    ingredient_sku: &str,
    ingredient_stock: i64,
    qty_required: i64,
) -> (String, String) {
    let parent_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, ?2, 1000, 'USD', 'service')",
        rusqlite::params![parent_id, parent_sku],
    )
    .unwrap();
    let ingredient_id = seed_product_with_stock(conn, ingredient_sku, ingredient_stock);
    conn.execute(
        "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, \
         quantity_required, unit) VALUES (?1, ?2, ?3, ?4, 'pcs')",
        rusqlite::params![
            uuid::Uuid::now_v7().to_string(),
            parent_id,
            ingredient_id,
            qty_required,
        ],
    )
    .unwrap();
    (parent_id, ingredient_id)
}

/// Helper: seed a product with stock at TWO locations for split-fulfillment tests.
fn setup_locations_with_stock(
    conn: &Connection,
    sku: &str,
    loc_a_id: &str,
    loc_a_qty: i64,
    loc_b_id: &str,
    loc_b_qty: i64,
) -> String {
    let product_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, ?3, 1000, 'USD', 'retail')",
        rusqlite::params![product_id, sku, sku],
    )
    .unwrap();
    // Seed both locations into inventory_locations (creates IF NOT EXISTS).
    for loc_id in &[loc_a_id, loc_b_id] {
        conn.execute(
            "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, ?2, 'warehouse')",
            rusqlite::params![loc_id, loc_id],
        )
        .unwrap();
    }
    // Seed stock at both locations
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, ?3)",
        rusqlite::params![product_id, loc_a_id, loc_a_qty],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, ?3)",
        rusqlite::params![product_id, loc_b_id, loc_b_qty],
    )
    .unwrap();
    // Ensure canonical default location exists in inventory_locations (but don't
    // auto-seed stock — callers explicitly manage stock via loc_a/loc_b params).
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) \
         VALUES (?1, 'Default', 'store')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    product_id
}

#[test]
fn complete_sale_deduction_topology_allocates_across_routes_atomically() {
    let conn = fresh();
    let s = store(&conn);
    setup_locations_with_stock(&conn, "TOPO-COFFEE", "loc-route-a", 3, "loc-route-b", 10);
    let sale = make_single_line_sale("TOPO-COFFEE", 8, 1000);
    let locations = vec![
        crate::inventory::LocationId::from("loc-route-a"),
        crate::inventory::LocationId::from("loc-route-b"),
    ];
    let result = s
        .complete_sale_deduction_with_locations(
            &sale,
            None,
            &locations,
            &tender(8000),
            "cashier-1",
            None,
            &[],
        )
        .unwrap();
    assert_eq!(result.status, SaleStatus::Pending);

    let route_a: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = (SELECT id FROM products WHERE sku = 'TOPO-COFFEE') AND location_id = 'loc-route-a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let route_b: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = (SELECT id FROM products WHERE sku = 'TOPO-COFFEE') AND location_id = 'loc-route-b'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(route_a, 0);
    assert_eq!(route_b, 5);

    let deduction_locations: String = conn
        .query_row(
            "SELECT deduction_locations FROM sales WHERE id = ?1",
            [&sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(deduction_locations.contains("loc-route-a"));
    assert!(deduction_locations.contains("loc-route-b"));
}

#[test]
fn complete_sale_deduction_sufficient_stock_succeeds() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);
    seed_product_with_stock(&conn, "BAGEL", 5);

    let sale = make_single_line_sale("COFFEE", 2, 350);
    let result = s
        .complete_sale_deduction(&sale, None, &tender(700), "cashier-1", None)
        .unwrap();

    assert_eq!(result.sale_id, sale.id);
    assert_eq!(result.status, SaleStatus::Pending);
    assert_ne!(result.deduct_tx_id.as_str(), "");

    // Verify the sale row exists and is completed.
    let loaded = s.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.status, SaleStatus::Pending);

    // Verify stock was deducted.
    let remaining: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary \
             WHERE item_id = (SELECT id FROM products WHERE sku = 'COFFEE') \
             AND location_id = ?1",
            rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 8, "10 - 2 = 8");
}

#[test]
fn complete_sale_deduction_shortfall_returns_error_with_partial_result() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 1); // only 1 available, need 2

    let sale = make_single_line_sale("COFFEE", 2, 350);
    let err = s
        .complete_sale_deduction(&sale, None, &[], "cashier-1", None)
        .unwrap_err();

    // Should be a Validation error with serialized PartialStockResult.
    match &err {
        CoreError::Validation { field, message } if *field == "stock" => {
            let psr: crate::sale_deduction::PartialStockResult =
                serde_json::from_str(message).unwrap();
            assert!(psr.requires_resolution);
            assert_eq!(psr.shortfalls.len(), 1);
            assert_eq!(psr.shortfalls[0].sku, "COFFEE");
            assert_eq!(psr.shortfalls[0].requested_qty, 2);
            assert_eq!(psr.shortfalls[0].primary_qty_available, 1);
            assert_eq!(psr.shortfalls[0].deficit, 1);
        }
        other => panic!("expected Validation error with field=stock, got {other:?}"),
    }

    // Stock should NOT have been deducted (transaction rolled back).
    let remaining: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary \
             WHERE item_id = (SELECT id FROM products WHERE sku = 'COFFEE') \
             AND location_id = ?1",
            rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 1, "stock unchanged after shortfall rollback");
}

#[test]
fn complete_sale_deduction_empty_lines_succeeds() {
    let conn = fresh();
    let s = store(&conn);

    let sale = make_single_line_sale("COFFEE", 0, 0);
    let mut empty_sale = sale;
    empty_sale.lines.clear();
    empty_sale.line_count = 0;
    empty_sale.total = price(0);

    let result = s
        .complete_sale_deduction(&empty_sale, None, &[], "cashier-1", None)
        .unwrap();
    assert_eq!(result.status, SaleStatus::Pending);
}

#[test]
fn complete_sale_deduction_unknown_sku_shortfall() {
    let conn = fresh();
    let s = store(&conn);
    // Do NOT seed any product — the SKU is unknown.

    let sale = make_single_line_sale("GHOST", 2, 350);
    let err = s
        .complete_sale_deduction(&sale, None, &[], "cashier-1", None)
        .unwrap_err();

    match &err {
        CoreError::Validation { field, message } if *field == "stock" => {
            let psr: crate::sale_deduction::PartialStockResult =
                serde_json::from_str(message).unwrap();
            assert_eq!(psr.shortfalls.len(), 1);
            assert_eq!(psr.shortfalls[0].sku, "GHOST");
            assert_eq!(psr.shortfalls[0].primary_qty_available, 0);
        }
        other => panic!("expected Validation error, got {other:?}"),
    }
}

/// RED: an unreadable stock ledger must fail the sale loudly, not report the
/// product as out of stock. `stock_at_locations` reads one row per location and
/// `.unwrap_or(0)` used to turn any database failure into qty 0 -- a missing
/// row IS legitimate (the product was never stocked there), so the read must
/// distinguish "no row" (zero) from "cannot read" (error).
#[test]
fn complete_sale_deduction_fails_closed_when_stock_cannot_be_read() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);
    let sale = make_single_line_sale("COFFEE", 1, 350);

    conn.execute_batch("ALTER TABLE stock_summary RENAME TO stock_summary_hidden;")
        .unwrap();

    let err = s
        .complete_sale_deduction(&sale, None, &[], "cashier-1", None)
        .unwrap_err();
    match &err {
        CoreError::Validation { field, .. } if *field == "stock" => {
            panic!("a broken stock ledger must not read as empty stock: {err:?}")
        }
        _ => {}
    }
    assert!(
        err.to_string().contains("stock_summary"),
        "the error must name the unreadable table, got: {err}"
    );
}

#[test]
fn complete_sale_deduction_multi_line_partial_shortfall() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);
    seed_product_with_stock(&conn, "BAGEL", 0); // no stock for BAGEL

    // Build a 2-line sale manually.
    let cart = make_cart();
    let mut sale = Sale::from_cart(&cart).unwrap();
    // Override qty for BAGEL to exceed available stock.
    sale.lines[1].qty = 1;

    let err = s
        .complete_sale_deduction(&sale, None, &[], "cashier-1", None)
        .unwrap_err();

    match &err {
        CoreError::Validation { field, message } if *field == "stock" => {
            let psr: crate::sale_deduction::PartialStockResult =
                serde_json::from_str(message).unwrap();
            assert!(psr.requires_resolution);
            // Only BAGEL should be listed as a shortfall (COFFEE sufficed).
            assert_eq!(psr.shortfalls.len(), 1);
            assert_eq!(psr.shortfalls[0].sku, "BAGEL");
        }
        other => panic!("expected Validation error, got {other:?}"),
    }

    // COFFEE stock should NOT have been deducted (full rollback).
    let coffee_qty: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary \
             WHERE item_id = (SELECT id FROM products WHERE sku = 'COFFEE') \
             AND location_id = ?1",
            rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(coffee_qty, 10, "COFFEE stock unchanged (full rollback)");
}

#[test]
fn complete_sale_deduction_with_payment_splits() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350);
    let splits = tender(700);
    let result = s
        .complete_sale_deduction(&sale, None, &splits, "cashier-1", None)
        .unwrap();
    assert_eq!(result.status, SaleStatus::Pending);

    // Verify payment was recorded.
    let payment_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM payments WHERE sale_id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(payment_count, 1, "one payment row created");
}

/// COR-7: the sale-path payment insert omitted the `idempotency_key` column,
/// so a key supplied by a caller was silently dropped here even though
/// `create_payments` (db/payments.rs) persists it. The same `PaymentSplitArg`
/// therefore produced different rows depending on which writer ran, and the
/// `UNIQUE idx_payments_idempotency_key` index could never protect a checkout.
#[test]
fn complete_sale_deduction_persists_the_payment_idempotency_key() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350);
    let mut splits = tender(700);
    splits[0].idempotency_key = Some("idem-cor7-0001".into());

    s.complete_sale_deduction(&sale, None, &splits, "cashier-1", None)
        .unwrap();

    let stored = s.list_payments_for_sale(&sale.id).unwrap();
    assert_eq!(stored.len(), 1, "one payment row expected");
    assert_eq!(
        stored[0].idempotency_key.as_deref(),
        Some("idem-cor7-0001"),
        "the sale-path insert must persist the caller's idempotency key"
    );
}

/// COR-7 follow-on: the payment insert runs inside the same transaction as the
/// sale insert and the stock deduction, so persisting the key turns
/// `idx_payments_idempotency_key` (migrations/20260813_init.sql:1204) into a
/// whole-checkout replay guard. A second completion carrying the same key must
/// fail and leave no trace — not merely skip the payment row.
///
/// Pins behaviour rather than mechanism: if a future change moved the payment
/// insert out of the transaction, or started swallowing constraint errors, the
/// assertions below fail even though the key is still being written.
#[test]
fn complete_sale_deduction_rejects_a_replayed_idempotency_key_without_side_effects() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let mut splits = tender(700);
    splits[0].idempotency_key = Some("idem-cor7-replay".into());

    let sale = make_single_line_sale("COFFEE", 2, 350);
    s.complete_sale_deduction(&sale, None, &splits, "cashier-1", None)
        .unwrap();

    // A replay. Sale::from_cart mints a fresh id per call, so the second
    // attempt is a different sale carrying the same key — which is exactly
    // what a double-tapped checkout looks like once it reaches this layer.
    let replay = make_single_line_sale("COFFEE", 2, 350);
    let result = s.complete_sale_deduction(&replay, None, &splits, "cashier-1", None);
    assert!(
        result.is_err(),
        "a replayed idempotency key must not complete a second sale"
    );

    let sale_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |row| row.get(0))
        .unwrap();
    assert_eq!(sale_count, 1, "the replayed sale must not persist");

    let pay_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM payments", [], |row| row.get(0))
        .unwrap();
    assert_eq!(pay_count, 1, "the replayed payment must not persist");

    let coffee_qty: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary \
             WHERE item_id = (SELECT id FROM products WHERE sku = 'COFFEE') \
             AND location_id = ?1",
            rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(coffee_qty, 8, "stock deducted once, not twice");
}

/// One full-tender cash split for the given amount (MONEY-04 tests).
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

/// A non-cash tender that exceeds the bill is a double charge, not a change drawer.
///
/// PAYMENT-SPLIT-NON-CASH-OVERAGE-01. `validate_payment_splits_cover_total` accepted ANY
/// over-collection (`sum >= total`), so a card leg above the bill was recorded as takings
/// with no change column anywhere: the drawer expectation then included money the customer
/// never parted with. Cash overpayment is different — it is the change the cashier hands
/// back — so the excess is allowed up to the cash leg and refused beyond it.
#[test]
fn non_cash_tender_above_the_bill_is_refused() {
    let splits = vec![crate::PaymentSplitArg {
        method: "card".into(),
        amount_minor: 6000,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }];
    let err = validate_payment_splits_cover_total(&splits, 5000).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "payments",
                ..
            }
        ),
        "expected a payments validation refusal, got {err:?}"
    );
    assert!(
        err.to_string().contains("cash change"),
        "the message must explain the cash-change exception, got: {err}"
    );
}

#[test]
fn cash_tender_above_the_bill_is_allowed_so_change_can_be_given() {
    // The counterpart: refusing this would break every cash payment where the
    // customer pays with a round note and takes change.
    validate_payment_splits_cover_total(&tender(6000), 5000).unwrap();
}

#[test]
fn mixed_tender_may_exceed_the_bill_only_by_its_cash_leg() {
    let split = |method: &str, amount_minor: i64| crate::PaymentSplitArg {
        method: method.into(),
        amount_minor,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    };
    // 6000 against a 5000 bill: the 1000 excess is covered by the 2000 cash leg.
    validate_payment_splits_cover_total(&[split("card", 4000), split("cash", 2000)], 5000).unwrap();
    // Exactly at the boundary: 1500 excess, 1500 cash.
    validate_payment_splits_cover_total(&[split("card", 5000), split("cash", 1500)], 5000).unwrap();
    // A card leg carrying the excess is refused.
    let err =
        validate_payment_splits_cover_total(&[split("card", 5500), split("cash", 1000)], 5000)
            .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "payments",
                ..
            }
        ),
        "got {err:?}"
    );
}

/// The tender method is normalised at the WRITE, not trusted from the caller:
/// `sales_checkout.rs:908` lowercases before the INSERT, and the `payments.method`
/// CHECK constraint only admits the lowercase enum. Two bridge arms build splits
/// with different normalisation (one lowercases, the retry arm passes the string
/// through), so this core guarantee is what keeps the second arm safe — pin it so
/// a future "trust the caller" refactor cannot reintroduce uppercase rows that the
/// shift report's `tender = 'cash'` comparisons would silently miss.
#[test]
fn complete_sale_deduction_stores_lowercase_methods_from_shouty_callers() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // total 700
    let splits = vec![crate::PaymentSplitArg {
        method: "CASH".into(),
        amount_minor: 700,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }];
    s.complete_sale_deduction(&sale, None, &splits, "cashier-1", None)
        .unwrap();

    let method: String = conn
        .query_row(
            "SELECT method FROM payments WHERE sale_id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        method, "cash",
        "the stored tender must be the enum spelling"
    );
}

/// MONEY-04: payment splits must cover the ledger total. Over-tender is
/// allowed (change back); under-payment must be rejected even though the
/// old code happily persisted the sale — a hostile IPC caller could
/// complete a 700-minor sale with a 500-minor "payment".
#[test]
fn complete_sale_deduction_rejects_underpaid_payment_splits() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // total 700
    let result = s.complete_sale_deduction(&sale, None, &tender(500), "cashier-1", None);

    match result {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(
                field, "payments",
                "expected field 'payments', got '{field}'"
            );
            assert!(
                message.contains("do not cover"),
                "expected an under-payment message, got: {message}"
            );
        }
        other => panic!("under-paid splits must not complete the sale, got: {other:?}"),
    }

    // Nothing may be persisted: no sale row, no payment rows.
    assert!(
        s.get_sale(&sale.id).unwrap().is_none(),
        "no sale row may exist"
    );
    let payment_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM payments WHERE sale_id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(payment_count, 0, "no payment rows may exist");
}

/// C15, the like-with-like half, measured end to end rather than asserted.
///
/// The UI's payable total includes tip + service (`usePosState.ts` `total`),
/// and it is that number which drives the splits, so the splits legitimately
/// sum to MORE than the bare cart total. Before C15 the validator compared
/// the two different bases and only rejected a SHORTFALL, so a tip-bearing
/// tender passed for the wrong reason and an UNDERPAID one that covered only
/// the tip-exclusive part was accepted. Now `sale.total` carries the charges,
/// so the comparison is between like and like -- this test pins that: a
/// tender covering cart total + tip + service completes; one covering only the
/// cart total is refused.
#[test]
fn complete_sale_deduction_compares_charged_total_like_with_like() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    // Cart total 700, tip 100, service 50 -> payable 850.
    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    sale.tip_minor = 100;
    sale.service_charge_minor = 50;
    s.compute_sale_tax(&mut sale, &[], RoundingMode::Truncate)
        .unwrap();
    assert_eq!(
        sale.total.minor_units, 850,
        "payable total carries the charges"
    );

    // Underpaid against the PAYABLE total: 700 covers the cart but not the
    // charges, and must now be rejected.
    let underpaid = s.complete_sale_deduction(&sale, None, &tender(700), "cashier-1", None);
    match underpaid {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(
                field, "payments",
                "expected field 'payments', got '{field}'"
            );
            assert!(
                message.contains("do not cover"),
                "expected an under-payment message, got: {message}"
            );
        }
        other => panic!("700 must not cover an 850 payable total, got: {other:?}"),
    }
    assert!(
        s.get_sale(&sale.id).unwrap().is_none(),
        "the refused sale must not be persisted"
    );

    // The full payable tender completes, and the persisted total is the
    // charged one -- so the sale row and the payments table agree.
    s.complete_sale_deduction(&sale, None, &tender(850), "cashier-1", None)
        .expect("850 covers the payable total");
    let stored = s.get_sale(&sale.id).unwrap().expect("sale persisted");
    assert_eq!(
        stored.total.minor_units, 850,
        "the stored total is what the customer paid, charges included"
    );
}

/// The worst case: `payment_splits: Some([])` bypasses the command layer's
/// full-tender default and would previously complete a sale with zero
/// payment records.
#[test]
fn complete_sale_deduction_rejects_empty_payment_splits() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // total 700
    let result = s.complete_sale_deduction(&sale, None, &[], "cashier-1", None);

    match result {
        Err(CoreError::Validation { field, .. }) => {
            assert_eq!(
                field, "payments",
                "expected field 'payments', got '{field}'"
            );
        }
        other => panic!("empty splits must not complete the sale, got: {other:?}"),
    }
}

/// Over-tender must remain legal — the difference is change back to the
/// customer.
#[test]
fn complete_sale_deduction_accepts_overpaid_payment_splits() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // total 700
    let result = s
        .complete_sale_deduction(&sale, None, &tender(1000), "cashier-1", None)
        .unwrap();
    assert_eq!(result.status, SaleStatus::Pending);

    let paid: i64 = conn
        .query_row(
            "SELECT amount_minor FROM payments WHERE sale_id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(paid, 1000, "the over-tendered split is recorded for change");
}

/// A negative split could game the sum check (e.g. [900, -200] sums to
/// 700) while still writing garbage payment rows into reports.
#[test]
fn complete_sale_deduction_rejects_negative_payment_split() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // total 700
    let splits = vec![
        crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: 900,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        },
        crate::PaymentSplitArg {
            method: "other".into(),
            amount_minor: -200,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        },
    ];
    let result = s.complete_sale_deduction(&sale, None, &splits, "cashier-1", None);

    match result {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(
                field, "payments",
                "expected field 'payments', got '{field}'"
            );
            assert!(
                message.contains("non-negative"),
                "expected a non-negative message, got: {message}"
            );
        }
        other => panic!("negative splits must not complete the sale, got: {other:?}"),
    }
}

/// The resolved-shortfalls command shares the same ledger-write path and
/// must enforce the identical contract.
#[test]
fn complete_sale_with_resolved_shortfalls_rejects_underpaid_payment_splits() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // total 700
    let result = s.complete_sale_with_resolved_shortfalls(
        &sale,
        None,
        &tender(500),
        "cashier-1",
        None,
        &[],
        &[],
    );

    match result {
        Err(CoreError::Validation { field, .. }) => {
            assert_eq!(
                field, "payments",
                "expected field 'payments', got '{field}'"
            );
        }
        other => {
            panic!("resolved-shortfalls under-paid splits must not complete, got: {other:?}")
        }
    }
}

/// The split sum uses checked arithmetic: a hostile list whose total
/// overflows i64 must fail with a structured error, not wrap past the
/// sale total.
#[test]
fn complete_sale_deduction_rejects_overflowing_payment_split_sum() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // total 700
    let splits = vec![
        crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: i64::MAX,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        },
        crate::PaymentSplitArg {
            method: "card".into(),
            amount_minor: 1,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        },
    ];
    let result = s.complete_sale_deduction(&sale, None, &splits, "cashier-1", None);

    match result {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(
                field, "payments",
                "expected field 'payments', got '{field}'"
            );
            // MONEY-BOUNDS: the i64::MAX leg is now refused by the amount
            // ceiling before the sum is even attempted.
            assert!(
                message.contains("overflow") || message.contains("exceeds the maximum"),
                "expected an overflow/ceiling message, got: {message}"
            );
        }
        other => panic!("overflowing split sum must not complete the sale, got: {other:?}"),
    }
}

/// MONEY-03 follow-up: a negative line qty on a hand-built `Sale` would
/// record a negative ledger total AND credit stock (the deduction delta is
/// `-qty`, positive when qty is negative). `CartLine::new` asserts qty > 0
/// so this is unreachable from the front-end, but this Store API is the
/// ledger boundary — reject it up front.
#[test]
fn complete_sale_deduction_rejects_negative_line_qty() {
    use crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", -2, 350);
    let result = s.complete_sale_deduction(&sale, None, &tender(700), "cashier-1", None);

    match result {
        Err(CoreError::Validation { field, message }) => {
            // Every settlement door funnels through validate_sale_charges
            // BEFORE the per-line quantity loop, and a negative qty makes the
            // sale (and its line) totals negative too — so the refusal names
            // the total. The intent is unchanged: this hand-built sale must
            // never reach the ledger.
            assert_eq!(field, "total", "expected field 'total', got '{field}'");
            assert!(
                message.contains("must be non-negative"),
                "expected a non-negative-total message, got: {message}"
            );
        }
        other => panic!("negative qty must not complete the sale, got: {other:?}"),
    }

    // Stock must be untouched — a negative qty must never credit it.
    let remaining: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary \
             WHERE item_id = (SELECT id FROM products WHERE sku = 'COFFEE') \
             AND location_id = ?1",
            rusqlite::params![CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        remaining, 10,
        "stock must not be credited by a negative qty"
    );
}

/// F09 (round 111): ZERO is not a quantity on the settlement door either.
/// Before round 110 these loops tested `< 0`, so `qty: 0` reached the storage
/// CHECK (`CHECK (qty > 0)`) and came back as a `ConstraintViolation` instead
/// of the `Validation` the door documents. The sale must not complete and the
/// stock must stay put.
#[test]
fn complete_sale_deduction_rejects_zero_line_qty() {
    use crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 0, 350);
    match s.complete_sale_deduction(&sale, None, &tender(0), "cashier-1", None) {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "qty", "expected field 'qty', got '{field}'");
            assert!(
                message.contains("positive"),
                "expected a positive-qty message, got: {message}"
            );
        }
        other => panic!("zero qty must not complete the sale, got: {other:?}"),
    }

    let remaining: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary \
             WHERE item_id = (SELECT id FROM products WHERE sku = 'COFFEE') \
             AND location_id = ?1",
            rusqlite::params![CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 10, "a zero qty must not move stock");
}

/// The resolved-shortfalls command shares the same ledger-write path.
#[test]
fn complete_sale_with_resolved_shortfalls_rejects_negative_line_qty() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", -2, 350);
    let result = s.complete_sale_with_resolved_shortfalls(
        &sale,
        None,
        &tender(700),
        "cashier-1",
        None,
        &[],
        &[],
    );

    match result {
        Err(CoreError::Validation { field, .. }) => {
            // Same ordering as complete_sale_deduction: the negative total is
            // refused before the per-line quantity guard runs.
            assert_eq!(field, "total", "expected field 'total', got '{field}'");
        }
        other => panic!("negative qty must not complete the sale, got: {other:?}"),
    }
}

/// Same class as the negative-qty refusals above, one field over: the
/// settlement doors insert the sale row directly and never pass through
/// `validate_sale_money`, so a hand-built sale with a positive qty/total
/// but a negative subtotal (or line total / tax) used to settle and store
/// the negative amount verbatim, poisoning every report that sums it.
/// `create_sale` and the cloud materializer refuse this shape; the
/// settlement choke point (`validate_sale_charges`) must too.
#[test]
fn complete_sale_deduction_rejects_negative_subtotal_with_positive_qty() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    sale.subtotal = price(-700);
    let result = s.complete_sale_deduction(&sale, None, &tender(700), "cashier-1", None);

    match result {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(
                field, "subtotal",
                "expected field 'subtotal', got '{field}'"
            );
            assert!(
                message.contains("must be non-negative"),
                "expected a non-negative-subtotal message, got: {message}"
            );
        }
        other => panic!("negative subtotal must not complete the sale, got: {other:?}"),
    }
    assert!(
        s.get_sale(&sale.id).unwrap().is_none(),
        "a refused sale must not reach the ledger"
    );
}

// ── complete_sale_with_resolved_shortfalls (ADR-19 §6b) ─────

/// Resolution with sufficient stock at an alternative location success.
#[test]
fn complete_sale_with_resolved_shortfalls_splits_across_locations() {
    let conn = fresh();
    let s = store(&conn);
    let loc_a = "loc-a";
    let loc_b = "loc-b";
    setup_locations_with_stock(&conn, "COFFEE", loc_a, 5, loc_b, 10);

    let sale = make_single_line_sale("COFFEE", 12, 350);
    let resolution = crate::sale_deduction::ResolvedShortfall {
        sku: "COFFEE".into(),
        allocations: vec![
            crate::sale_deduction::LocationAllocation {
                location_id: crate::inventory::LocationId::from(loc_a),
                qty: 5,
            },
            crate::sale_deduction::LocationAllocation {
                location_id: crate::inventory::LocationId::from(loc_b),
                qty: 7,
            },
        ],
    };
    let result = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(4200),
            "cashier-1",
            None,
            &[resolution],
            &[],
        )
        .unwrap();
    // SF-01: the retry settles a captured payment — the sale must reach
    // 'completed', not linger as 'pending' (invisible to reports, and a
    // void time-bomb once the stale-pending reaper is wired).
    assert_eq!(result.status, SaleStatus::Completed);

    // Verify stock deducted correctly from both locations
    let stock_a: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'COFFEE') AND location_id = ?1",
            rusqlite::params![loc_a],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock_a, 0, "loc-a had 5, deducted 5 → 0");

    let stock_b: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'COFFEE') AND location_id = ?1",
            rusqlite::params![loc_b],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock_b, 3, "loc-b had 10, deducted 7 → 3");

    // Verify sale persisted with deduction_locations JSON
    let dl: String = conn
        .query_row(
            "SELECT deduction_locations FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        dl.contains(loc_a),
        "deduction_locations should reference loc-a"
    );
    assert!(
        dl.contains(loc_b),
        "deduction_locations should reference loc-b"
    );
}

/// SF-01: the shortfall retry writes a terminal status and clears the
/// pending-expiry window.
#[test]
fn complete_sale_with_resolved_shortfalls_marks_sale_completed() {
    let conn = fresh();
    let s = store(&conn);
    setup_locations_with_stock(&conn, "COFFEE", "loc-a", 5, "loc-b", 10);

    let sale = make_single_line_sale("COFFEE", 12, 350);
    let resolution = crate::sale_deduction::ResolvedShortfall {
        sku: "COFFEE".into(),
        allocations: vec![
            crate::sale_deduction::LocationAllocation {
                location_id: crate::inventory::LocationId::from("loc-a"),
                qty: 5,
            },
            crate::sale_deduction::LocationAllocation {
                location_id: crate::inventory::LocationId::from("loc-b"),
                qty: 7,
            },
        ],
    };
    s.complete_sale_with_resolved_shortfalls(
        &sale,
        None,
        &tender(4200),
        "cashier-1",
        None,
        &[resolution],
        &[],
    )
    .unwrap();

    let (status, expires): (String, Option<String>) = conn
        .query_row(
            "SELECT status, pending_expires_at FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, "completed", "retry sale must be terminal");
    assert!(
        expires.is_none(),
        "a completed sale must not carry a pending-expiry deadline"
    );
}

/// LOY-06: the shortfall retry is a completion path too — it must award
/// loyalty points like finalize_sale does.
#[test]
fn complete_sale_with_resolved_shortfalls_awards_loyalty_points() {
    let conn = fresh();
    let s = store(&conn);
    seed_customer_row(&conn, "cust-1");
    setup_locations_with_stock(&conn, "COFFEE", "loc-a", 5, "loc-b", 10);

    let mut sale = make_single_line_sale("COFFEE", 12, 350); // total 4200
    sale.customer_id = Some("cust-1".into());
    let resolution = crate::sale_deduction::ResolvedShortfall {
        sku: "COFFEE".into(),
        allocations: vec![
            crate::sale_deduction::LocationAllocation {
                location_id: crate::inventory::LocationId::from("loc-a"),
                qty: 5,
            },
            crate::sale_deduction::LocationAllocation {
                location_id: crate::inventory::LocationId::from("loc-b"),
                qty: 7,
            },
        ],
    };
    s.complete_sale_with_resolved_shortfalls(
        &sale,
        None,
        &tender(4200),
        "cashier-1",
        None,
        &[resolution],
        &[],
    )
    .unwrap();

    let points: Option<i64> = conn
        .query_row(
            "SELECT points FROM loyalty_transactions WHERE sale_id = ?1 AND txn_type = 'earn'",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .ok();
    // Bronze: 4200 * 10 / 100 = 420.
    assert_eq!(points, Some(420), "retry completion must award tier points");
}

/// Resolution sum validation rejects mismatch.
#[test]
fn complete_sale_with_resolved_shortfalls_rejects_bad_allocation_sum() {
    let conn = fresh();
    let s = store(&conn);
    let loc = "loc-a";
    setup_locations_with_stock(&conn, "TEA", loc, 10, "loc-other", 0);

    let sale = make_single_line_sale("TEA", 5, 200);
    // Allocation sum = 3, but requested = 5 → error
    let resolution = crate::sale_deduction::ResolvedShortfall {
        sku: "TEA".into(),
        allocations: vec![crate::sale_deduction::LocationAllocation {
            location_id: crate::inventory::LocationId::from(loc),
            qty: 3,
        }],
    };
    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &[],
            "cashier-1",
            None,
            &[resolution],
            &[],
        )
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if field == &"resolutions"),
        "expected Validation error for bad allocation sum, got: {err}"
    );
}

/// Insufficient stock at resolved location returns error.
#[test]
fn complete_sale_with_resolved_shortfalls_fails_on_second_check() {
    let conn = fresh();
    let s = store(&conn);
    let loc = "loc-a";
    setup_locations_with_stock(&conn, "CHA", loc, 2, "loc-other", 0);

    let sale = make_single_line_sale("CHA", 5, 150);
    // Try to allocate 5 from loc-a which only has 2 → error
    let resolution = crate::sale_deduction::ResolvedShortfall {
        sku: "CHA".into(),
        allocations: vec![crate::sale_deduction::LocationAllocation {
            location_id: crate::inventory::LocationId::from(loc),
            qty: 5,
        }],
    };
    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &[],
            "cashier-1",
            None,
            &[resolution],
            &[],
        )
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::InsufficientStockAtLocation { .. }),
        "expected InsufficientStockAtLocation for over-allocation, got: {err}"
    );
}

/// MONEY-03: the BOM ingredient total (`line.qty × quantity_required`)
/// comes from untrusted IPC qty and must use checked arithmetic like
/// `compute_line_tax` (TAX-04). Dev/test builds disable overflow
/// checks, so a bare `*` silently wraps and the deduction path either
/// completes the sale with a corrupt stock delta or fails downstream.
#[test]
fn complete_sale_deduction_bom_quantity_overflow_returns_validation_error() {
    use crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let conn = fresh();
    let s = store(&conn);

    // Composite 'service' product with a BOM recipe: the composite does
    // not track inventory, so only the ingredient path runs.
    // MONEY-BOUNDS: keep the sale total (3 minor) under the amount ceiling
    // so the BOM multiply is the refusal under test, not the ceiling.
    let (_burger_id, bun_id) = seed_bom_composite(&conn, "BURGER", "BUN", 10, i64::MAX / 2);

    // 3 * (i64::MAX / 2) overflows i64.
    let sale = make_single_line_sale("BURGER", 3, 1);
    let result = s.complete_sale_deduction(&sale, None, &[], "cashier-1", None);

    match result {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "qty", "expected field 'qty', got '{field}'");
            assert!(
                message.contains("overflow"),
                "expected an overflow message, got: {message}"
            );
        }
        other => {
            panic!("BOM qty × quantity_required overflow must not wrap silently, got: {other:?}")
        }
    }

    // The deduction must never be applied.
    let bun_stock: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary \
             WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![bun_id, CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        bun_stock, 10,
        "stock must be untouched when the BOM total overflows"
    );
}

/// MONEY-03: the resolved-shortfalls command shares the same unchecked
/// BOM multiply for non-resolution lines; pin the same overflow contract.
#[test]
fn complete_sale_with_resolved_shortfalls_bom_quantity_overflow_returns_validation_error() {
    use crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let conn = fresh();
    let s = store(&conn);

    let (_burger_id, bun_id) = seed_bom_composite(&conn, "BURGER", "BUN", 10, i64::MAX / 2);

    // No resolutions: the non-resolution BOM path runs. Sale total stays
    // under the MONEY-BOUNDS ceiling; the BOM multiply overflows.
    let sale = make_single_line_sale("BURGER", 3, 1);
    let result =
        s.complete_sale_with_resolved_shortfalls(&sale, None, &[], "cashier-1", None, &[], &[]);

    match result {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "qty", "expected field 'qty', got '{field}'");
            assert!(
                message.contains("overflow"),
                "expected an overflow message, got: {message}"
            );
        }
        other => {
            panic!("BOM qty × quantity_required overflow must not wrap silently, got: {other:?}")
        }
    }

    let bun_stock: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary \
             WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![bun_id, CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        bun_stock, 10,
        "stock must be untouched when the BOM total overflows"
    );
}

/// Non-resolution lines still get deducted from primary location.
#[test]
fn complete_sale_with_resolved_shortfalls_deducts_unresolved_lines_at_primary() {
    use crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let conn = fresh();
    let s = store(&conn);
    setup_locations_with_stock(
        &conn,
        "COFFEE",
        crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
        20,
        "loc-wh",
        50,
    );
    setup_locations_with_stock(
        &conn,
        "BAGEL",
        crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
        10,
        "loc-wh",
        30,
    );

    // Only COFFEE has a resolution; BAGEL should be deducted from primary (default UUID)
    let sale = {
        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(Sku::new("COFFEE"), 3, price(350)))
            .unwrap();
        cart.add_line(CartLine::new(Sku::new("BAGEL"), 2, price(450)))
            .unwrap();
        Sale::from_cart(&cart).unwrap()
    };

    let resolution = crate::sale_deduction::ResolvedShortfall {
        sku: "COFFEE".into(),
        allocations: vec![crate::sale_deduction::LocationAllocation {
            location_id: crate::inventory::LocationId::from("loc-wh"),
            qty: 3,
        }],
    };
    let result = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(1950),
            "cashier-1",
            None,
            &[resolution],
            &[],
        )
        .unwrap();
    // SF-01: retry completion is terminal.
    assert_eq!(result.status, SaleStatus::Completed);

    // COFFEE deducted 3 from loc-wh (50 → 47)
    let coffee_wh: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'COFFEE') AND location_id = ?1",
            rusqlite::params!["loc-wh"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(coffee_wh, 47, "loc-wh had 50, deducted 3 → 47");

    // BAGEL deductible from canonical default (10 seeded, 2 deducted → 8)
    let bagel_def: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'BAGEL') AND location_id = ?1",
            rusqlite::params![CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(bagel_def, 8, "canonical default had 10, deducted 2 → 8");
}

/// Empty resolutions (no shortfalls) still deducts all stock from primary.
#[test]
fn complete_sale_with_resolved_shortfalls_empty_resolutions_deducts_at_primary() {
    let conn = fresh();
    let s = store(&conn);
    setup_locations_with_stock(
        &conn,
        "COFFEE",
        crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
        10,
        "loc-wh",
        20,
    );

    let sale = make_single_line_sale("COFFEE", 3, 350);
    let result = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(1050),
            "cashier-1",
            None,
            &[],
            &[],
        )
        .unwrap();
    // SF-01: retry completion is terminal.
    assert_eq!(result.status, SaleStatus::Completed);

    // COFFEE deducted 3 from canonical default
    let stock: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'COFFEE') AND location_id = ?1",
            rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock, 7, "canonical default had 10, deducted 3 → 7");
    // loc-wh should be untouched
    let stock_wh: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'COFFEE') AND location_id = ?1",
            rusqlite::params!["loc-wh"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock_wh, 20, "loc-wh untouched");
}

// ── ADR-19 §16.2 acceptance tests ──────────────────────────────

/// Multi-binding sale with insufficient primary stock → shortfall
/// returned AND no sale row persists (full rollback).
#[test]
fn complete_sale_partial_shortfall_rolls_back_sale_row() {
    let conn = fresh();
    let s = store(&conn);

    // ── set up a multi-binding workspace ────────────────────────
    conn.execute_batch(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES
            ('loc-pri', 'Primary', 'store'),
            ('loc-sec', 'Secondary', 'warehouse');
         -- Not primary: the provisioned seeder already owns is_primary=1 (partial
         -- unique), and this test only needs a locations row to point at.
         INSERT OR IGNORE INTO locations (id, name, is_primary) VALUES ('store-1', 'Test Store', 0);
         INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name)
            VALUES ('ws-multi-test',
                (SELECT key FROM workspace_types LIMIT 1),
                'store-1', 'Multi-Test');
         INSERT OR IGNORE INTO workspace_inventory_locations (id, instance_id, location_id, is_primary, sort_order)
            VALUES ('wsl-pri', 'ws-multi-test', 'loc-pri', 1, 0),
                   ('wsl-sec', 'ws-multi-test', 'loc-sec', 0, 1);",
    )
    .unwrap();
    let product_id = seed_product_with_stock(&conn, "COFFEE", 0);
    // Stock only at the secondary location (primary has 0).
    conn.execute(
        "INSERT OR REPLACE INTO stock_summary (item_id, location_id, qty) VALUES (?1, 'loc-sec', 5)",
        rusqlite::params![product_id],
    )
    .unwrap();

    let sale = make_single_line_sale("COFFEE", 2, 350);
    let err = s
        .complete_sale_deduction(&sale, Some("ws-multi-test"), &[], "cashier-1", None)
        .unwrap_err();

    match &err {
        CoreError::Validation { field, message } if *field == "stock" => {
            let psr: crate::sale_deduction::PartialStockResult =
                serde_json::from_str(message).unwrap();
            assert!(psr.requires_resolution);
            assert_eq!(psr.shortfalls.len(), 1);
            assert_eq!(psr.shortfalls[0].sku, "COFFEE");
            assert_eq!(
                psr.shortfalls[0].primary_location_id,
                crate::inventory::LocationId::from("loc-pri")
            );
            assert_eq!(psr.shortfalls[0].primary_qty_available, 0);
            assert_eq!(psr.shortfalls[0].deficit, 2);
            // Should have loc-sec as an alternative
            assert!(
                psr.shortfalls[0]
                    .alternatives
                    .iter()
                    .any(|a| a.location_id == crate::inventory::LocationId::from("loc-sec")),
                "expected loc-sec as alternative"
            );
        }
        other => panic!("expected Validation error with field=stock, got {other:?}"),
    }

    // Verify NO sale row was created (full rollback).
    let sale_exists: bool = conn
        .query_row(
            "SELECT 1 FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |_| Ok(true),
        )
        .unwrap_or(false);
    assert!(
        !sale_exists,
        "sale row must not exist after shortfall rollback"
    );
}

/// F2-5: a claimed estimate stamps the core-authored note at insert.
#[test]
fn checkout_stamps_estimate_note_when_the_client_claims_one() {
    let conn = fresh();
    let s = store(&conn);
    setup_locations_with_stock(&conn, "ESP", "loc-pri", 10, "loc-sec", 0);
    let mut sale = make_single_line_sale("ESP", 2, 350);
    sale.tax_total = price(70);
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[crate::inventory::LocationId::from("loc-pri")],
        &tender(770),
        "cashier-1",
        None,
        &[],
        true,
    )
    .unwrap();
    let note: String = conn
        .query_row(
            "SELECT tax_estimate_note FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |r| r.get(0),
        )
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&note).unwrap();
    assert_eq!(
        parsed["estimated"].as_bool(),
        Some(true),
        "the claim is recorded"
    );
    assert_eq!(
        parsed["computed_tax"], 70,
        "the tax is CORE's computed number, not a client string"
    );
}

/// F2-5: no claim = no stamp — NULL must never read as a claim.
#[test]
fn checkout_leaves_the_note_null_without_a_claim() {
    let conn = fresh();
    let s = store(&conn);
    setup_locations_with_stock(&conn, "ESP", "loc-pri", 10, "loc-sec", 0);
    let sale = make_single_line_sale("ESP", 2, 350);
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[crate::inventory::LocationId::from("loc-pri")],
        &tender(770),
        "cashier-1",
        None,
        &[],
        false,
    )
    .unwrap();
    let note: Option<String> = conn
        .query_row(
            "SELECT tax_estimate_note FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(note.is_none(), "no claim must leave the note NULL");
}

/// Void of a multi-location pending sale credits stock back to
/// each original deduction source (ADR-19 §5.3 / §16.2).
///
/// SF-01 note: this used to build the multi-location `deduction_locations`
/// JSON via the shortfall retry — but retry sales are now terminal
/// (`completed`) and `void_pending_sale` correctly rejects them. The
/// route-order checkout path produces the same multi-location JSON on a
/// genuinely pending sale, which is what this test is about.
#[test]
fn void_sale_credits_back_to_original_deduction_source() {
    let conn = fresh();
    let s = store(&conn);
    let loc_a = "loc-v-a";
    let loc_b = "loc-v-b";

    // ── pending sale with split-location deduction_locations ─────
    setup_locations_with_stock(&conn, "TEA", loc_a, 10, loc_b, 5);
    let sale = make_single_line_sale("TEA", 12, 200);
    s.complete_sale_deduction_with_locations(
        &sale,
        None,
        &[
            crate::inventory::LocationId::from(loc_a),
            crate::inventory::LocationId::from(loc_b),
        ],
        &tender(2400),
        "cashier-1",
        None,
        &[],
    )
    .unwrap();

    // Confirm stock was deducted (route order: 10 from a, 2 from b).
    let stock_a_before: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'TEA') AND location_id = ?1",
            rusqlite::params![loc_a],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock_a_before, 0, "loc-a had 10, deducted 10 → 0");

    let stock_b_before: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'TEA') AND location_id = ?1",
            rusqlite::params![loc_b],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock_b_before, 3, "loc-b had 5, deducted 2 → 3");

    // ── void the pending sale ───────────────────────────────────
    s.void_pending_sale(&sale.id).unwrap();

    // Verify stock was credited BACK to each location.
    let stock_a_after: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'TEA') AND location_id = ?1",
            rusqlite::params![loc_a],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock_a_after, 10, "loc-a credited back to original 10");

    let stock_b_after: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'TEA') AND location_id = ?1",
            rusqlite::params![loc_b],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock_b_after, 5, "loc-b credited back to original 5");

    // Verify sale status is voided.
    let loaded = s.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.status, SaleStatus::Voided);
}

/// A multi-tenant file must freeze the sale's OWN tenant's cost.
///
/// `UNIQUE (tenant_id, sku)` (the 20260831 per-tenant unique rebuild) makes two
/// tenants' identical SKU legal in one file, and `insert_sale_line` is handed the
/// sale's tenant — but the product lookup filtered on `sku` alone, so the FIRST
/// row the planner returned won. There was no ORDER BY either, so which tenant's
/// cost got frozen was whichever row the b-tree yielded, and the margin was
/// permanently attributed to the wrong tenant. The PG writer filters by tenant
/// (`crates/kasirmu-api/src/pg/sales.rs`), so the two layers disagreed as well.
#[test]
fn a_multi_tenant_file_freezes_the_cost_of_the_sale_s_own_tenant() {
    let conn = fresh();
    let s = store(&conn);
    // Same sku, two tenants, different costs. 'default' sorts/inserts first, so
    // a sku-only lookup can only ever find its 1200.
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, cost_minor, tenant_id) \
         VALUES ('prod-cost-a', 'LATTE', 'House Latte', 500, 'USD', 'retail', 1200, 'default')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, cost_minor, tenant_id) \
         VALUES ('prod-cost-b', 'LATTE', 'House Latte', 500, 'USD', 'retail', 2500, 'tenant-b')",
        [],
    )
    .unwrap();

    let sale = make_single_line_sale("LATTE", 1, 500);
    s.create_sale_for_tenant(&sale, "tenant-b", SaleOrigin::Legacy)
        .expect("create_sale_for_tenant");

    let frozen: Option<i64> = conn
        .query_row(
            "SELECT cost_minor FROM sale_lines WHERE sale_id = ?1",
            rusqlite::params![sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        frozen,
        Some(2500),
        "tenant-b's sale must freeze tenant-b's cost (2500), never the first row's (1200)"
    );
}

#[test]
fn void_pending_sale_with_recipe_restores_ingredient_stock() {
    let conn = fresh();
    let s = store(&conn);

    let ing_id = uuid::Uuid::now_v7().to_string();
    let ing_sku = "ING-VOID-RECIPE";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Raw Material', 500, 'USD', 'retail')",
        rusqlite::params![ing_id, ing_sku],
    )
    .unwrap();

    let default_loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 20)",
        rusqlite::params![ing_id, default_loc],
    )
    .unwrap();

    let dish_id = uuid::Uuid::now_v7().to_string();
    let dish_sku = "DISH-VOID-RECIPE";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Prepared Meal', 2000, 'USD', 'restaurant')",
        rusqlite::params![dish_id, dish_sku],
    )
    .unwrap();

    // 1 dish requires 3 units of raw material
    s.set_recipe(
        &dish_id,
        &[crate::recipe::RecipeIngredientInput {
            ingredient_product_id: ing_id.clone(),
            quantity_required: 3,
            unit: "pcs".to_string(),
        }],
    )
    .unwrap();

    // Sell 2 dishes -> deducts 6 raw material
    let sale = make_single_line_sale(dish_sku, 2, 2000);
    s.complete_sale_deduction_with_locations(
        &sale,
        None,
        &[crate::inventory::LocationId::from(default_loc)],
        &tender(4000),
        "cashier-1",
        None,
        &[],
    )
    .unwrap();

    // Confirm ingredient stock was deducted: 20 - 6 = 14
    let ing_stock_before: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![ing_id, default_loc],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ing_stock_before, 14, "20 - (2 * 3) = 14");

    // Void the pending sale
    s.void_pending_sale(&sale.id).unwrap();

    // Confirm ingredient stock was RESTORED back to 20
    let ing_stock_after: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![ing_id, default_loc],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        ing_stock_after, 20,
        "ingredient stock must be restored to original 20 on void"
    );

    // Confirm restaurant dish itself has no phantom stock summary rows
    let dish_stock_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_summary WHERE item_id = ?1",
            rusqlite::params![dish_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        dish_stock_rows, 0,
        "non-inventory restaurant dish must have no stock rows created"
    );
}

/// Two threads attempting complete_sale_deduction on the same SKU: one
/// succeeds, the other fails — and *how* it fails is what separates the two
/// transaction modes (ADR-19 §5.2).
///
/// A `BEGIN IMMEDIATE` takes the write lock at BEGIN, so the loser's BEGIN
/// is what waits out the winner via the busy timeout below; it then opens
/// against the winner's COMMITTED state and is refused by the stock check.
/// A deferred BEGIN enters immediately, reads the pre-winner snapshot, and
/// dies on its first write with `SQLITE_BUSY_SNAPSHOT` ("database is
/// locked") — an error the busy handler cannot absorb. So the assertion is
/// on the loser's ERROR: a lock error here means the money path regressed to
/// `unchecked_transaction()` (DEFERRED).
#[test]
fn concurrent_complete_sale_serialized_by_begin_immediate() {
    // Use a file-based DB so two connections can access it concurrently.
    // The guard owns the directory and deletes it on drop; it must outlive
    // every thread that opens the file below.
    let scratch = kasirmu_test_support::ScratchDir::new("sale-concurrent");
    let dir = scratch.path();
    let db_path = dir.join("test.db");

    // Clone the schema from a fresh_db() snapshot into the file DB.
    {
        let mut file_conn = rusqlite::Connection::open(&db_path).unwrap();
        {
            let template = crate::migrations::fresh_db();
            let backup = rusqlite::backup::Backup::new(&template, &mut file_conn).unwrap();
            backup
                .run_to_completion(10, std::time::Duration::from_millis(0), None)
                .unwrap();
        }
        let pid = uuid::Uuid::now_v7().to_string();
        file_conn
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
                 VALUES (?1, 'COFFEE', 'Coffee', 1000, 'USD', 'retail')",
                rusqlite::params![pid],
            )
            .unwrap();
        file_conn
            .execute(
                "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 2)",
                rusqlite::params![pid, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            )
            .unwrap();
    }

    let sale = std::sync::Arc::new(make_single_line_sale("COFFEE", 2, 350));

    let mut handles = Vec::new();
    for i in 0..2 {
        let p = db_path.clone();
        let sl = sale.clone();
        handles.push(std::thread::spawn(move || {
            let conn = rusqlite::Connection::open(&p).unwrap();
            // Production shape: `migrations::run` sets this on every
            // connection. Without it the loser fails instantly instead of
            // waiting at BEGIN, and the test cannot tell IMMEDIATE from
            // DEFERRED.
            conn.busy_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            let store = Store::new(&conn);
            let result = store.complete_sale_deduction(&sl, None, &tender(700), "cashier-1", None);
            (i, result)
        }));
    }

    let mut success_count = 0;
    let mut failures = Vec::new();
    for h in handles {
        match h.join().unwrap() {
            (_, Ok(_)) => success_count += 1,
            (i, Err(e)) => {
                tracing::info!(thread = i, error = %e, "concurrent sale failed as expected");
                failures.push(e);
            }
        }
    }

    assert_eq!(
        success_count, 1,
        "exactly one thread should succeed with BEGIN IMMEDIATE"
    );
    assert_eq!(failures.len(), 1, "one winner, one loser");

    // The error IS the assertion — see this test's doc comment.
    let loser = &failures[0];
    assert!(
        !is_sqlite_lock_error(loser),
        "loser must be refused by the stock check against the winner's committed \
         state, not by a SQLite lock: a busy/locked error means the transaction \
         opened DEFERRED and hit SQLITE_BUSY_SNAPSHOT. Got: {loser:?}"
    );
    assert!(
        matches!(loser, CoreError::Validation { field, .. } if *field == "stock"),
        "loser must fail the stock check, got: {loser:?}"
    );
}

/// True when a `CoreError` wraps a SQLite busy/locked failure — the
/// `SQLITE_BUSY` / `SQLITE_BUSY_SNAPSHOT` / `SQLITE_LOCKED` family the
/// busy handler cannot absorb.
fn is_sqlite_lock_error(err: &CoreError) -> bool {
    matches!(
        err,
        CoreError::Db(rusqlite::Error::SqliteFailure(code, _))
            if code.code == rusqlite::ErrorCode::DatabaseBusy
                || code.code == rusqlite::ErrorCode::DatabaseLocked
    )
}

#[test]
fn void_pending_sale_nonexistent_sale_errors() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.void_pending_sale("nonexistent").unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "pending sale",
            ..
        }
    ));
}

#[test]
fn void_pending_sale_malformed_deduction_locations_errors() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();

    // Insert a sale with malformed JSON in deduction_locations
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id,
                            created_at, updated_at, subtotal_minor, tax_total_minor,
                            deduction_locations, version)
         VALUES (?1, 1000, 'USD', 1, 'pending', 'CASH', 1000, 0, NULL, 'user-1',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0, 'not-valid-json', 1)",
        rusqlite::params![sale.id],
    )
    .unwrap();

    let err = s.void_pending_sale(&sale.id).unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "deduction_locations",
            ..
        }
    ));
}

/// RED (round AB): a sale created through the import/CLI door
/// (`create_sale`) has NO deduction_locations — the column is nullable
/// and the INSERT omits it — yet `void_pending_sale` read it as a
/// non-null String, so voiding such a sale crashed with
/// Db(InvalidColumnType) instead of voiding. Desired semantics: a NULL
/// deduction history means there is nothing to credit back — the void
/// succeeds WITHOUT inventing stock movements (skip-credit, not
/// default-credit: crediting the canonical default location would
/// fabricate stock for an import with no proven deduction).
#[test]
fn void_pending_sale_with_null_deduction_locations_succeeds_without_crediting() {
    let conn = fresh();
    let s = store(&conn);
    let cart = make_cart();
    let sale = Sale::from_cart(&cart).unwrap();

    // Import-door shape: INSERT without the deduction_locations column,
    // leaving it NULL.
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id,
                            created_at, updated_at, subtotal_minor, tax_total_minor, version)
         VALUES (?1, 1150, 'USD', 3, 'pending', 'CASH', 1150, 0, NULL, 'user-1',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1150, 0, 1)",
        rusqlite::params![sale.id],
    )
    .unwrap();

    s.void_pending_sale(&sale.id).unwrap();

    // The sale is voided…
    let status: String = conn
        .query_row(
            "SELECT status FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "voided", "import-door sale must be voidable");

    // …and NO stock movements were invented by the void.
    let movements: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_movements sm
             JOIN products p ON p.id = sm.item_id
             WHERE sm.reason = 'void_pending' AND p.sku IN ('COFFEE', 'BAGEL')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        movements, 0,
        "void of a sale with no deduction history must not credit stock"
    );
}

#[test]
fn void_pending_sale_twice_errors() {
    let conn = fresh();
    let s = store(&conn);

    // Seed a product and stock
    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-test', 'TEST-1', 'Test', 5000, 'IDR', 'retail')",
        [],
    )
    .unwrap();
    let default_loc = crate::location_resolver::get_default_location_id();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) \
         VALUES ('prod-test', ?1, 10)",
        rusqlite::params![default_loc.as_str()],
    )
    .unwrap();

    // Use Sale::from_cart to create a sale — the only public constructor.
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("TEST-1"), 3, price(5000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();

    s.complete_sale_deduction(&sale, None, &tender(15000), "staff-1", None)
        .unwrap();

    // First void succeeds
    s.void_pending_sale(&sale.id).unwrap();

    // Second void fails — sale is now 'voided', not 'pending'
    let err = s.void_pending_sale(&sale.id).unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "pending sale",
            ..
        }
    ));
}

// ── ADR-20 stale-pending-sale reaper ─────────────────────────

#[test]
fn reap_stale_pending_sales_voids_expired_sales() {
    // ADR-20 criterion 20-5: stale pending sale after 30 min is auto-voided.
    let conn = fresh();
    let s = store(&conn);

    // Seed a product and stock.
    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-reap', 'REAP-1', 'Reap Test', 1000, 'IDR', 'retail')",
        [],
    )
    .unwrap();
    let default_loc = crate::location_resolver::get_default_location_id();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) \
         VALUES ('prod-reap', ?1, 10)",
        rusqlite::params![default_loc.as_str()],
    )
    .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("REAP-1"), 2, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();

    s.complete_sale_deduction(&sale, None, &tender(2000), "staff-1", None)
        .unwrap();

    // Manually set pending_expires_at to 1 hour in the past.
    let past = chrono::Utc::now()
        .checked_sub_signed(chrono::Duration::hours(1))
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap();
    conn.execute(
        "UPDATE sales SET pending_expires_at = ?1 WHERE id = ?2",
        rusqlite::params![past, sale.id],
    )
    .unwrap();

    // Reap should find and void the stale sale.
    let count = s.reap_stale_pending_sales().unwrap();
    assert_eq!(count, 1, "expected 1 stale sale to be voided");

    // Verify sale is now voided.
    let status: String = conn
        .query_row(
            "SELECT status FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "voided");

    // Verify stock was credited back (original qty restored).
    let qty: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary \
             WHERE item_id = 'prod-reap' AND location_id = ?1",
            rusqlite::params![default_loc.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(qty, 10, "stock should be restored to 10 after void");
}

#[test]
fn reap_stale_pending_sales_skips_fresh_sales() {
    // Verify that non-expired pending sales are NOT voided.
    let conn = fresh();
    let s = store(&conn);

    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-fresh', 'FRESH-1', 'Fresh Test', 1000, 'IDR', 'retail')",
        [],
    )
    .unwrap();
    let default_loc = crate::location_resolver::get_default_location_id();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) \
         VALUES ('prod-fresh', ?1, 10)",
        rusqlite::params![default_loc.as_str()],
    )
    .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("FRESH-1"), 1, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();

    // Use complete_sale_deduction which sets pending_expires_at = NOW + 30 min.
    s.complete_sale_deduction(&sale, None, &tender(1000), "staff-1", None)
        .unwrap();

    // Reap should NOT touch this fresh sale.
    let count = s.reap_stale_pending_sales().unwrap();
    assert_eq!(count, 0, "fresh pending sale should not be reaped");

    let status: String = conn
        .query_row(
            "SELECT status FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "pending");
}

#[test]
fn finalize_and_void_concurrent_exclusive() {
    // ADR-20 criterion 20-6: concurrent finalize and void on same sale
    // — only the first should succeed; second must see status already changed.
    let conn = fresh();
    let s = store(&conn);

    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-c20-6', 'C206-1', 'C206', 1000, 'IDR', 'retail')",
        [],
    )
    .unwrap();
    let default_loc = crate::location_resolver::get_default_location_id();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) \
         VALUES ('prod-c20-6', ?1, 10)",
        rusqlite::params![default_loc.as_str()],
    )
    .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("C206-1"), 1, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();

    s.complete_sale_deduction(&sale, None, &tender(1000), "staff-1", None)
        .unwrap();

    // First operation succeeds (finalize).
    s.finalize_sale(&sale.id).unwrap();
    let status: String = conn
        .query_row(
            "SELECT status FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "completed");

    // Second operation (void) should fail because status is now 'completed'.
    let err = s.void_pending_sale(&sale.id).unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { .. }),
        "expected NotFound for already-finalized sale, got: {err:?}"
    );
}

// ── Customer history (CUST-05) ─────────────────────────────────

fn seed_customer_row(conn: &rusqlite::Connection, id: &str) {
    // INSERT OR IGNORE keeps repeated seeding of the same customer id
    // idempotent (several sales can share one customer).
    conn.execute(
        "INSERT OR IGNORE INTO customers (id, name, created_at, updated_at)
         VALUES (?1, ?2, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        rusqlite::params![id, format!("Customer {id}")],
    )
    .unwrap();
}

fn seed_sale_for_customer(
    conn: &rusqlite::Connection,
    id: &str,
    customer_id: &str,
    total_minor: i64,
) {
    seed_customer_row(conn, customer_id);
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES (?1, ?2, 'USD', 1, 'completed', ?3, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', ?2, 0)",
        rusqlite::params![id, total_minor, customer_id],
    )
    .unwrap();
}

#[test]
fn list_sales_for_customer_returns_only_that_customers_sales() {
    let conn = fresh();
    seed_sale_for_customer(&conn, "s-1", "cust-1", 1000);
    seed_sale_for_customer(&conn, "s-2", "cust-1", 2000);
    seed_sale_for_customer(&conn, "s-3", "cust-2", 3000);

    let (items, total) = store(&conn)
        .list_sales_for_customer("cust-1", 100, 0)
        .unwrap();
    assert_eq!(total, 2);
    assert_eq!(items.len(), 2);
    assert!(
        items
            .iter()
            .all(|s| s.customer_id.as_deref() == Some("cust-1"))
    );
}

#[test]
fn list_sales_for_customer_orders_most_recent_first() {
    let conn = fresh();
    seed_customer_row(&conn, "cust-1");
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('s-old', 100, 'USD', 1, 'completed', 'cust-1', '2024-01-01T00:00:00.000Z', '2024-01-01T00:00:00.000Z', 100, 0),
                ('s-new', 200, 'USD', 1, 'completed', 'cust-1', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 200, 0)",
        [],
    )
    .unwrap();

    let (items, _) = store(&conn)
        .list_sales_for_customer("cust-1", 100, 0)
        .unwrap();
    assert_eq!(items[0].id, "s-new");
    assert_eq!(items[1].id, "s-old");
}

#[test]
fn list_sales_for_customer_paginates() {
    let conn = fresh();
    for i in 0..3 {
        seed_sale_for_customer(&conn, &format!("s-{i}"), "cust-1", i);
    }

    let (page, total) = store(&conn)
        .list_sales_for_customer("cust-1", 2, 0)
        .unwrap();
    assert_eq!(total, 3);
    assert_eq!(page.len(), 2);

    let (rest, _) = store(&conn)
        .list_sales_for_customer("cust-1", 2, 2)
        .unwrap();
    assert_eq!(rest.len(), 1);
}

#[test]
fn list_sales_for_customer_no_sales_returns_empty() {
    let conn = fresh();
    let (items, total) = store(&conn)
        .list_sales_for_customer("cust-ghost", 100, 0)
        .unwrap();
    assert_eq!(items, []);
    assert_eq!(total, 0);
}

// ── Tax Rate Resolution Direct Tests ───────────────────────────────────

#[test]
fn resolve_best_tax_rates_returns_product_level_rates() {
    let conn = fresh();
    let s = store(&conn);

    // Arrange: Create two tax rates and assign both to product
    let vat_rate_id = seed_tax_rate(&conn, "VAT 10%", 1000, false, false);
    let sales_tax_id = seed_tax_rate(&conn, "Sales Tax 5%", 500, false, false);
    let _product_id = seed_product(&conn, "TEST-SKU", None);

    // Assign both tax rates to the product
    s.set_product_tax_rates("TEST-SKU", &[vat_rate_id.clone(), sales_tax_id.clone()])
        .unwrap();

    // Act: Resolve tax rates for the SKU
    let rates = s.resolve_best_tax_rates_for_sku("TEST-SKU").unwrap();

    // Assert: Both product-level rates should be returned (order may vary)
    assert_eq!(rates.len(), 2);
    let rate_ids: HashSet<_> = rates.iter().map(|r| r.id.as_str()).collect();
    assert!(rate_ids.contains(vat_rate_id.as_str()));
    assert!(rate_ids.contains(sales_tax_id.as_str()));
}

#[test]
fn resolve_best_tax_rates_falls_back_to_category_level() {
    let conn = fresh();
    let s = store(&conn);

    // Arrange: Create category tax rate, product with no direct rates but category assigned
    let cat_rate_id = seed_tax_rate(&conn, "Category Tax 8%", 800, false, false);
    let category_id = "CAT-TEST";
    s.create_category(category_id, "Test Category", "#ffffff", "")
        .unwrap();
    s.set_category_tax_rates(category_id, std::slice::from_ref(&cat_rate_id))
        .unwrap();

    seed_product_with_category(&conn, "TEST-SKU", Some(category_id));
    // Note: No product-level tax rates assigned

    // Act: Resolve tax rates for the SKU
    let rates = s.resolve_best_tax_rates_for_sku("TEST-SKU").unwrap();

    // Assert: Category-level rate should be returned
    assert_eq!(rates.len(), 1);
    assert_eq!(rates[0].id, cat_rate_id);
    assert_eq!(rates[0].name, "Category Tax 8%");
    assert_eq!(rates[0].rate_bps, 800);
}

#[test]
fn resolve_best_tax_rates_falls_back_to_default_store_rate() {
    let conn = fresh();
    let s = store(&conn);

    // Arrange: Create default store tax rate, product with no direct or category rates
    let default_rate_id = seed_tax_rate(&conn, "Default Store Tax 5%", 500, true, false);
    let _product_id = seed_product(&conn, "TEST-SKU", None);
    // Note: No product-level tax rates, no category assigned

    // Act: Resolve tax rates for the SKU
    let rates = s.resolve_best_tax_rates_for_sku("TEST-SKU").unwrap();

    // Assert: Default store rate should be returned
    assert_eq!(rates.len(), 1);
    assert_eq!(rates[0].id, default_rate_id);
    assert_eq!(rates[0].name, "Default Store Tax 5%");
    assert!(rates[0].is_default);
}

#[test]
fn resolve_best_tax_rates_returns_empty_when_no_rates_exist() {
    let conn = fresh();
    let s = store(&conn);

    // Arrange: Create product with no tax rates assigned anywhere
    let _product_id = seed_product(&conn, "TEST-SKU", None);
    // Note: No tax rates created at all, no product/category assignments

    // Act: Resolve tax rates for the SKU
    let rates = s.resolve_best_tax_rates_for_sku("TEST-SKU").unwrap();

    // Assert: Empty vector should be returned
    assert_eq!(rates, []);
}

#[test]
fn a_db_failure_in_the_category_probe_does_not_bill_the_tenant_default_rate() {
    let conn = fresh();
    let s = store(&conn);

    // Arrange: a category-assigned rate AND a different store default, with the
    // product assigned to the category. Resolving normally must return the
    // category rate -- level 2 -- and never the default.
    seed_tax_rate(&conn, "Default Store Tax 5%", 500, true, false);
    let cat_rate_id = seed_tax_rate(&conn, "Category Tax 8%", 800, false, false);
    s.create_category("CAT-TEST", "Test Category", "#ffffff", "")
        .unwrap();
    s.set_category_tax_rates("CAT-TEST", std::slice::from_ref(&cat_rate_id))
        .unwrap();
    seed_product_with_category(&conn, "TEST-SKU", Some("CAT-TEST"));

    let before = s.resolve_best_tax_rates_for_sku("TEST-SKU").unwrap();
    assert_eq!(
        before.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        vec![cat_rate_id.as_str()],
        "the category level must outrank the store default before any fault is injected"
    );

    // Force a REAL fault in the product's category-id probe.
    //
    // Under the old `.ok().and_then(|v| v)` the failure collapsed to `None`,
    // and `None` is defined here as "this product has no category" -- so
    // resolution SILENTLY FELL THROUGH to level 3 and billed the tenant-default
    // rate (5%) instead of the category's 8%. A wrong tax rate on a sale, with
    // no error raised anywhere. Renaming only the column the probe reads keeps
    // the failure the probe's own rather than a later statement's.
    conn.execute_batch("ALTER TABLE products RENAME COLUMN category_id TO category_id_hidden;")
        .unwrap();

    let err = s
        .resolve_best_tax_rates_for_sku("TEST-SKU")
        .expect_err("a DB failure must not silently bill the tenant-default rate");
    assert!(
        matches!(err, CoreError::Db(_)),
        "the category probe must surface the DB fault, got {err:?}"
    );
}

// ── Multi-terminal: list_sales_by_user ─────────────────────────

#[test]
fn list_sales_by_user_filters_correctly() {
    let conn = fresh();
    let s = store(&conn);

    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // Create 3 sales: 2 for user-alice, 1 for user-bob.
    for (uid, _i) in &[("alice", 0u32), ("alice", 1), ("bob", 2)] {
        let sale = crate::Sale {
            id: uuid::Uuid::now_v7().to_string(),
            status: crate::SaleStatus::Completed,
            total: crate::Money {
                minor_units: 500,
                currency: "USD".parse().unwrap(),
            },
            currency: "USD".parse().unwrap(),
            line_count: 1,
            payment_method: Some("cash".into()),
            tendered_minor: Some(500),
            discount_percent: 0,
            discount_label: None,
            user_id: Some(uid.to_string()),
            created_at: now.clone(),
            updated_at: now.clone(),
            subtotal: crate::Money {
                minor_units: 500,
                currency: "USD".parse().unwrap(),
            },
            tax_total: crate::Money {
                minor_units: 0,
                currency: "USD".parse().unwrap(),
            },
            customer_id: None,
            base_currency: None,
            base_total_minor: None,
            tender_rate_millionths: None,
            tip_minor: 0,
            service_charge_minor: 0,
            lines: vec![],
            version: 1,
        };
        s.create_sale(&sale).unwrap();
    }

    // Filter by alice — should get 2.
    let alice_sales = s.list_sales_by_user("alice").unwrap();
    assert_eq!(alice_sales.len(), 2);
    assert!(
        alice_sales
            .iter()
            .all(|s| s.user_id.as_deref() == Some("alice"))
    );

    // Filter by bob — should get 1.
    let bob_sales = s.list_sales_by_user("bob").unwrap();
    assert_eq!(bob_sales.len(), 1);
    assert_eq!(bob_sales[0].user_id.as_deref(), Some("bob"));

    // Filter by unknown user — should get 0.
    let unknown = s.list_sales_by_user("nobody").unwrap();
    assert_eq!(unknown, []);
}

// ── CRM-06: lifetime spend projection maintained at completion ─
//
// The projection's old owner was the event-bus CrmHistoryHandler
// (subscribed in platform/startup): a read-modify-write with NO
// idempotency guard (event re-delivery double-counted) and NO currency
// validation (foreign-currency sales added raw). It moved into the
// completion transition (base currency, statement-level atomic
// increment, replay-safe via the changed==1 gate) and the subscription
// was removed — both writers at once would double-count every sale.

fn seed_customer_for_spend(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT INTO customers (id, name, notes, created_at, updated_at)
         VALUES (?1, 'Spend Tester', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id],
    )
    .unwrap();
}

fn spend_of(conn: &Connection, id: &str) -> i64 {
    conn.query_row(
        "SELECT total_spent_minor FROM customers WHERE id = ?1",
        params![id],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn finalize_sale_adds_base_currency_total_to_customer_spend() {
    let conn = fresh();
    let s = store(&conn);
    seed_customer_for_spend(&conn, "cust-spend");
    // Multi-currency sale: charged 1,650,000 IDR, base 10,000 USD minor.
    conn.execute(
        "INSERT INTO sales (id, customer_id, total_minor, currency, base_total_minor, base_currency, line_count, status, created_at, updated_at)
         VALUES ('sp-1', 'cust-spend', 1650000, 'IDR', 10000, 'USD', 0, 'pending', '2026-07-10T09:00:00Z', '2026-07-10T09:00:00Z')",
        [],
    )
    .unwrap();
    s.finalize_sale("sp-1").unwrap();
    assert_eq!(
        spend_of(&conn, "cust-spend"),
        10000,
        "spend accrues in BASE currency, not the charged currency"
    );
}

#[test]
fn finalize_replay_does_not_double_count_spend() {
    let conn = fresh();
    let s = store(&conn);
    seed_customer_for_spend(&conn, "cust-spend");
    conn.execute(
        "INSERT INTO sales (id, customer_id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('sp-2', 'cust-spend', 5000, 'USD', 0, 'pending', '2026-07-10T09:00:00Z', '2026-07-10T09:00:00Z')",
        [],
    )
    .unwrap();
    s.finalize_sale("sp-2").unwrap();
    // Replay: the pending→completed CAS matches zero rows, so no accrual.
    s.finalize_sale("sp-2").unwrap();
    assert_eq!(spend_of(&conn, "cust-spend"), 5000);
}

#[test]
fn finalize_sale_without_customer_leaves_spend_untouched() {
    let conn = fresh();
    let s = store(&conn);
    seed_customer_for_spend(&conn, "cust-spend");
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('sp-3', 5000, 'USD', 0, 'pending', '2026-07-10T09:00:00Z', '2026-07-10T09:00:00Z')",
        [],
    )
    .unwrap();
    s.finalize_sale("sp-3").unwrap();
    assert_eq!(spend_of(&conn, "cust-spend"), 0);
}

// ── Checkout promotions (PROMO-3 integration) ──────────────────────

fn checkout_promo(id: &str, promo_type: &str, value_minor: i64) -> crate::Promotion {
    crate::Promotion {
        id: id.into(),
        name: "Checkout Promo".into(),
        description: String::default(),
        promo_type: promo_type.into(),
        value_minor,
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

/// Compute checkout promotions for `sale`, then run the deduction
/// checkout with a single `tender_minor` split — the full backend
/// sequence the scoped command performs (minus tax, which is 0 here).
fn complete_with_promos(
    s: &Store<'_>,
    mut sale: Sale,
    promos: &[crate::Promotion],
    tender_minor: i64,
) -> Result<crate::sale_deduction::CompleteSaleResult, crate::error::CoreError> {
    let ids: Vec<String> = promos.iter().map(|p| p.id.clone()).collect();
    for p in promos {
        s.create_promotion(p).unwrap();
    }
    let apps = s.compute_checkout_promotions(&mut sale, &ids, chrono::Utc::now())?;
    s.complete_sale_deduction_with_locations(
        &sale,
        None,
        &[],
        &tender(tender_minor),
        "cashier-1",
        None,
        &apps,
    )
}

#[test]
fn checkout_promotions_reduce_total_and_persist_applications() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // total 700
    let promos = vec![checkout_promo("cp-1", "percentage", 10)];
    let result = complete_with_promos(&s, sale.clone(), &promos, 630).unwrap();
    assert_eq!(result.status, SaleStatus::Pending);

    let stored_total: i64 = conn
        .query_row(
            "SELECT total_minor FROM sales WHERE id = ?1",
            [&sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_total, 630, "sale row carries the promoted total");

    let (discount, promotion_id): (i64, String) = conn
        .query_row(
            "SELECT discount_minor, promotion_id FROM promotion_applications WHERE sale_id = ?1",
            [&sale.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(promotion_id, "cp-1");
    assert_eq!(discount, 70);

    let paid: i64 = conn
        .query_row(
            "SELECT amount_minor FROM payments WHERE sale_id = ?1",
            [&sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(paid, 630);
}

#[test]
fn checkout_promotions_reject_splits_below_reduced_total() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // 700 - 10% = 630
    let promos = vec![checkout_promo("cp-low", "percentage", 10)];
    let err = complete_with_promos(&s, sale, &promos, 600).unwrap_err();
    assert!(err.to_string().contains("payment"), "got {err:?}");
}

#[test]
fn checkout_bxgy_promotion_makes_third_item_free() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 3, 350); // 1050
    let mut promo = checkout_promo("cp-bxgy", "buy_x_get_y", 100);
    promo.trigger_sku = Some("COFFEE".into());
    promo.reward_sku = Some("COFFEE".into());
    promo.min_qty = Some(2);
    promo.reward_qty = Some(1);
    // Buy 2 get 1 with 3 in cart → 1 free unit = 350 off.
    let result = complete_with_promos(&s, sale.clone(), &[promo], 700).unwrap();
    assert_eq!(result.status, SaleStatus::Pending);

    let stored_total: i64 = conn
        .query_row(
            "SELECT total_minor FROM sales WHERE id = ?1",
            [&sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_total, 700);
}

#[test]
fn checkout_rejects_unknown_promotion() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    let err = s
        .compute_checkout_promotions(&mut sale, &["nope".into()], chrono::Utc::now())
        .unwrap_err();
    assert!(
        matches!(err, crate::error::CoreError::NotFound { entity, .. } if entity == "promotion")
    );
}

#[test]
fn checkout_rejects_duplicate_promotion_ids() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    s.create_promotion(&checkout_promo("cp-dup", "percentage", 10))
        .unwrap();
    let err = s
        .compute_checkout_promotions(
            &mut sale,
            &["cp-dup".into(), "cp-dup".into()],
            chrono::Utc::now(),
        )
        .unwrap_err();
    assert!(err.to_string().contains("already selected"));
}

#[test]
fn checkout_promotions_stack() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // 700 → 630 → 530
    let promos = vec![
        checkout_promo("cp-pct", "percentage", 10),
        checkout_promo("cp-fix", "fixed_amount", 100),
    ];
    complete_with_promos(&s, sale.clone(), &promos, 530).unwrap();

    let stored_total: i64 = conn
        .query_row(
            "SELECT total_minor FROM sales WHERE id = ?1",
            [&sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_total, 530);

    let apps: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM promotion_applications WHERE sale_id = ?1",
            [&sale.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(apps, 2);
}

/// COR-7 safety: the command layer keys splits as `{attempt}:{n}`. If it ever
/// reused one key for every row, a two-tender sale would collide with itself on
/// its own second payment and reject a legitimate sale — strictly worse than
/// the double-charge the guard exists to prevent, because it stops the till
/// trading. This pins that a split tender under one attempt persists both rows.
#[test]
fn complete_sale_deduction_persists_every_split_keyed_to_one_attempt() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    let sale = make_single_line_sale("COFFEE", 2, 350); // total 700
    let splits = vec![
        crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: 400,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: Some("attempt-a:0".into()),
        },
        crate::PaymentSplitArg {
            method: "card".into(),
            amount_minor: 300,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: Some("attempt-a:1".into()),
        },
    ];

    s.complete_sale_deduction(&sale, None, &splits, "cashier-1", None)
        .expect("a split tender must not collide with itself");

    let mut stmt = conn
        .prepare(
            "SELECT idempotency_key, method FROM payments WHERE sale_id = ?1
             ORDER BY idempotency_key",
        )
        .unwrap();
    let rows: Vec<(Option<String>, String)> = stmt
        .query_map(rusqlite::params![sale.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    assert_eq!(
        rows.iter().filter(|(k, _)| k.is_some()).count(),
        2,
        "both splits must persist with their own key, got {rows:?}"
    );
    let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_deref().unwrap()).collect();
    assert_eq!(keys, vec!["attempt-a:0", "attempt-a:1"]);
}

// ── Scoped resolution through the SALE path (tax-separation P1) ────
//
// The money-math seam. `db::tax_tests` already proves the resolver picks the
// right ROW; these prove the right NUMBER reaches the receipt, and — the load
// bearing one — that a tenant whose rows all predate scoping prices
// identically whichever door the caller used.

fn seed_entity_and_locations(conn: &Connection, entity: &str, locations: &[&str]) {
    conn.execute(
        "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name) VALUES (?1, 'default', ?1)",
        rusqlite::params![entity],
    )
    .unwrap();
    for loc in locations {
        conn.execute(
            "INSERT OR IGNORE INTO locations (id, name, legal_entity_id) VALUES (?1, ?1, ?2)",
            rusqlite::params![loc, entity],
        )
        .unwrap();
    }
}

/// Like `seed_tax_rate` but able to express scope, window and inclusivity —
/// `create_tax_rate` predates all three and writes no scope columns.
#[allow(clippy::too_many_arguments)]
fn seed_scoped_rate(
    conn: &Connection,
    id: &str,
    rate_bps: i64,
    is_default: bool,
    is_inclusive: bool,
    legal_entity_id: Option<&str>,
    location_id: Option<&str>,
    effective_from: Option<&str>,
    effective_to: Option<&str>,
) {
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active,
                                legal_entity_id, location_id, effective_from, effective_to)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            id,
            format!("rate {id}"),
            rate_bps,
            is_default,
            is_inclusive,
            legal_entity_id,
            location_id,
            effective_from,
            effective_to
        ],
    )
    .unwrap();
}

fn at(location: &str, as_of: &str) -> crate::TaxSaleScope {
    crate::TaxSaleScope {
        location_id: location.to_string(),
        as_of: as_of.to_string(),
    }
}

#[test]
fn a_legacy_tenant_prices_identically_through_either_door() {
    // THE equivalence proof. One default row, both scope columns NULL — every
    // tenant on the planet today. The scoped door must not move a single
    // minor unit, or this slice has changed money math for existing data.
    let conn = fresh();
    let s = store(&conn);
    seed_entity_and_locations(&conn, "ent-a", &["loc-a", "loc-b"]);
    s.create_tax_rate("VAT 10%", 1000, true, false).unwrap();

    let mut plain = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax(&mut plain, &[], RoundingMode::Truncate)
        .unwrap();
    let mut scoped = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut scoped,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-a", "2026-09-08")),
    )
    .unwrap();

    assert_eq!(plain.tax_total, scoped.tax_total);
    assert_eq!(plain.subtotal, scoped.subtotal);
    assert_eq!(plain.total, scoped.total, "grand total must not drift");
    assert_eq!(
        plain.lines[0].tax_amount, scoped.lines[0].tax_amount,
        "per-line tax must not drift"
    );
    assert_eq!(
        plain.lines[0].tax_rate_id, scoped.lines[0].tax_rate_id,
        "and it must be the same rate, not an equal-valued different one"
    );
    assert_eq!(
        plain.lines[0].tax_breakdown_json,
        scoped.lines[0].tax_breakdown_json
    );
    assert_eq!(scoped.tax_total.minor_units, 70, "sanity: 10% of 700");
}

#[test]
fn a_location_scoped_rate_stops_that_branch_inheriting_the_default() {
    let conn = fresh();
    let s = store(&conn);
    seed_entity_and_locations(&conn, "ent-a", &["loc-a", "loc-b"]);
    s.create_tax_rate("National VAT", 1000, true, false)
        .unwrap();
    seed_scoped_rate(
        &conn,
        "r-jkt",
        1100,
        false,
        false,
        None,
        Some("loc-a"),
        None,
        None,
    );

    let mut here = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut here,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-a", "2026-09-08")),
    )
    .unwrap();
    assert_eq!(here.lines[0].tax_rate_id.as_deref(), Some("r-jkt"));
    assert_eq!(here.tax_total.minor_units, 77, "11% of 700");

    // The neighbouring branch keeps the default answer — the scoped row must
    // not leak across locations through the sale path.
    let mut there = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut there,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-b", "2026-09-08")),
    )
    .unwrap();
    assert_eq!(there.tax_total.minor_units, 70);
    assert_ne!(here.total, there.total, "two branches, two receipts");
}

#[test]
fn the_sale_path_respects_the_exclusive_window_boundary() {
    // Consistent with the exclusive `effective_to` ruling: the successor takes
    // over ON the boundary day, so a sale cannot match both periods.
    let conn = fresh();
    let s = store(&conn);
    seed_entity_and_locations(&conn, "ent-a", &["loc-a"]);
    s.create_tax_rate("National VAT", 1000, true, false)
        .unwrap();
    seed_scoped_rate(
        &conn,
        "r-period",
        1100,
        false,
        false,
        None,
        Some("loc-a"),
        Some("2026-01-01"),
        Some("2027-01-01"),
    );

    let mut before = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut before,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-a", "2026-12-31")),
    )
    .unwrap();
    assert_eq!(before.lines[0].tax_rate_id.as_deref(), Some("r-period"));
    assert_eq!(before.tax_total.minor_units, 77);

    let mut on_boundary = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut on_boundary,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-a", "2027-01-01")),
    )
    .unwrap();
    assert_eq!(
        on_boundary.tax_total.minor_units, 70,
        "the window has closed"
    );
    assert_ne!(
        on_boundary.lines[0].tax_rate_id, before.lines[0].tax_rate_id,
        "the boundary day must flip to the successor"
    );
}

#[test]
fn a_scoped_rate_carries_its_own_inclusive_flag_into_the_money_math() {
    // Per-scope is_inclusive. The tenant default is EXCLUSIVE; the location row
    // is INCLUSIVE at the same bps. If the flag were inherited from the
    // default, both branches would add tax to the total.
    let conn = fresh();
    let s = store(&conn);
    seed_entity_and_locations(&conn, "ent-a", &["loc-a", "loc-b"]);
    s.create_tax_rate("National VAT", 1000, true, false)
        .unwrap();
    seed_scoped_rate(
        &conn,
        "r-inc",
        1000,
        false,
        true,
        None,
        Some("loc-a"),
        None,
        None,
    );

    let mut incl = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut incl,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-a", "2026-09-08")),
    )
    .unwrap();
    let mut excl = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut excl,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-b", "2026-09-08")),
    )
    .unwrap();

    assert!(
        incl.tax_total.minor_units > 0,
        "inclusive tax is still reported"
    );
    assert_eq!(
        incl.total, incl.subtotal,
        "inclusive tax is embedded in the displayed price, never added on top"
    );
    assert_eq!(
        excl.total.minor_units,
        excl.subtotal.minor_units + excl.tax_total.minor_units,
        "exclusive tax is collected on top"
    );
}

#[test]
fn a_product_assigned_rate_scoped_elsewhere_falls_through_to_the_global_row() {
    // An assignment says USE this rate, not "ignore where this rate applies".
    // COFFEE is pinned to a Bali-only rate; priced in Jakarta it must fall
    // through levels 1 and 2 to the tenant-global answer.
    let conn = fresh();
    let s = store(&conn);
    seed_entity_and_locations(&conn, "ent-a", &["loc-jkt", "loc-bali"]);
    s.create_tax_rate("National VAT", 1000, true, false)
        .unwrap();
    seed_scoped_rate(
        &conn,
        "r-bali",
        1500,
        false,
        false,
        None,
        Some("loc-bali"),
        None,
        None,
    );
    seed_product(&conn, "COFFEE", None);
    conn.execute(
        "INSERT INTO product_taxes (product_sku, tax_rate_id) VALUES ('COFFEE', 'r-bali')",
        [],
    )
    .unwrap();

    let mut in_jkt = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut in_jkt,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-jkt", "2026-09-08")),
    )
    .unwrap();
    assert_eq!(
        in_jkt.tax_total.minor_units, 70,
        "Bali's rate must not price Jakarta"
    );

    let mut in_bali = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut in_bali,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-bali", "2026-09-08")),
    )
    .unwrap();
    assert_eq!(in_bali.lines[0].tax_rate_id.as_deref(), Some("r-bali"));
    assert_eq!(in_bali.tax_total.minor_units, 105, "15% of 700");

    // And the unscoped door still sees the assignment — the filter is scoped-only.
    let mut legacy = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax(&mut legacy, &[], RoundingMode::Truncate)
        .unwrap();
    assert_eq!(legacy.lines[0].tax_rate_id.as_deref(), Some("r-bali"));
}

#[test]
fn an_expired_assigned_rate_falls_through_but_a_live_one_does_not() {
    let conn = fresh();
    let s = store(&conn);
    seed_entity_and_locations(&conn, "ent-a", &["loc-a"]);
    s.create_tax_rate("National VAT", 1000, true, false)
        .unwrap();
    seed_scoped_rate(
        &conn,
        "r-dead",
        1500,
        false,
        false,
        None,
        None,
        Some("2020-01-01"),
        Some("2021-01-01"),
    );
    seed_product(&conn, "COFFEE", None);
    conn.execute(
        "INSERT INTO product_taxes (product_sku, tax_rate_id) VALUES ('COFFEE', 'r-dead')",
        [],
    )
    .unwrap();

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax_for_location(
        &mut sale,
        &[],
        RoundingMode::Truncate,
        Some(&at("loc-a", "2026-09-08")),
    )
    .unwrap();
    assert_eq!(
        sale.tax_total.minor_units, 70,
        "a closed period prices nothing"
    );
}

#[test]
fn a_malformed_business_date_errors_rather_than_priceing() {
    // Same rule as the resolver: a bad date is the caller's bug. Falling back
    // to "no scoped rate applies" would look like a configuration answer and
    // silently bill the tenant-global rate.
    let conn = fresh();
    let s = store(&conn);
    seed_entity_and_locations(&conn, "ent-a", &["loc-a"]);
    s.create_tax_rate("National VAT", 1000, true, false)
        .unwrap();

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    let err = s
        .compute_sale_tax_for_location(
            &mut sale,
            &[],
            RoundingMode::Truncate,
            Some(&at("loc-a", "2026-9-8")),
        )
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "as_of"),
        "expected the same as_of validation error the resolver raises, got {err:?}"
    );
}
// E1-2: a statutory directive outranks the caller's preference mode, per
// rate, in both compute loops.
#[test]
fn statutory_truncate_outranks_the_half_up_preference_in_the_sale() {
    let conn = fresh();
    let s = store(&conn);
    let rate = seed_tax_rate(&conn, "Statutory 10%", 1000, true, false);
    conn.execute(
        "UPDATE tax_rates SET rounding_mode = 'truncate' WHERE id = ?1",
        [&rate],
    )
    .unwrap();
    seed_product_with_category(&conn, "COFFEE", None);
    s.set_product_tax_rates("COFFEE", std::slice::from_ref(&rate))
        .unwrap();

    // 3335 * 1000 / 10000 = 333.5: HalfUp gives 334, truncate gives 333.
    let mut sale = make_single_line_sale("COFFEE", 1, 3335);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(
        sale.lines[0].tax_amount.minor_units, 333,
        "the row's statutory truncate must outrank the HalfUp preference"
    );

    // The freeze-at-write stamp records WHAT rounded and WHY.
    let breakdown: Vec<serde_json::Value> =
        serde_json::from_str(sale.lines[0].tax_breakdown_json.as_deref().unwrap()).unwrap();
    assert_eq!(breakdown[0]["rounding"], "truncate");
    assert_eq!(breakdown[0]["rounding_source"], "statutory");
}

#[test]
fn statutory_truncate_outranks_the_preference_in_the_cart_preview() {
    let conn = fresh();
    let s = store(&conn);
    let rate = seed_tax_rate(&conn, "Statutory 10%", 1000, true, false);
    conn.execute(
        "UPDATE tax_rates SET rounding_mode = 'truncate' WHERE id = ?1",
        [&rate],
    )
    .unwrap();
    seed_product_with_category(&conn, "COFFEE", None);
    s.set_product_tax_rates("COFFEE", std::slice::from_ref(&rate))
        .unwrap();

    // The preview and the receipt must round the same way, or they disagree
    // about what the customer owes (the scope-preview contract, extended to
    // rounding).
    let lines = vec![CartLineTaxInput {
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: 3335,
    }];
    let r = s
        .compute_cart_tax(&lines, usd(), RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(r.tax_minor, 333);
}

#[test]
fn empty_directive_keeps_the_pre_e1_output_and_stamps_preference() {
    let conn = fresh();
    let s = store(&conn);
    let rate = seed_tax_rate(&conn, "VAT 10%", 1000, true, false);
    seed_product_with_category(&conn, "COFFEE", None);
    s.set_product_tax_rates("COFFEE", std::slice::from_ref(&rate))
        .unwrap();

    // 3335 * 1000 / 10000 = 333.5 → HalfUp 334: the same answer the pre-E1
    // code produced for this shape (the zero-behavior-change invariant; the
    // whole pre-E1 suite runs unmodified with '' rows).
    let mut sale = make_single_line_sale("COFFEE", 1, 3335);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale.lines[0].tax_amount.minor_units, 334);

    // New sales always carry the stamp; pre-E1 rows carry neither key and
    // read as preference (the only mode that existed) — documented in the
    // sales_tax module doc.
    let breakdown: Vec<serde_json::Value> =
        serde_json::from_str(sale.lines[0].tax_breakdown_json.as_deref().unwrap()).unwrap();
    assert_eq!(breakdown[0]["rounding"], "half_up");
    assert_eq!(breakdown[0]["rounding_source"], "preference");
}

// D89-1 Option B (D90 rulings): the plugin owns the amount/rate, but the
// WINNING rate's statutory directive governs how that amount is rounded.
// 3335 x 1000bps = 333.5: the truncate directive applies => 333 statutory,
// NOT the 334 the HalfUp preference would have produced — the money change
// on directive-carrying override lines is BY DESIGN.
#[test]
fn lua_override_applies_the_winning_statutory_directive() {
    let conn = fresh();
    let s = store(&conn);
    let rate = seed_tax_rate(&conn, "Statutory 10%", 1000, true, false);
    conn.execute(
        "UPDATE tax_rates SET rounding_mode = 'truncate' WHERE id = ?1",
        [&rate],
    )
    .unwrap();
    seed_product_with_category(&conn, "COFFEE", None);
    s.set_product_tax_rates("COFFEE", std::slice::from_ref(&rate))
        .unwrap();

    let mut sale = make_single_line_sale("COFFEE", 1, 3335);
    s.compute_sale_tax(
        &mut sale,
        &[("COFFEE".into(), 1000, false)],
        RoundingMode::HalfUp,
    )
    .unwrap();
    assert_eq!(
        sale.lines[0].tax_amount.minor_units, 333,
        "the FIRST-ROW directive (truncate) rounds the override amount"
    );
    let breakdown: Vec<serde_json::Value> =
        serde_json::from_str(sale.lines[0].tax_breakdown_json.as_deref().unwrap()).unwrap();
    assert_eq!(breakdown[0]["rounding"], "truncate");
    assert_eq!(breakdown[0]["rounding_source"], "statutory");
    assert_eq!(
        breakdown[0]["rate_source"], "lua_override",
        "the override provenance rides the same breakdown entry"
    );
}

// Option B fallback: with NO rates resolved (no product/category/default
// rows), there is no winning directive — the preference applies and stamps.
#[test]
fn lua_override_with_no_resolved_rates_falls_back_to_preference() {
    let conn = fresh();
    let s = store(&conn);
    // No tax rates seeded at all: the resolver returns an empty chain.
    seed_product_with_category(&conn, "WATER", None);

    let mut sale = make_single_line_sale("WATER", 1, 3335);
    s.compute_sale_tax(
        &mut sale,
        &[("WATER".into(), 1000, false)],
        RoundingMode::HalfUp,
    )
    .unwrap();
    assert_eq!(
        sale.lines[0].tax_amount.minor_units, 334,
        "no winning rate => the preference rounds the override amount"
    );
    let breakdown: Vec<serde_json::Value> =
        serde_json::from_str(sale.lines[0].tax_breakdown_json.as_deref().unwrap()).unwrap();
    assert_eq!(breakdown[0]["rounding"], "half_up");
    assert_eq!(breakdown[0]["rounding_source"], "preference");
    assert_eq!(breakdown[0]["rate_source"], "lua_override");
}

#[test]
fn test_complete_sale_deduction_fails_when_subscription_read_only() {
    let conn = fresh();
    let s = store(&conn);

    // Update the seeded bootstrap subscription to Plus, expiring 30 days ago (past the 14-day offline grace period).
    let past_expiry = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    conn.execute(
        "UPDATE tenant_subscription SET
            tier_key = 'plus', status = 'active', expires_at = ?1
         WHERE tenant_id = 'default'",
        rusqlite::params![past_expiry],
    )
    .unwrap();

    seed_product_with_stock(&conn, "COFFEE", 10);
    let sale = make_single_line_sale("COFFEE", 2, 350);

    let err = s
        .complete_sale_deduction(&sale, None, &tender(700), "cashier-1", None)
        .unwrap_err();

    assert!(
        matches!(err, CoreError::SubscriptionReadOnly(_)),
        "expected SubscriptionReadOnly error, got: {err:?}"
    );

    // Verify no sale row was persisted.
    let sale_exists: bool = conn
        .query_row(
            "SELECT 1 FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |_| Ok(true),
        )
        .unwrap_or(false);
    assert!(
        !sale_exists,
        "sale row must not exist when POS is read-only"
    );
}

#[test]
fn test_complete_sale_with_resolved_shortfalls_fails_when_subscription_read_only() {
    let conn = fresh();
    let s = store(&conn);

    let past_expiry = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    conn.execute(
        "UPDATE tenant_subscription SET
            tier_key = 'plus', status = 'active', expires_at = ?1
         WHERE tenant_id = 'default'",
        rusqlite::params![past_expiry],
    )
    .unwrap();

    setup_locations_with_stock(
        &conn,
        "COFFEE",
        crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
        10,
        "loc-wh",
        20,
    );

    let sale = make_single_line_sale("COFFEE", 3, 350);
    let resolution = crate::sale_deduction::ResolvedShortfall {
        sku: "COFFEE".into(),
        allocations: vec![crate::sale_deduction::LocationAllocation {
            location_id: crate::inventory::LocationId::from("loc-wh"),
            qty: 3,
        }],
    };

    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(1050),
            "cashier-1",
            None,
            &[resolution],
            &[],
        )
        .unwrap_err();

    assert!(
        matches!(err, CoreError::SubscriptionReadOnly(_)),
        "expected SubscriptionReadOnly error, got: {err:?}"
    );

    let sale_exists: bool = conn
        .query_row(
            "SELECT 1 FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |_| Ok(true),
        )
        .unwrap_or(false);
    assert!(
        !sale_exists,
        "sale row must not exist when POS is read-only"
    );
}

// ── C2: a Lua tax override's rate_bps is bounded (TAX-04) ──────────

#[test]
fn compute_tax_lua_override_at_max_bps_is_accepted() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_category(&conn, "COFFEE", None);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    s.compute_sale_tax(
        &mut sale,
        &[("COFFEE".into(), MAX_TAX_RATE_BPS, false)],
        RoundingMode::Truncate,
    )
    .unwrap();

    let json = sale.lines[0].tax_breakdown_json.as_deref().unwrap();
    let breakdown: Vec<serde_json::Value> = serde_json::from_str(json).unwrap();
    assert_eq!(
        breakdown[0]["rate_bps"], MAX_TAX_RATE_BPS,
        "the bound is inclusive: the largest legitimate rate must still be honoured"
    );
}

#[test]
fn compute_tax_lua_override_above_max_bps_is_rejected() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_category(&conn, "COFFEE", None);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    let err = s
        .compute_sale_tax(
            &mut sale,
            &[("COFFEE".into(), MAX_TAX_RATE_BPS + 1, false)],
            RoundingMode::Truncate,
        )
        .expect_err("an override above the bound must be refused, never applied");

    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "rate_bps"),
        "the refusal must name the offending field, got: {err:?}"
    );
    assert!(
        sale.lines[0].tax_breakdown_json.is_none(),
        "a refused override must leave no breakdown behind"
    );
}

#[test]
fn compute_tax_lua_override_negative_bps_is_rejected() {
    // The defect this closes: an unbounded negative rate NEGATES the line's
    // tax and reduces the collectible total. Reject, never clamp — the plugin
    // owns the amount (D89-1 Option B), so substituting a different rate would
    // charge a tax the rule never asked for.
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_category(&conn, "COFFEE", None);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    let err = s
        .compute_sale_tax(
            &mut sale,
            &[("COFFEE".into(), -1000, false)],
            RoundingMode::Truncate,
        )
        .expect_err("a negative override must be refused, never applied");

    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "rate_bps"),
        "the refusal must name the offending field, got: {err:?}"
    );
}

#[test]
fn compute_tax_lua_override_bounded_for_absent_skus_too() {
    // The bound is on the LIST, not on the lines that happen to be in the
    // sale: a rule that returns an out-of-range rate for a SKU this basket
    // does not carry is still a rule asking for an illegitimate rate, and
    // silently dropping it would let the same rule apply later unchecked.
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_category(&conn, "COFFEE", None);

    let mut sale = make_single_line_sale("COFFEE", 2, 350);
    let err = s
        .compute_sale_tax(
            &mut sale,
            &[("NOT-IN-THIS-CART".into(), -1, false)],
            RoundingMode::Truncate,
        )
        .expect_err("an out-of-range override for an absent SKU must still be refused");

    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "rate_bps"),
        "the refusal must name the offending field, got: {err:?}"
    );
}

#[test]
fn compute_tax_lua_override_zero_bps_is_accepted_as_a_zero_rated_line() {
    // 0 bps is a legitimate basis-point rate (a zero-rated / exempt line), not
    // an out-of-range value: the example rule scripts/examples/tax_overrides.lua
    // ships it for essential groceries. Only the RANGE is enforced.
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);
    seed_product_with_category(&conn, "MILK", None);

    let mut sale = make_single_line_sale("MILK", 2, 350);
    s.compute_sale_tax(
        &mut sale,
        &[("MILK".into(), 0, false)],
        RoundingMode::Truncate,
    )
    .unwrap();

    assert_eq!(
        sale.tax_total.minor_units, 0,
        "the override wins over the DB rate, and 0 is a legitimate rate"
    );
    let json = sale.lines[0].tax_breakdown_json.as_deref().unwrap();
    let breakdown: Vec<serde_json::Value> = serde_json::from_str(json).unwrap();
    assert_eq!(breakdown[0]["rate_bps"], 0);
}
/// MSL-18: the module's stated invariant is "voids write audit entries" — and
/// `void_pending_sale` writes none.
///
/// Its sibling `void_sale` records `sale.void` with the reason, the user and the
/// total. `void_pending_sale` reverses every stock deduction the sale made and
/// flips the row to `voided`, and it is reachable from the register UI
/// (`ui/src/api/sales.ts:395`, behind `SALES_PROCESS`). Nothing about the
/// difference in difficulty justifies the difference in traceability: an operator
/// asking who voided this sale gets an answer for a completed sale and silence
/// for a pending one.
#[test]
fn void_pending_sale_writes_an_audit_entry() {
    let conn = fresh();
    let s = store(&conn);

    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) VALUES ('prod-aud', 'AUD-1', 'Audited', 5000, 'IDR', 'retail')",
        [],
    )
    .unwrap();
    let default_loc = crate::location_resolver::get_default_location_id();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) VALUES ('prod-aud', ?1, 10)",
        rusqlite::params![default_loc.as_str()],
    )
    .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("AUD-1"), 3, price(5000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.complete_sale_deduction(&sale, None, &tender(15000), "staff-1", None)
        .unwrap();

    s.void_pending_sale(&sale.id).unwrap();

    let logged: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'sale.void' AND target_id = ?1",
            rusqlite::params![&sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        logged, 1,
        "voiding a pending sale reverses stock and flips the row; it must leave a trace, exactly as void_sale does",
    );
}

#[test]
fn a_db_failure_in_lookup_sale_by_receipt_barcode_surfaces_the_error() {
    let conn = fresh();
    let s = store(&conn);

    seed_product_with_category(&conn, "ITEM-1", None);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("ITEM-1"), 1, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.save_receipt_barcode(&sale.id, "BC-123").unwrap();

    // Verify healthy path
    let found = s.lookup_sale_by_receipt_barcode("BC-123").unwrap();
    assert_eq!(found.unwrap().id, sale.id);

    // Fault the query by renaming the column
    conn.execute_batch("ALTER TABLE receipt_barcodes RENAME COLUMN barcode TO barcode_hidden;")
        .unwrap();

    let err = s
        .lookup_sale_by_receipt_barcode("BC-123")
        .expect_err("a DB failure must not silently return Ok(None)");
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected CoreError::Db, got {err:?}"
    );
}

#[test]
fn void_pending_sale_propagates_db_error_when_reading_sale_total() {
    let conn = fresh();
    let s = store(&conn);

    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) VALUES ('prod-vps', 'VPS-1', 'VPS', 5000, 'IDR', 'retail')",
        [],
    )
    .unwrap();
    let default_loc = crate::location_resolver::get_default_location_id();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) VALUES ('prod-vps', ?1, 10)",
        rusqlite::params![default_loc.as_str()],
    )
    .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("VPS-1"), 2, price(5000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.complete_sale_deduction(&sale, None, &tender(10000), "staff-1", None)
        .unwrap();

    // Corrupt total_minor column data with a blob so reading i64 fails
    conn.execute(
        "UPDATE sales SET total_minor = X'FFFF' WHERE id = ?1",
        rusqlite::params![&sale.id],
    )
    .unwrap();

    let err = s.void_pending_sale(&sale.id).expect_err(
        "a database error reading total_minor must not be swallowed into null audit details",
    );
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected CoreError::Db, got {err:?}"
    );
}

#[test]
fn complete_sale_deduction_propagates_db_error_when_resolving_shortfall_alternatives() {
    let conn = fresh();
    let s = store(&conn);

    conn.execute_batch(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES
            ('loc-pri-f', 'Primary', 'store'),
            ('loc-sec-f', 'Secondary', 'warehouse');
         INSERT OR IGNORE INTO locations (id, name, is_primary) VALUES ('store-f', 'Test Store', 0);
         INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name)
            VALUES ('ws-multi-fault',
                (SELECT key FROM workspace_types LIMIT 1),
                'store-f', 'Multi-Fault');
         INSERT OR IGNORE INTO workspace_inventory_locations (id, instance_id, location_id, is_primary, sort_order)
            VALUES ('wsl-pri-f', 'ws-multi-fault', 'loc-pri-f', 1, 0),
                   ('wsl-sec-f', 'ws-multi-fault', 'loc-sec-f', 0, 1);",
    )
    .unwrap();
    let product_id = seed_product_with_stock(&conn, "COFFEE-F", 0);
    conn.execute(
        "INSERT OR REPLACE INTO stock_summary (item_id, location_id, qty) VALUES (?1, 'loc-sec-f', 5)",
        rusqlite::params![product_id],
    )
    .unwrap();

    let sale = make_single_line_sale("COFFEE-F", 2, 350);

    // Fault the query used by resolve_location_chain_for_sku
    conn.execute_batch(
        "ALTER TABLE workspace_inventory_locations RENAME COLUMN location_id TO location_id_faulted;",
    )
    .unwrap();

    let err = s
        .complete_sale_deduction(&sale, Some("ws-multi-fault"), &[], "cashier-1", None)
        .expect_err("database error in alternative location resolution must not be swallowed");
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected CoreError::Db, got {err:?}"
    );
}

#[test]
fn complete_sale_with_resolved_shortfalls_propagates_db_error_when_checking_stock_summary() {
    let conn = fresh();
    let s = store(&conn);
    let loc_a = "loc-a";
    setup_locations_with_stock(&conn, "COFFEE", loc_a, 5, "loc-b", 10);

    let sale = make_single_line_sale("COFFEE", 5, 350);
    let resolution = crate::sale_deduction::ResolvedShortfall {
        sku: "COFFEE".into(),
        allocations: vec![crate::sale_deduction::LocationAllocation {
            location_id: crate::inventory::LocationId::from(loc_a),
            qty: 5,
        }],
    };

    // Corrupt the stock_summary qty column with a blob to trip FromSqlConversionFailure
    conn.execute(
        "UPDATE stock_summary SET qty = X'FFFF' WHERE location_id = ?1",
        rusqlite::params![loc_a],
    )
    .unwrap();

    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(1750),
            "cashier-1",
            None,
            &[resolution],
            &[],
        )
        .expect_err(
            "database error reading stock_summary must propagate, not report insufficient stock",
        );
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected CoreError::Db, got {err:?}"
    );
}

// ── Payment-rail re-validation at checkout (plan safety rule 2) ─────
//
// `payment-methods-plan.md` safety rule 2: "the backend checkout command
// re-validates against the effective config -- never trust the UI". These two
// cases are the pair that matters: a configured site REFUSES a tender it does
// not offer, and an unconfigured site still completes the sale, because
// "unconfigured" is not "disabled" and a new store must be able to trade.

#[test]
fn checkout_refuses_a_tender_the_site_does_not_offer() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);

    // A market with one rail, and a site that does not list `cash`.
    s.conn
        .execute(
            "INSERT INTO legal_entities (id, tenant_id, name, legal_name, registration_number, \
             tax_id, status, country_code, locale, timezone, currency, created_at, updated_at) \
             VALUES ('ent-1', 'default', 'ent-1', '', '', '', 'active', 'ID', '', '', '', \
             '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    // The checkout resolves its site from `get_default_location_id()`, which is the
    // FROZEN canonical UUID -- not "whichever locations row exists". Seeding that
    // exact row is what makes this test grade the enforcement rather than a
    // location the checkout never asks about.
    s.conn
        .execute(
            "INSERT INTO locations (id, name, tenant_id, legal_entity_id) \
             VALUES (?1, 'Site', 'default', 'ent-1')",
            rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
        )
        .unwrap();
    s.replace_local_payment_methods(
        "legal_entity",
        "ent-1",
        &[crate::db::payment_methods::NewPaymentRail {
            rail_code: "qris".into(),
            label: "QRIS".into(),
            is_enabled: true,
            parameters: "{}".into(),
        }],
        "2026-09-01T00:00:00.000Z",
    )
    .unwrap();

    let sale = make_single_line_sale("COFFEE", 1, 350);
    let err = s
        .complete_sale_deduction_with_locations(&sale, None, &[], &tender(350), "u", None, &[])
        .expect_err("cash is not on this site's rail surface");
    match err {
        crate::error::CoreError::Validation { field, message } => {
            assert_eq!(field, "payment_method");
            assert!(
                message.contains("cash"),
                "names the refused rail: {message}"
            );
        }
        other => panic!("expected a validation refusal, got {other:?}"),
    }
}

#[test]
fn an_unconfigured_site_still_completes_a_cash_sale() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);
    // No legal entity link, no rail rows anywhere: the floor case.
    let sale = make_single_line_sale("COFFEE", 1, 350);
    let result = s
        .complete_sale_deduction_with_locations(&sale, None, &[], &tender(350), "u", None, &[])
        .expect("an unconfigured store must still be able to sell");
    assert_eq!(result.status, SaleStatus::Pending);
}

// ── tier gating at checkout (plan safety rule 4) ─────────────────────

#[test]
fn checkout_allows_dynamic_qris_on_a_free_tier() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);
    // A site that DOES offer qris, so the rail surface cannot refuse it either.
    s.conn
        .execute(
            "INSERT INTO legal_entities (id, tenant_id, name, legal_name, registration_number, \
             tax_id, status, country_code, locale, timezone, currency, created_at, updated_at) \
             VALUES ('ent-1', 'default', 'ent-1', '', '', '', 'active', 'ID', '', '', '', \
             '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    s.conn
        .execute(
            "INSERT INTO locations (id, name, tenant_id, legal_entity_id) \
             VALUES (?1, 'Site', 'default', 'ent-1')",
            rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
        )
        .unwrap();
    s.replace_local_payment_methods(
        "legal_entity",
        "ent-1",
        &[crate::db::payment_methods::NewPaymentRail {
            rail_code: "qris".into(),
            label: "QRIS".into(),
            is_enabled: true,
            parameters: "{}".into(),
        }],
        "2026-09-01T00:00:00.000Z",
    )
    .unwrap();

    let sale = make_single_line_sale("COFFEE", 1, 350);
    let free = crate::subscription::SubscriptionTier::Free;
    // Tender QRIS itself, which the site DOES offer. Dynamic QRIS is included
    // on Free (owner ruling 2026-09-29), so rule 4 must not refuse it.
    let qris_tender = vec![crate::PaymentSplitArg {
        method: "qris".into(),
        amount_minor: 350,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }];
    s.complete_sale_deduction_with_locations_and_tier(
        &sale,
        None,
        &[],
        &qris_tender,
        "u",
        None,
        &[],
        Some(&free),
    )
    .expect("Free includes dynamic QRIS");
    // The control: the same sale on Plus also completes, so the Free result
    // above is the entitlement ruling and not a checkout that accepts anything.
    let plus = crate::subscription::SubscriptionTier::Plus;
    let sale2 = make_single_line_sale("COFFEE", 1, 350);
    s.complete_sale_deduction_with_locations_and_tier(
        &sale2,
        None,
        &[],
        &qris_tender,
        "u",
        None,
        &[],
        Some(&plus),
    )
    .expect("Plus includes dynamic QRIS");
}

#[test]
fn a_free_tier_store_with_no_rail_surface_still_sells_cash() {
    // Rule 4 must not combine with rule 2's "unconfigured" case into a store that
    // cannot trade at all: no surface + Free tier + cash must complete.
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "COFFEE", 10);
    let sale = make_single_line_sale("COFFEE", 1, 350);
    let free = crate::subscription::SubscriptionTier::Free;
    let result = s
        .complete_sale_deduction_with_locations_and_tier(
            &sale,
            None,
            &[],
            &tender(350),
            "u",
            None,
            &[],
            Some(&free),
        )
        .expect("a Free store with no rails configured must still take cash");
    assert_eq!(result.status, SaleStatus::Pending);
}

/// RED: when the BOM ingredient-cost read fails, the sale line must not be
/// written with a NULL cost snapshot. `SUM` over an aggregate always returns
/// one row, so the `.unwrap_or(0)` that used to sit here turned any failure
/// into "this dish costs nothing": the line is then inserted with
/// `cost_minor = NULL`, COGS reads zero, and the reported profit for that
/// sale is permanently inflated.
#[test]
fn insert_sale_line_fails_closed_when_the_bom_cost_read_is_unreadable() {
    let conn = fresh();
    // The parent cost is unset (0 normalizes to NULL), so the BOM branch is
    // the one that runs; the ingredient carries the real cost in production.
    seed_bom_composite(&conn, "BOM-COST-FAIL", "BOM-ING-FAIL", 10, 2);
    let sale = make_single_line_sale("BOM-COST-FAIL", 1, 1000);
    let line = sale.lines.into_iter().next().expect("one line");
    // The parent sale row exists, so the only thing that can fail below is
    // the BOM cost read itself -- not a foreign key on the line insert.
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status) \
         VALUES (?1, 1000, 'USD', 1, 'pending')",
        rusqlite::params![line.sale_id],
    )
    .unwrap();

    conn.execute_batch("ALTER TABLE product_recipes RENAME TO product_recipes_hidden;")
        .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let err = insert_sale_line(&tx, &line, &line.sale_id, "default")
        .expect_err("unreadable recipe must fail the line, not snapshot a zero cost");
    assert!(
        err.to_string().contains("product_recipes"),
        "the error must name the unreadable table, got: {err}"
    );
}

// ── COR-26R: the shortfall retry must allocate like the first pass ─────
//
// A cart whose stock is split across the topology route opens the Stock
// Shortfall dialog for one line; every OTHER line has to be deducted from the
// SAME route the first pass used. Before the fix every unresolved line was
// written to the primary location alone, so the retry refused with
// InsufficientStockAtLocation a cart the first pass had accepted.

#[test]
fn complete_sale_with_resolved_shortfalls_and_locations_spreads_unresolved_lines_across_the_route()
{
    use crate::inventory::{CANONICAL_DEFAULT_LOCATION_UUID, LocationId};
    let conn = fresh();
    let s = store(&conn);
    setup_locations_with_stock(
        &conn,
        "BAGEL",
        CANONICAL_DEFAULT_LOCATION_UUID,
        3,
        "loc-wh",
        5,
    );

    let sale = make_single_line_sale("BAGEL", 6, 450);
    let route = vec![
        LocationId::from(CANONICAL_DEFAULT_LOCATION_UUID),
        LocationId::from("loc-wh"),
    ];
    let result = s
        .complete_sale_with_resolved_shortfalls_in_locations(
            &sale,
            None,
            &tender(2700),
            "cashier-1",
            None,
            &[],
            &[],
            &route,
        )
        .expect("the route covers the line, so the retry must settle");
    assert_eq!(result.status, SaleStatus::Completed);

    let stock_at = |loc: &str| -> i64 {
        conn.query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = (SELECT id FROM products WHERE sku = ?2) AND location_id = ?1",
            rusqlite::params![loc, "BAGEL"],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        stock_at(CANONICAL_DEFAULT_LOCATION_UUID),
        0,
        "3 of 6 came from the route head"
    );
    assert_eq!(
        stock_at("loc-wh"),
        2,
        "the other 3 came from the second route location"
    );

    let deduction_locations: String = conn
        .query_row(
            "SELECT deduction_locations FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |row| row.get(0),
        )
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&deduction_locations).unwrap();
    let entries = parsed["lines"][0]["deductions"].as_array().unwrap();
    assert_eq!(
        entries.len(),
        2,
        "provenance must name both locations: {deduction_locations}"
    );
}

#[test]
fn complete_sale_with_resolved_shortfalls_and_locations_spreads_a_kitchen_shortfall() {
    use crate::inventory::{CANONICAL_DEFAULT_LOCATION_UUID, LocationId};
    let conn = fresh();
    let s = store(&conn);
    let (_, bun_id) = seed_bom_composite(&conn, "BURGER-RT", "BUN-RT", 2, 3);
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, ?1, ?2)",
        rusqlite::params!["loc-wh", "warehouse"],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 10)",
        rusqlite::params![bun_id, "loc-wh"],
    )
    .unwrap();

    // 3 burgers x 3 buns = 9 required; the route head holds 2 and the
    // warehouse 10, so the first pass split it 2 + 7. The retry must match.
    let sale = make_single_line_sale("BURGER-RT", 3, 1000);
    let route = vec![
        LocationId::from(CANONICAL_DEFAULT_LOCATION_UUID),
        LocationId::from("loc-wh"),
    ];
    let result = s
        .complete_sale_with_resolved_shortfalls_in_locations(
            &sale,
            None,
            &tender(3000),
            "cashier-1",
            None,
            &[],
            &[],
            &route,
        )
        .expect("the ingredients are coverable across the route");
    assert_eq!(result.status, SaleStatus::Completed);
    assert!(
        result.stock_warnings.is_empty(),
        "the route covered the requirement: {:?}",
        result.stock_warnings
    );

    let stock_at = |loc: &str| -> i64 {
        conn.query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![bun_id, loc],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        stock_at(CANONICAL_DEFAULT_LOCATION_UUID),
        0,
        "2 of 9 came from the route head"
    );
    assert_eq!(
        stock_at("loc-wh"),
        3,
        "the other 7 came from the second route location"
    );
}

#[test]
fn complete_sale_with_resolved_shortfalls_in_locations_still_refuses_when_the_route_cannot_cover() {
    use crate::inventory::{CANONICAL_DEFAULT_LOCATION_UUID, LocationId};
    let conn = fresh();
    let s = store(&conn);
    setup_locations_with_stock(
        &conn,
        "BAGEL",
        CANONICAL_DEFAULT_LOCATION_UUID,
        2,
        "loc-other",
        0,
    );
    let sale = make_single_line_sale("BAGEL", 6, 450);
    let route = vec![LocationId::from(CANONICAL_DEFAULT_LOCATION_UUID)];
    let err = s
        .complete_sale_with_resolved_shortfalls_in_locations(
            &sale,
            None,
            &tender(2700),
            "cashier-1",
            None,
            &[],
            &[],
            &route,
        )
        .expect_err("a route that cannot cover the line must refuse, not overdraw");
    match err {
        CoreError::InsufficientStockAtLocation {
            sku, available_qty, ..
        } => {
            assert_eq!(sku, "BAGEL");
            assert_eq!(available_qty, 2);
        }
        other => panic!("expected InsufficientStockAtLocation, got {other:?}"),
    }
    let sales: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        sales, 0,
        "the refused retry must roll the whole transaction back"
    );
}

/// `held_carts` stores the header a waiter quotes and the till reads, and it has no
/// CHECK on any of its money/quantity columns (`20260813_init.sql:159-165`). Every
/// value came straight off the IPC payload: the bridge forwards `args.total_minor`,
/// `args.item_count` and `&args.currency` unchanged
/// (`crates/kasirmu-bridge/src/pos/hold_orders.rs:150-157`), and the bridge's own
/// refund comment says as much ("`hold_cart` … still trust caller money").
///
/// A parked order is a real queue entry — the retail screen lists it with its total
/// — so a negative total or an unparseable currency becomes a wrong figure the shop
/// acts on, not an inert row. (A negative line total would be refused at checkout,
/// but this row is the promise, not the sale.)
#[test]
fn hold_cart_refuses_a_negative_header_or_a_bad_currency() {
    let conn = crate::migrations::fresh_db();
    let s = crate::db::Store::new(&conn);

    let err = s
        .hold_cart("Parked", "[]", 1, -500, "USD", "hold", None, None)
        .expect_err("a negative held total must be refused");
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "total_minor"),
        other => panic!("total: expected Validation{{field: total_minor}}, got {other:?}"),
    }

    let err = s
        .hold_cart("Parked", "[]", -2, 500, "USD", "hold", None, None)
        .expect_err("a negative item count must be refused");
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "item_count"),
        other => panic!("count: expected Validation{{field: item_count}}, got {other:?}"),
    }

    let err = s
        .hold_cart("Parked", "[]", 1, 500, "not-a-currency", "hold", None, None)
        .expect_err("an unparseable currency must be refused");
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "currency"),
        other => panic!("currency: expected Validation{{field: currency}}, got {other:?}"),
    }

    // Nothing landed: a refused hold must not leave a row in the queue.
    assert!(s.list_held_carts().unwrap().is_empty());

    // The happy path still works, and a free-form bill_type stays legal — the
    // retail/restaurant screens park orders as "takeaway"/"dine_in" today.
    s.hold_cart("Parked", "[]", 1, 500, "USD", "dine_in", None, None)
        .expect("a well-formed hold is accepted");
    assert_eq!(s.list_held_carts().unwrap().len(), 1);
}

/// PROMO-DISCOUNTS-TIP-AND-SERVICE-01: `compute_sale_tax_for_location` adds tip and
/// service to `sale.total` BEFORE `compute_checkout_promotions` runs, and the engine
/// reads `sale.total` as its base (`foundation/src/promotion_engine.rs:90,143,251`). So a "10% off"
/// promotion discounted the tip the customer chose — the staff were shorted by the
/// same percentage — and `min_order_minor` could be met by a total inflated by tip.
/// A tip is not merchandise: promotions must price the goods only.
#[test]
fn promotions_do_not_discount_the_tip_or_the_service_charge() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_stock(&conn, "TIP-SKU", 10);

    let mut sale = make_single_line_sale("TIP-SKU", 1, 1000);
    // The checkout order: `compute_sale_tax_for_location` has already added the tip
    // to `sale.total` by the time promotions run.
    sale.tip_minor = 500;
    sale.total = crate::foundation::Money {
        minor_units: 1500,
        currency: sale.total.currency,
    };
    let promos = vec![checkout_promo("cp-tip", "percentage", 10)];
    for p in &promos {
        s.create_promotion(p).unwrap();
    }
    let apps = s
        .compute_checkout_promotions(&mut sale, &["cp-tip".into()], chrono::Utc::now())
        .unwrap();

    assert_eq!(
        apps[0].discount_minor, 100,
        "10% of the 1000 goods total, not of the 1500 including the tip"
    );
    assert_eq!(
        sale.total.minor_units, 1400,
        "the customer pays 1000 - 100 + the 500 tip"
    );
}

/// REAP-CREDITS-A-REFUNDED-PENDING-SALE-01: a pending sale is refundable (it
/// reached checkout, stock left the shelf) and stays 'pending' until
/// `finalize_sale`. The 30-minute stale reaper then voids it and credits back
/// the FULL `deduction_locations` — including the units the refund already
/// credited — so the shelf ends up with units that never existed.
#[test]
fn the_reaper_does_not_credit_a_pending_sale_that_was_refunded() {
    let conn = fresh();
    let s = store(&conn);

    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-refund-reap', 'RR-1', 'Refund Reap', 1000, 'IDR', 'retail')",
        [],
    )
    .unwrap();
    let default_loc = crate::location_resolver::get_default_location_id();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) \
         VALUES ('prod-refund-reap', ?1, 10)",
        rusqlite::params![default_loc.as_str()],
    )
    .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("RR-1"), 2, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.complete_sale_deduction(&sale, None, &tender(2000), "staff-1", None)
        .unwrap();

    // Refund one of the two units: stock goes 10 -> 8 (sale) -> 9 (refund).
    let line_id: String = conn
        .query_row(
            "SELECT id FROM sale_lines WHERE sale_id = ?1 LIMIT 1",
            rusqlite::params![sale.id],
            |r| r.get(0),
        )
        .unwrap();
    let refund = Refund::new(
        &sale.id,
        price(1000),
        "one unit back",
        "",
        "staff-1",
        vec![RefundLine::new(
            &line_id,
            "RR-1",
            1,
            price(1000),
            price(1000),
        )],
    );
    s.create_refund(&refund).unwrap();
    let after_refund: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary \
             WHERE item_id = 'prod-refund-reap' AND location_id = ?1",
            rusqlite::params![default_loc.as_str()],
            |row| row.get(0),
        )
        .unwrap();

    // Age the sale past its expiry, then reap.
    let past = chrono::Utc::now()
        .checked_sub_signed(chrono::Duration::hours(1))
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap();
    conn.execute(
        "UPDATE sales SET pending_expires_at = ?1 WHERE id = ?2",
        rusqlite::params![past, sale.id],
    )
    .unwrap();
    let _ = s.reap_stale_pending_sales();

    let after_reap: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary \
             WHERE item_id = 'prod-refund-reap' AND location_id = ?1",
            rusqlite::params![default_loc.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        after_reap, after_refund,
        "reaping a sale that was already partly refunded must not credit the refunded units a second time \
         (after refund {after_refund}, after reap {after_reap})"
    );
}

/// FINALIZE-ACCRUES-THE-REFUNDED-AMOUNT-01: `finalize_sale` accrues lifetime spend and
/// loyalty on the sale's stored total. A refund against a PENDING sale (allowed — the
/// sale reached checkout) rewrites neither that total nor any earn row: the reversal
/// at refund time finds nothing to reverse, because the sale had not accrued yet. The
/// finalize then accrues the gross, so the customer is credited with money they were
/// refunded.
#[test]
fn finalize_accrues_only_what_the_customer_actually_paid() {
    let conn = fresh();
    let s = store(&conn);
    seed_customer_for_spend(&conn, "cust-refund-spend");
    conn.execute(
        "INSERT INTO sales (id, customer_id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('sp-refund', 'cust-refund-spend', 1000, 'USD', 1, 'pending', '2026-07-10T09:00:00Z', '2026-07-10T09:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('sp-refund-prod', 'TEA', 'Tea', 1000, 'USD', '2026-07-10T00:00:00Z', '2026-07-10T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sp-refund-l1', 'sp-refund', 'TEA', 1, 1000, 1000, 'USD', 1)",
        [],
    )
    .unwrap();
    let refund = Refund::new(
        "sp-refund",
        price(400),
        "damaged",
        "",
        "staff-1",
        vec![RefundLine::new(
            "sp-refund-l1",
            "TEA",
            1,
            price(1000),
            price(400),
        )],
    );
    s.create_refund(&refund).unwrap();

    s.finalize_sale("sp-refund").unwrap();

    assert_eq!(
        spend_of(&conn, "cust-refund-spend"),
        600,
        "the customer paid 1000 and was refunded 400; lifetime spend must be 600"
    );
}

#[test]
fn finalize_scales_refunds_onto_the_base_currency_basis() {
    let conn = fresh();
    let s = store(&conn);
    seed_customer_for_spend(&conn, "cust-refund-base");
    // Charged 1,650,000 IDR, booked as 10,000 USD minor.
    conn.execute(
        "INSERT INTO sales (id, customer_id, total_minor, currency, base_total_minor, base_currency, line_count, status, created_at, updated_at)
         VALUES ('sp-refund-base', 'cust-refund-base', 1650000, 'IDR', 10000, 'USD', 0, 'pending', '2026-07-10T09:00:00Z', '2026-07-10T09:00:00Z')",
        [],
    )
    .unwrap();
    // 165,000 IDR refunded = one tenth of the charge = 1,000 USD minor.
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at)
         VALUES ('sp-refund-base-r', 'sp-refund-base', 165000, 'IDR', 'partial', '', 'staff-1', '2026-07-10T09:30:00Z')",
        [],
    )
    .unwrap();

    s.finalize_sale("sp-refund-base").unwrap();
    assert_eq!(
        spend_of(&conn, "cust-refund-base"),
        9000,
        "a tenth refunded in IDR must remove a tenth of the 10,000 USD-minor basis"
    );
}

#[test]
fn export_daily_summary_between_bounds_the_window() {
    let conn = fresh();
    let s = store(&conn);

    // A window in the far past matches nothing even though the query runs.
    let empty = s
        .export_daily_summary_between("2000-01-01", "2000-01-02")
        .unwrap();
    assert!(empty.is_empty());

    // The same window as the unbounded query (today twice) sees the same rows.
    let today = s
        .export_daily_summary_between("1970-01-01", "2999-12-31")
        .unwrap();
    let all = s.export_daily_summary().unwrap();
    assert_eq!(today.len(), all.len());
}

#[test]
fn export_sales_by_hour_between_bounds_the_window() {
    let conn = fresh();
    let s = store(&conn);
    assert!(
        s.export_sales_by_hour_between("2000-01-01", "2000-01-02")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        s.export_sales_by_hour_between("1970-01-01", "2999-12-31")
            .unwrap()
            .len(),
        s.export_sales_by_hour().unwrap().len()
    );
}

#[test]
fn money_composition_identity_discount_tax_tip_service() {
    // MONEY-COMPOSITION pin (slice 4 sweep): the collectible total
    // re-derives exactly as subtotal - discount + exclusive tax + tip +
    // service, with tax computed per line on the GROSS line total (the
    // documented order: cart discount moves `total`, never the tax
    // basis) and tip/service outside the tax basis. Inclusive tax is
    // extracted for reporting and never added: the residual discount
    // then carries discount + embedded tax, which is what the sync
    // payload identity relies on.
    for (inclusive, expected_tax, expected_total) in [(false, 100, 1075), (true, 91, 975)] {
        let conn = fresh();
        let s = store(&conn);
        seed_tax_rate(&conn, "VAT 10%", 1000, true, inclusive);
        let mut sale = make_single_line_sale("COFFEE", 1, 1000);
        sale.total = price(900); // 10% cart discount already applied
        sale.discount_percent = 10;
        sale.tip_minor = 50;
        sale.service_charge_minor = 25;
        s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
            .unwrap();
        assert_eq!(sale.subtotal.minor_units, 1000);
        assert_eq!(
            sale.tax_total.minor_units, expected_tax,
            "inclusive={inclusive}"
        );
        assert_eq!(
            sale.lines
                .iter()
                .map(|l| l.tax_amount.minor_units)
                .sum::<i64>(),
            sale.tax_total.minor_units,
            "sum of line tax is the tax total"
        );
        assert_eq!(
            sale.total.minor_units, expected_total,
            "inclusive={inclusive}"
        );
        let residual_discount = sale.subtotal.minor_units
            + sale.tax_total.minor_units
            + sale.tip_minor
            + sale.service_charge_minor
            - sale.total.minor_units;
        assert_eq!(
            residual_discount,
            if inclusive { 100 + expected_tax } else { 100 },
            "identity total == subtotal + tax - discount + tip + service"
        );
    }
}

#[test]
fn money_composition_tax_rounds_per_line_not_per_order() {
    // Two 335 lines at 10% exclusive HalfUp: per line 33.5 -> 34 each,
    // tax_total 68. Per-order rounding of 670 would give 67; the line
    // breakdown must sum to the header, so per-line is the contract.
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT 10%", 1000, true, false);
    let mut sale = make_single_line_sale("COFFEE", 1, 335);
    let mut second = sale.lines[0].clone();
    second.id = uuid::Uuid::now_v7().to_string();
    second.sku = "TEA".into();
    second.line_position = 2;
    sale.lines.push(second);
    sale.line_count = 2;
    sale.total = price(670);
    s.compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale.lines[0].tax_amount.minor_units, 34);
    assert_eq!(sale.lines[1].tax_amount.minor_units, 34);
    assert_eq!(sale.tax_total.minor_units, 68);
    assert_eq!(sale.total.minor_units, 738);
}

// ── Wave-2 money cluster: line-tax overflow, export windows, held doors ──

/// `compute_line_tax` overflow doors: an inclusive rate so large the
/// divisor itself overflows refuses on `rate_bps`, and a numerator at
/// the i64 ceiling refuses HalfUp rounding on `tax` while Truncate —
/// which needs no rounding headroom — still answers exactly. The mode
/// deciding refusal vs answer is the contract, not an accident.
#[test]
fn compute_line_tax_overflow_doors_refuse_by_field() {
    let err = compute_line_tax(1, i64::MAX, true, usd(), RoundingMode::HalfUp).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "rate_bps",
                ..
            }
        ),
        "inclusive divisor overflow: got {err:?}"
    );

    let err = compute_line_tax(i64::MAX, 1, false, usd(), RoundingMode::HalfUp).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field: "tax", .. }),
        "HalfUp rounding overflow: got {err:?}"
    );

    let truncated = compute_line_tax(i64::MAX, 1, false, usd(), RoundingMode::Truncate).unwrap();
    assert_eq!(truncated.minor_units, i64::MAX / 10_000);
}

/// A stored rate outside `0..=MAX_TAX_RATE_BPS` (legacy/import/direct DB
/// row; authoring and sync doors refuse, stored rows can predate them)
/// must refuse at pricing: a negative exclusive rate would shrink the
/// collectible total, inclusive -10_000 divides by zero, below that the
/// divisor flips sign, and an over-ceiling rate overcharges. Refusal,
/// never clamp — same contract as the Lua-override pre-pass.
#[test]
fn compute_line_tax_refuses_stored_rate_out_of_range() {
    for (rate_bps, is_inclusive) in [
        (-1000, false),
        (-10_000, true),
        (-10_001, true),
        (MAX_TAX_RATE_BPS + 1, false),
        (MAX_TAX_RATE_BPS + 1, true),
    ] {
        let err = compute_line_tax(10_000, rate_bps, is_inclusive, usd(), RoundingMode::HalfUp)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "rate_bps",
                    ..
                }
            ),
            "rate {rate_bps} inclusive={is_inclusive}: got {err:?}"
        );
    }
    // Boundaries unchanged: 0 and a normal rate still price.
    assert_eq!(
        compute_line_tax(10_000, 0, false, usd(), RoundingMode::HalfUp)
            .unwrap()
            .minor_units,
        0
    );
    assert_eq!(
        compute_line_tax(10_000, 1000, false, usd(), RoundingMode::HalfUp)
            .unwrap()
            .minor_units,
        1000
    );
}

/// The stored-row door end to end: the schema CHECKs `rate_bps >= 0`
/// but carries no ceiling, so an over-`MAX_TAX_RATE_BPS` default rate
/// planted in the DB (legacy/import/direct write) must refuse
/// `compute_sale_tax` and leave the sale total as it was — no inflated
/// collectible amount is produced.
#[test]
fn compute_sale_tax_refuses_stored_over_ceiling_rate() {
    let conn = fresh();
    let s = store(&conn);
    seed_tax_rate(&conn, "VAT", 1000, true, false);
    conn.execute(
        "UPDATE tax_rates SET rate_bps = ?1",
        rusqlite::params![MAX_TAX_RATE_BPS + 1],
    )
    .unwrap();
    seed_product_with_category(&conn, "COFFEE", None);
    let mut sale = make_single_line_sale("COFFEE", 1, 10_000);
    let err = s
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "rate_bps",
                ..
            }
        ),
        "got {err:?}"
    );
    assert_eq!(sale.total.minor_units, 10_000, "total not inflated");
    assert_eq!(sale.tax_total.minor_units, 0);
}

/// The bounded export windows return the completed sales inside the
/// inclusive window and nothing else: pending and voided rows in the
/// window are not revenue, and a completed sale outside it belongs to
/// another day's sheet. The hourly sibling aggregates the same set.
#[test]
fn export_between_windows_include_only_completed_sales_inside() {
    let conn = fresh();
    let s = store(&conn);

    let seed = |status: &str, created_at: &str, total: i64| -> String {
        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(Sku::new("COFFEE"), 1, price(total)))
            .unwrap();
        let sale = Sale::from_cart(&cart).unwrap();
        s.create_sale(&sale).unwrap();
        conn.execute(
            "UPDATE sales SET status = ?1, created_at = ?2 WHERE id = ?3",
            rusqlite::params![status, created_at, sale.id],
        )
        .unwrap();
        sale.id
    };

    let inside = seed("completed", "2026-03-10T10:15:00.000Z", 1000);
    seed("completed", "2026-03-20T10:15:00.000Z", 2000);
    seed("pending", "2026-03-10T11:15:00.000Z", 3000);
    seed("voided", "2026-03-10T12:15:00.000Z", 4000);

    let daily = s
        .export_daily_summary_between("2026-03-10", "2026-03-10")
        .unwrap();
    assert_eq!(
        daily.len(),
        1,
        "only the in-window completed sale: {daily:?}"
    );
    assert_eq!(daily[0].sale_id, inside);
    assert_eq!(daily[0].total_minor, 1000);
    assert_eq!(daily[0].status, "completed");

    let hourly = s
        .export_sales_by_hour_between("2026-03-10", "2026-03-10")
        .unwrap();
    assert_eq!(hourly.len(), 1, "one hour/currency bucket: {hourly:?}");
    assert_eq!(hourly[0].sale_count, 1);
    assert_eq!(hourly[0].total_minor, 1000);
    assert_eq!(hourly[0].currency, "USD");
}

/// The held-cart listing doors partition the table: excluding open
/// bills plus open bills equals every held cart, with no row served
/// to both audiences.
#[test]
fn held_cart_listing_doors_partition_open_bills() {
    let conn = fresh();
    let s = store(&conn);
    s.hold_cart("Parked", "{}", 1, 500, "USD", "hold", None, None)
        .unwrap();
    s.hold_cart("Dine in", "{}", 2, 900, "USD", "dine_in", None, None)
        .unwrap();
    s.hold_cart(
        "Table 4",
        "{}",
        3,
        1500,
        "USD",
        "open_bill",
        Some("Walk-in"),
        None,
    )
    .unwrap();

    let held = s.list_held_carts_excluding_open_bills().unwrap();
    let bills = s.list_open_bills().unwrap();
    let all = s.list_held_carts().unwrap();

    assert_eq!(held.len(), 2);
    assert!(held.iter().all(|c| c.bill_type != "open_bill"));
    assert_eq!(bills.len(), 1);
    assert_eq!(bills[0].label, "Table 4");
    assert_eq!(held.len() + bills.len(), all.len());
}

/// An unknown receipt barcode is `None`, not an error; re-saving the
/// same barcode refuses as a DB error and the original mapping still
/// resolves to its sale (a duplicate scan must not re-point a receipt).
#[test]
fn receipt_barcode_unknown_is_none_and_duplicate_save_keeps_original() {
    let conn = fresh();
    let s = store(&conn);
    assert!(
        s.lookup_sale_by_receipt_barcode("BC-UNKNOWN")
            .unwrap()
            .is_none()
    );

    let sale = Sale::from_cart(&make_cart()).unwrap();
    s.create_sale(&sale).unwrap();
    s.save_receipt_barcode(&sale.id, "BC-DUP").unwrap();

    let other = Sale::from_cart(&make_cart()).unwrap();
    s.create_sale(&other).unwrap();
    let err = s.save_receipt_barcode(&other.id, "BC-DUP").unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "duplicate barcode: got {err:?}"
    );
    let found = s.lookup_sale_by_receipt_barcode("BC-DUP").unwrap().unwrap();
    assert_eq!(found.id, sale.id, "the original mapping survives");
}

/// Held-cart reads surface DB failures as `Db`, never as a missing
/// cart: a renamed column/table is corruption, and reporting `None` /
/// success would let a caller believe a parked order vanished cleanly.
#[test]
fn held_cart_db_failures_surface_as_db_errors() {
    let conn = fresh();
    let s = store(&conn);
    let id = s
        .hold_cart("Parked", "{}", 1, 500, "USD", "hold", None, None)
        .unwrap();
    conn.execute_batch("ALTER TABLE held_carts RENAME COLUMN cart_data TO cart_data_hidden;")
        .unwrap();
    let err = s.get_held_cart(&id).unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "get_held_cart: got {err:?}"
    );

    let conn = fresh();
    let s = store(&conn);
    let id = s
        .hold_cart("Parked", "{}", 1, 500, "USD", "hold", None, None)
        .unwrap();
    conn.execute_batch("ALTER TABLE held_carts RENAME TO held_carts_hidden;")
        .unwrap();
    let err = s.delete_held_cart(&id).unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "delete_held_cart: got {err:?}"
    );
}

// -- MONEY-BOUNDS: sane upper ceiling at sale ingest -----------------------

#[test]
fn money_ceiling_sale_total_above_ceiling_refused_boundary_accepted() {
    // 1_000_000_000_000 minor units is the documented ceiling: Rp 1 trillion
    // (IDR exponent 0) or USD 10 billion (exponent 2) for ONE sale.
    let conn = fresh();
    let s = store(&conn);
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.total = price(1_000_000_000_001);
    let err = s.create_sale(&sale).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "total"),
        "over-ceiling total must be a field-named Validation, got {err:?}"
    );
    sale.total = price(1_000_000_000_000);
    s.create_sale(&sale).unwrap();
}

#[test]
fn money_ceiling_unit_price_above_ceiling_refused() {
    // A crafted line can carry a huge unit price under a small total; the
    // unit price is what later qty multiplication and COGS read.
    let conn = fresh();
    let s = store(&conn);
    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    sale.lines[0].unit_price = price(i64::MAX);
    let err = s.create_sale(&sale).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "unit_price"),
        "over-ceiling unit price must be a field-named Validation, got {err:?}"
    );
}

/// Twin of the refund-line foreign-parent fix: a sale line whose
/// caller-supplied sale_id names a DIFFERENT sale must be filed under
/// its own header. Filed under the foreign sale, the line is invisible
/// to this sale reads, void restock and refund qty bounds, while the
/// foreign sale gains refundable quantity it never sold. Sale::from_cart
/// stamps the lines, but the fields are pub and deserialisable.
#[test]
fn sale_line_filed_under_a_foreign_sale_is_stamped_with_its_own_header() {
    let conn = fresh();
    let s = store(&conn);
    let foreign = Sale::from_cart(&make_cart()).unwrap();
    s.create_sale(&foreign).unwrap();

    let mut sale = Sale::from_cart(&make_cart()).unwrap();
    for line in &mut sale.lines {
        line.sale_id = foreign.id.clone();
        // Dodge UNIQUE(sale_id, line_position): shifted positions are
        // caller-controlled too, so the constraint is no defence.
        line.line_position += 10;
    }
    s.create_sale(&sale).unwrap();

    let filed: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT sale_id FROM sale_lines WHERE id IN (?1, ?2)")
            .unwrap();
        let rows = stmt
            .query_map(rusqlite::params![sale.lines[0].id, sale.lines[1].id], |r| {
                r.get(0)
            })
            .unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    assert_eq!(filed.len(), 2);
    assert!(
        filed.iter().all(|id| id == &sale.id),
        "lines must be filed under their own sale header, got {filed:?}"
    );
    let loaded = s.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(loaded.lines.len(), 2, "own sale must read its lines back");
    let foreign_loaded = s.get_sale(&foreign.id).unwrap().unwrap();
    assert_eq!(
        foreign_loaded.lines.len(),
        2,
        "foreign sale must not gain lines it never sold"
    );
}
