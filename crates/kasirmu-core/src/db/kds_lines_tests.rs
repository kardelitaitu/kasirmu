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
        notes: String::default(),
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
    assert_ne!(item.id, "");
    assert_ne!(item.created_at, "");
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

    let (summary, count) = Store::derive_kds_summary(&items).unwrap();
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

    let (summary, count) = Store::derive_kds_summary(&items).unwrap();
    assert_eq!(summary, "Burger x2, Fries");
    assert_eq!(count, 3);
}

#[test]
fn derive_kds_summary_empty_items() {
    let items: Vec<CreateKdsLineItemInput> = vec![];
    let (summary, count) = Store::derive_kds_summary(&items).unwrap();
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

    let (summary, count) = Store::derive_kds_summary(&items).unwrap();
    assert_eq!(summary, "Burger x3, Fries x2");
    assert_eq!(count, 5);
}

// Quantity-sum laundering (twin of the sale-deduction allocation fix):
// line quantities are summed into `item_count`, so a negative entry must
// not offset a positive one ([10, -5] reading as a 5-item ticket), an
// overflowing sum must not wrap/panic, and the refusal must be a named
// Validation -- not the schema CHECK surfacing as a Db error. The qty
// contract is documented >= 1 on CreateKdsLineItemInput.
fn kds_qty_item(qty: i64) -> CreateKdsLineItemInput {
    CreateKdsLineItemInput {
        sku: "BURGER".to_string(),
        display_name: "Burger".to_string(),
        qty,
        course: None,
        modifiers: vec![],
    }
}

#[test]
fn derive_kds_summary_refuses_negative_zero_and_overflowing_qty() {
    for bad in [
        vec![kds_qty_item(10), kds_qty_item(-5)],
        vec![kds_qty_item(0)],
        vec![kds_qty_item(i64::MAX), kds_qty_item(1)],
    ] {
        let err = Store::derive_kds_summary(&bad).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field: "qty", .. }),
            "expected qty Validation, got {err:?}"
        );
    }
}

#[test]
fn create_kds_line_items_refuses_negative_and_zero_qty_by_name() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    let sale_id = seed_sale(&s);
    let order_id = seed_kds_order(&s, &sale_id);

    for bad in [
        vec![kds_qty_item(10), kds_qty_item(-5)],
        vec![kds_qty_item(0)],
    ] {
        let err = s.create_kds_line_items(&order_id, &bad).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field: "qty", .. }),
            "expected qty Validation, got {err:?}"
        );
    }
    assert!(
        s.get_kds_order_lines(&order_id).unwrap().is_empty(),
        "a refused batch must write no line items"
    );
}

#[test]
fn update_kds_order_items_refuses_negative_laundering_and_overflow_sum() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    let sale_id = seed_sale(&s);
    let order_id = seed_kds_order(&s, &sale_id);

    for bad in [
        vec![kds_qty_item(10), kds_qty_item(-5)],
        vec![kds_qty_item(i64::MAX), kds_qty_item(1)],
    ] {
        let err = s
            .update_kds_order_items(crate::UpdateKdsOrderItemsInput {
                id: order_id.clone(),
                items_summary: String::new(),
                item_count: 0,
                line_items: Some(bad),
            })
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field: "qty", .. }),
            "expected qty Validation, got {err:?}"
        );
    }
    let order = s.get_kds_order(&order_id).unwrap().unwrap();
    assert_eq!(
        order.item_count, 1,
        "refused update must not move the count"
    );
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

// ── Fanout refusals, notes, line cancellation/replay, atomic create ─────

/// A missing sale is `NotFound`, never the empty vec that means "this
/// sale has no kitchen items" — conflating them would silently drop a
/// paid order's tickets on a mistyped or unreplicated sale id.
#[test]
fn complete_sale_to_kds_for_a_missing_sale_is_not_found_not_empty() {
    let conn = fresh();
    let s = store(&conn);

    let err = s.complete_sale_to_kds("no-such-sale", None).unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { entity, .. } if entity == "sale"),
        "got {err:?}"
    );
    let err = s
        .complete_sale_to_kds_fanout("no-such-sale", Some("store-1"), &["kds-main".to_owned()])
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "sale"));
    assert!(s.list_kds_orders(None).unwrap().is_empty());
}

