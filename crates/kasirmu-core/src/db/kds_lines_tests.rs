//! Unit tests for KDS line-item management — creation, retrieval,
//! instance-scoped access, status transitions, and summary derivation.
//!
//! Coverage: create_kds_line_items, get_kds_order_lines,
//! get_kds_order_lines_for_instance, update_kds_line_item_status_for_instance,
//! derive_kds_summary, product_kitchen_zone_by_sku.

use rusqlite::params;

use super::*;
use crate::error::CoreError;
use crate::{
    Cart, CartLine, CreateKdsLineItemInput, CreateKdsOrderInput, KdsModifier, Money, Sale, Sku,
};

// ── Helper: fresh provisioned database ───────────────────────────────────

fn fresh() -> rusqlite::Connection {
    let conn = crate::migrations::fresh_db();
    crate::migrations::seed_provisioned_baseline(&conn);
    conn
}

fn store(conn: &rusqlite::Connection) -> Store<'_> {
    Store::new(conn)
}

fn usd() -> crate::Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

/// Seed a product with the given SKU and name.
fn seed_product(conn: &rusqlite::Connection, sku: &str, name: &str) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, kitchen_zone, is_active, created_at, updated_at)
         VALUES (?1, ?2, ?3, 1000, 'USD', 'restaurant', 'grill', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![sku, sku, name],
    )
    .unwrap();
}

/// Seed a product with a specific kitchen zone.
fn seed_product_with_zone(conn: &rusqlite::Connection, sku: &str, name: &str, zone: &str) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, kitchen_zone, is_active, created_at, updated_at)
         VALUES (?1, ?2, ?3, 1000, 'USD', 'restaurant', ?4, 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![sku, sku, name, zone],
    )
    .unwrap();
}

/// Create a sale and return its id.
fn seed_sale(s: &Store) -> String {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    sale.id
}

/// Seed a KDS order and return its id.
fn seed_kds_order(s: &Store, sale_id: &str) -> String {
    let input = CreateKdsOrderInput {
        sale_id: sale_id.to_string(),
        store_id: None,
        items_summary: "Burger x1".to_string(),
        item_count: 1,
        kitchen_zone: Some("grill".to_string()),
        notes: String::new(),
        table_number: None,
        priority: false,
    };
    let order = s.create_kds_order(input).unwrap();
    order.id
}

/// Seed a KDS order with line items and return (order_id, line_ids).
fn seed_kds_order_with_lines(s: &Store) -> (String, Vec<String>) {
    seed_product(s.conn, "BURGER", "Burger");
    seed_product(s.conn, "FRIES", "Fries");
    let sale_id = seed_sale(s);

    let order_id = seed_kds_order(s, &sale_id);

    let items = vec![
        CreateKdsLineItemInput {
            sku: "BURGER".to_string(),
            display_name: "Burger".to_string(),
            qty: 1,
            course: Some("main".to_string()),
            modifiers: vec![],
        },
        CreateKdsLineItemInput {
            sku: "FRIES".to_string(),
            display_name: "Fries".to_string(),
            qty: 2,
            course: Some("side".to_string()),
            modifiers: vec![],
        },
    ];

    let line_items = s.create_kds_line_items(&order_id, &items).unwrap();
    let line_ids: Vec<String> = line_items.iter().map(|l| l.id.clone()).collect();
    (order_id, line_ids)
}

// ── create_kds_line_items tests ─────────────────────────────────────────

#[test]
fn create_kds_line_items_empty_returns_empty() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    let sale_id = seed_sale(&s);
    let order_id = seed_kds_order(&s, &sale_id);

    let result = s.create_kds_line_items(&order_id, &[]).unwrap();
    assert!(result.is_empty());
}

#[test]
fn create_kds_line_items_creates_items_with_correct_fields() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    let sale_id = seed_sale(&s);
    let order_id = seed_kds_order(&s, &sale_id);

    let items = vec![CreateKdsLineItemInput {
        sku: "BURGER".to_string(),
        display_name: "Burger".to_string(),
        qty: 2,
        course: Some("main".to_string()),
        modifiers: vec![KdsModifier {
            name: "note".to_string(),
            choice: "no onion".to_string(),
            price_minor: 0,
        }],
    }];

    let result = s.create_kds_line_items(&order_id, &items).unwrap();
    assert_eq!(result.len(), 1);

    let item = &result[0];
    assert_eq!(item.kds_order_id, order_id);
    assert_eq!(item.sku, "BURGER");
    assert_eq!(item.display_name, "Burger");
    assert_eq!(item.qty, 2);
    assert_eq!(item.course, Some("main".to_string()));
    assert_eq!(item.item_status, "pending");
    assert!(!item.id.is_empty());
    assert!(!item.created_at.is_empty());
}