/// The Indonesian note modifier (`catatan`, any case) carries into the
/// ticket notes exactly like `note`; ordinary modifiers stay on the line
/// and out of the notes.
#[test]
fn complete_sale_to_kds_carries_catatan_notes_and_only_notes() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let mut cart = Cart::new(usd());
    let mut line = CartLine::new(Sku::new("BURGER"), 1, price(500));
    let mods = vec![
        KdsModifier {
            name: "Catatan".into(),
            choice: "tidak pedas".into(),
            price_minor: 0,
        },
        KdsModifier {
            name: "Spice".into(),
            choice: "extra hot".into(),
            price_minor: 0,
        },
    ];
    line.set_modifiers(Some(serde_json::to_string(&mods).unwrap()));
    cart.add_line(line).unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s.complete_sale_to_kds(&sale.id, None).unwrap();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].notes, "Burger: tidak pedas");
    let lines = s.get_kds_order_lines(&orders[0].id).unwrap();
    assert_eq!(
        lines[0].modifiers.len(),
        2,
        "both modifiers stay on the line"
    );
}

/// Line cancellation is allowed from active states, is terminal, and a
/// same-state replay never re-stamps the workflow timestamps the prep
/// timer reads.
#[test]
fn kds_line_cancellation_is_terminal_and_replay_preserves_timestamps() {
    let conn = fresh();
    let s = store(&conn);
    let (order_id, line_ids) = seed_kds_order_with_lines(&s);
    let _ = order_id;

    // Pending -> cancelled stamps no workflow timestamp.
    let cancelled = s
        .update_kds_line_item_status(&line_ids[0], "cancelled")
        .unwrap();
    assert_eq!(cancelled.item_status, "cancelled");
    assert_eq!(cancelled.started_at, None);
    assert_eq!(cancelled.served_at, None);

    // Cancelled is terminal for forward moves...
    let err = s
        .update_kds_line_item_status(&line_ids[0], "preparing")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "item_status"));
    // ...but replaying the same state is an idempotent no-op.
    let replayed = s
        .update_kds_line_item_status(&line_ids[0], "cancelled")
        .unwrap();
    assert_eq!(replayed.item_status, "cancelled");

    // A preparing replay must not restart the prep timer: pin started_at
    // to a known past stamp and replay the same status.
    s.update_kds_line_item_status(&line_ids[1], "preparing")
        .unwrap();
    conn.execute(
        "UPDATE kds_line_items SET started_at = '2026-01-01T00:00:00.000Z' WHERE id = ?1",
        params![line_ids[1]],
    )
    .unwrap();
    let replayed = s
        .update_kds_line_item_status(&line_ids[1], "preparing")
        .unwrap();
    assert_eq!(
        replayed.started_at.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "same-state replay must preserve the original started_at"
    );

    // Served is terminal too: it cannot be cancelled after the fact.
    s.update_kds_line_item_status(&line_ids[1], "ready")
        .unwrap();
    s.update_kds_line_item_status(&line_ids[1], "served")
        .unwrap();
    let err = s
        .update_kds_line_item_status(&line_ids[1], "cancelled")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "item_status"));

    // A missing line is NotFound, distinct from a refused transition.
    let err = s
        .update_kds_line_item_status("no-such-line", "preparing")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_line_item"),
        "got {err:?}"
    );
}

/// Creating lines is atomic: a refused line late in the batch must not
/// leave the earlier lines on the ticket as a partial set.
#[test]
fn create_kds_line_items_rolls_back_the_whole_batch_on_failure() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    let sale_id = seed_sale(&s);
    let order_id = seed_kds_order(&s, &sale_id);

    let err = s
        .create_kds_line_items(
            &order_id,
            &[
                CreateKdsLineItemInput {
                    sku: "BURGER".into(),
                    display_name: "Burger".into(),
                    qty: 1,
                    course: Some("main".into()),
                    modifiers: vec![],
                },
                CreateKdsLineItemInput {
                    sku: "FRIES".into(),
                    display_name: "Fries".into(),
                    qty: 0,
                    course: Some("side".into()),
                    modifiers: vec![],
                },
            ],
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field: "qty", .. }),
        "got {err:?}"
    );
    assert!(
        s.get_kds_order_lines(&order_id).unwrap().is_empty(),
        "no partial line set may survive a refused batch"
    );
}