#[test]
fn create_kds_line_items_assigns_line_positions() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "APP", "Appetizer");
    seed_product(&conn, "MAIN", "Main");
    seed_product(&conn, "DESSERT", "Dessert");
    let sale_id = seed_sale(&s);
    let order_id = seed_kds_order(&s, &sale_id);

    let items = vec![
        CreateKdsLineItemInput {
            sku: "APP".to_string(),
            display_name: "Appetizer".to_string(),
            qty: 1,
            course: Some("appetizer".to_string()),
            modifiers: vec![],
        },
        CreateKdsLineItemInput {
            sku: "MAIN".to_string(),
            display_name: "Main".to_string(),
            qty: 1,
            course: Some("main".to_string()),
            modifiers: vec![],
        },
        CreateKdsLineItemInput {
            sku: "DESSERT".to_string(),
            display_name: "Dessert".to_string(),
            qty: 1,
            course: Some("dessert".to_string()),
            modifiers: vec![],
        },
    ];

    let result = s.create_kds_line_items(&order_id, &items).unwrap();
    assert_eq!(result.len(), 3);

    // Check line positions are sequential
    let positions: Vec<i64> = result.iter().map(|l| l.line_position).collect();
    assert_eq!(positions, vec![0, 1, 2]);
}

// ── get_kds_order_lines tests ───────────────────────────────────────────

#[test]
fn get_kds_order_lines_returns_empty_for_no_items() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    let sale_id = seed_sale(&s);
    let order_id = seed_kds_order(&s, &sale_id);

    let result = s.get_kds_order_lines(&order_id).unwrap();
    assert!(result.is_empty());
}

#[test]
fn get_kds_order_lines_returns_items_ordered_by_course() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "APP", "Appetizer");
    seed_product(&conn, "MAIN", "Main");
    seed_product(&conn, "DESSERT", "Dessert");
    let sale_id = seed_sale(&s);
    let order_id = seed_kds_order(&s, &sale_id);

    // Create items in reverse course order
    let items = vec![
        CreateKdsLineItemInput {
            sku: "DESSERT".to_string(),
            display_name: "Dessert".to_string(),
            qty: 1,
            course: Some("dessert".to_string()),
            modifiers: vec![],
        },
        CreateKdsLineItemInput {
            sku: "MAIN".to_string(),
            display_name: "Main".to_string(),
            qty: 1,
            course: Some("main".to_string()),
            modifiers: vec![],
        },
        CreateKdsLineItemInput {
            sku: "APP".to_string(),
            display_name: "Appetizer".to_string(),
            qty: 1,
            course: Some("appetizer".to_string()),
            modifiers: vec![],
        },
    ];
    s.create_kds_line_items(&order_id, &items).unwrap();

    let result = s.get_kds_order_lines(&order_id).unwrap();
    assert_eq!(result.len(), 3);

    // Should be ordered: appetizer (0), main (1), side (2), dessert (3), beverage (4)
    assert_eq!(result[0].course, Some("appetizer".to_string()));
    assert_eq!(result[1].course, Some("main".to_string()));
    assert_eq!(result[2].course, Some("dessert".to_string()));
}

// ── get_kds_order_lines_for_instance tests ──────────────────────────────

#[test]
fn get_kds_order_lines_for_instance_allows_visible_order() {
    let conn = fresh();
    let s = store(&conn);
    let (order_id, _) = seed_kds_order_with_lines(&s);

    // Order has no targets, so it's visible to all instances
    let result = s
        .get_kds_order_lines_for_instance(&order_id, "instance-1")
        .unwrap();
    assert_eq!(result.len(), 2);
}

#[test]
fn get_kds_order_lines_for_instance_rejects_invisible_order() {
    let conn = fresh();
    let s = store(&conn);
    let (order_id, _) = seed_kds_order_with_lines(&s);

    // Create a target for a different instance
    s.conn
        .execute(
            "INSERT INTO kds_order_targets (kds_order_id, target_instance_id) VALUES (?1, ?2)",
            params![order_id, "instance-2"],
        )
        .unwrap();

    // Should be rejected for instance-1
    let result = s.get_kds_order_lines_for_instance(&order_id, "instance-1");
    assert!(result.is_err());
    match result.unwrap_err() {
        CoreError::NotFound { entity, .. } => {
            assert_eq!(entity, "kds_order");
        }
        _ => panic!("Expected NotFound error"),
    }
}

// ── update_kds_line_item_status_for_instance tests ──────────────────────

#[test]
fn update_kds_line_item_status_for_instance_allows_visible() {
    let conn = fresh();
    let s = store(&conn);
    let (_order_id, line_ids) = seed_kds_order_with_lines(&s);

    // Order has no targets, visible to all
    let result = s
        .update_kds_line_item_status_for_instance(&line_ids[0], "preparing", "instance-1")
        .unwrap();
    assert_eq!(result.item_status, "preparing");
    assert!(result.started_at.is_some());
}

#[test]
fn update_kds_line_item_status_for_instance_rejects_invisible() {
    let conn = fresh();
    let s = store(&conn);
    let (order_id, line_ids) = seed_kds_order_with_lines(&s);

    // Create a target for a different instance
    s.conn
        .execute(
            "INSERT INTO kds_order_targets (kds_order_id, target_instance_id) VALUES (?1, ?2)",
            params![order_id, "instance-2"],
        )
        .unwrap();

    // Should be rejected for instance-1
    let result =
        s.update_kds_line_item_status_for_instance(&line_ids[0], "preparing", "instance-1");
    assert!(result.is_err());
}

#[test]
fn update_kds_line_item_status_for_instance_not_found_item() {
    let conn = fresh();
    let s = store(&conn);

    let result =
        s.update_kds_line_item_status_for_instance("nonexistent", "preparing", "instance-1");
    assert!(result.is_err());
    match result.unwrap_err() {
        CoreError::NotFound { entity, .. } => {
            assert_eq!(entity, "kds_line_item");
        }
        _ => panic!("Expected NotFound error for kds_line_item"),
    }
}

// ── derive_kds_summary tests ────────────────────────────────────────────

#[test]
fn derive_kds_summary_single_item_no_qty_prefix() {
    let items = vec![CreateKdsLineItemInput {
        sku: "BURGER".to_string(),
        display_name: "Burger".to_string(),
        qty: 1,
        course: None,
        modifiers: vec![],
    }];

    let (summary, count) = Store::derive_kds_summary(&items);
    assert_eq!(summary, "Burger");
    assert_eq!(count, 1);
}

#[test]
fn derive_kds_summary_multiple_items_with_qty() {
    let items = vec![
        CreateKdsLineItemInput {
            sku: "BURGER".to_string(),
            display_name: "Burger".to_string(),
            qty: 2,
            course: None,
            modifiers: vec![],
        },
        CreateKdsLineItemInput {
            sku: "FRIES".to_string(),
            display_name: "Fries".to_string(),
            qty: 1,
            course: None,
            modifiers: vec![],
        },
    ];

    let (summary, count) = Store::derive_kds_summary(&items);
    assert_eq!(summary, "Burger x2, Fries");
    assert_eq!(count, 3);
}

#[test]
fn derive_kds_summary_empty_items() {
    let items: Vec<CreateKdsLineItemInput> = vec![];
    let (summary, count) = Store::derive_kds_summary(&items);
    assert_eq!(summary, "");
    assert_eq!(count, 0);
}

#[test]
fn derive_kds_summary_all_items_have_qty_gt_1() {
    let items = vec![
        CreateKdsLineItemInput {
            sku: "BURGER".to_string(),
            display_name: "Burger".to_string(),
            qty: 3,
            course: None,
            modifiers: vec![],
        },
        CreateKdsLineItemInput {
            sku: "FRIES".to_string(),
            display_name: "Fries".to_string(),
            qty: 2,
            course: None,
            modifiers: vec![],
        },
    ];

    let (summary, count) = Store::derive_kds_summary(&items);
    assert_eq!(summary, "Burger x3, Fries x2");
    assert_eq!(count, 5);
}

// ── product_kitchen_zone_by_sku tests ───────────────────────────────────

#[test]
fn product_kitchen_zone_by_sku_returns_zone() {
    let conn = fresh();
    let s = store(&conn);
    seed_product_with_zone(&conn, "BURGER", "Burger", "grill");

    let zone = s.product_kitchen_zone_by_sku("BURGER").unwrap();
    assert_eq!(zone, Some("grill".to_string()));
}

#[test]
fn product_kitchen_zone_by_sku_returns_none_for_unknown_sku() {
    let conn = fresh();
    let s = store(&conn);

    let zone = s.product_kitchen_zone_by_sku("UNKNOWN").unwrap();
    assert_eq!(zone, None);
}

#[test]
fn product_kitchen_zone_by_sku_returns_none_for_null_zone() {
    let conn = fresh();
    let s = store(&conn);
    // Product with NULL kitchen_zone
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, kitchen_zone, is_active, created_at, updated_at)
         VALUES ('p1', 'SNACK', 'Snack', 500, 'USD', 'restaurant', NULL, 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();

    let zone = s.product_kitchen_zone_by_sku("SNACK").unwrap();
    assert_eq!(zone, None);
}
