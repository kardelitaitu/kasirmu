//! Unit tests for `handlers`.
//!
//! Moved out of `handlers.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `handlers.rs` with:
//!   `#[cfg(test)] #[path = "handlers_tests.rs"] mod tests;`

use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use platform_kernel::EventBus;

fn fresh_db() -> Arc<Mutex<Connection>> {
    // O-T01: snapshot clone (~3 ms) rather than a 68-migration replay (~305 ms).
    let conn = migrations::fresh_db();
    Arc::new(Mutex::new(conn))
}

fn seed_product(db: &Connection) {
    db.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('p1', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p1', 10, '2025-01-01T00:00:00.000Z');
         INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
         VALUES ('p1', '01926b3a-0000-7000-8000-000000000001', 10, '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
}

/// A recipe row that cannot decode must refuse the sale, not silently
/// turn the product into a simple one.
///
/// The old `ings.flatten()` dropped row-level `FromSql` errors, so an
/// unreadable BOM row produced an EMPTY ingredient list — and the empty
/// list is the code path for "this product has no recipe". The composite
/// item was then deducted while its ingredients stayed at full stock.
#[test]
fn an_undecodable_recipe_row_refuses_the_sale_rather_than_mis_deducting() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn);
        // A composite product plus one recipe row whose quantity_required
        // cannot decode as i64 — the row-level FromSql error.
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 5, '2025-01-01T00:00:00.000Z');
             INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p3', 'FLOUR', 'Flour', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p3', 50, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', 'p3', 'not-a-number');"
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let event = SaleCompleted {
        sale_id: "sale-probe".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "CAKE".into(),
            qty: 2,
            unit_price_minor: 1000,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 2000,
        currency: "USD".into(),
        customer_id: None,
    };
    // The sale must be REFUSED, not settled against a mis-read recipe.
    let r = handler.handle(&event);
    assert!(
        r.is_err(),
        "an undecodable recipe row must refuse the deduction, not fall through to the simple-product arm"
    );

    // And the transaction rolled back, so neither side moved.
    let conn = db.lock().unwrap();
    let cake: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p2'",
            [],
            |x| x.get(0),
        )
        .unwrap();
    let flour: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p3'",
            [],
            |x| x.get(0),
        )
        .unwrap();
    assert_eq!(cake, 5, "the composite product must not be deducted");
    assert_eq!(flour, 50, "the ingredient must not be touched either");
}

/// INV-BOM-01: a `restaurant` product with a recipe must deduct its
/// ingredients, even though `ProductType::tracks_inventory()` is false for
/// `restaurant` as well as `service`.
///
/// The handler's early return fired on `!tracks_inventory()`, which treats the
/// two types as one. They are not: `foundation/src/inventory.rs:126-132` says a
/// restaurant item "is prepared to order in the kitchen and consume[s] stock
/// through [its] BOM recipes (ingredients) rather than pre-stocked finished
/// goods" — so its stock IS the BOM, and the recipe branch is where its stock
/// moves. Before the repair this sale returned `Ok(())` at the type check with
/// no deduction at all, which is silent stock drift for every restaurant sale
/// once this handler is registered.
///
/// The composite product's own `inventory` row is asserted unchanged for a
/// second reason: after the repair the BOM arm runs, and the wrong repair would
/// be to drop the skip and let the simple-product arm deduct the finished good
/// — which is the exact opposite mis-deduction from the one this file already
/// pins above.
#[test]
fn restaurant_product_with_a_recipe_still_deducts_its_ingredients() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type, created_at, updated_at)
             VALUES ('p2', 'PASTA', 'Pasta', 1200, 'USD', 'restaurant', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 5, '2025-01-01T00:00:00.000Z');
             INSERT INTO products (id, sku, name, price_minor, currency, product_type, created_at, updated_at)
             VALUES ('p3', 'FLOUR', 'Flour', 100, 'USD', 'retail', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p3', 50, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', 'p3', 2);"
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let event = SaleCompleted {
        sale_id: "sale-pasta".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "PASTA".into(),
            qty: 2,
            unit_price_minor: 1200,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 2400,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let pasta: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p2'",
            [],
            |x| x.get(0),
        )
        .unwrap();
    let flour: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p3'",
            [],
            |x| x.get(0),
        )
        .unwrap();
    // 2 sold × 2 required = the ingredient, and only the ingredient.
    assert_eq!(
        flour, 46,
        "a restaurant product's stock IS its BOM: the ingredient must move by qty × quantity_required"
    );
    assert_eq!(
        pasta, 5,
        "the finished good must not be deducted — the recipe replaces it, it does not accompany it"
    );
}

/// INV-BOM-01's guard on the repair, not on the defect: a `service` product
/// with no recipe must STILL be skipped.
///
/// The repair moved the skip from above the recipe lookup to below it, so the
/// skip now depends on `no recipe AND !tracks_finished_goods`. That second
/// conjunction is the only thing standing between this handler and deducting
/// stock for a service item, and nothing else in the tree asserts it — before
/// this test, the only coverage of the skip was `handlers_tests.rs`'s
/// service-level test, which pins the service, not this door.
#[test]
fn service_product_with_no_recipe_is_still_skipped() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type, created_at, updated_at)
             VALUES ('p4', 'DELIVERY', 'Delivery', 500, 'USD', 'service', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p4', 5, '2025-01-01T00:00:00.000Z');"
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let event = SaleCompleted {
        sale_id: "sale-delivery".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "DELIVERY".into(),
            qty: 1,
            unit_price_minor: 500,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 500,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let delivery: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p4'",
            [],
            |x| x.get(0),
        )
        .unwrap();
    assert_eq!(
        delivery, 5,
        "a service item has no stock to deduct and must stay skipped"
    );
}

#[test]
fn handler_decrements_stock() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn);
    }

    let handler = InventoryStockHandler::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-1".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "COFFEE".into(),
            qty: 3,
            unit_price_minor: 350,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 1050,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    // Verify stock was decremented.
    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let product_id = store.product_id_by_sku("COFFEE").unwrap().unwrap();
    let qty = store.get_stock(&product_id).unwrap();
    assert_eq!(qty, 7);
}

#[test]
fn handler_works_with_event_bus() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn);
    }

    let bus = EventBus::new();
    let handler = InventoryStockHandler::new(db.clone());
    bus.subscribe("sale.completed", Box::new(handler));

    let event = SaleCompleted {
        sale_id: "sale-2".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "COFFEE".into(),
            qty: 1,
            unit_price_minor: 350,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 350,
        currency: "USD".into(),
        customer_id: None,
    };

    bus.publish(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let product_id = store.product_id_by_sku("COFFEE").unwrap().unwrap();
    let qty = store.get_stock(&product_id).unwrap();
    assert_eq!(qty, 9);
}

#[test]
fn handler_unknown_sku_does_not_crash() {
    let db = fresh_db();
    let handler = InventoryStockHandler::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-3".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "UNKNOWN".into(),
            qty: 1,
            unit_price_minor: 100,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 100,
        currency: "USD".into(),
        customer_id: None,
    };

    // Should not panic or error.
    let result = handler.handle(&event);
    assert!(result.is_ok());
}

// ── BOM / Recipe deduction tests ────────────────────────────

fn seed_bom_products(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('burger', 'BURGER', 'Cheeseburger', 500, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('bun', 'BUN', 'Burger Bun', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('patty', 'PATTY', 'Beef Patty', 200, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('cheese', 'CHEESE', 'Cheese Slice', 50, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at) VALUES
            ('bun', 100, '2025-01-01T00:00:00.000Z'),
            ('patty', 50, '2025-01-01T00:00:00.000Z'),
            ('cheese', 200, '2025-01-01T00:00:00.000Z');
         INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES
            ('bun', '01926b3a-0000-7000-8000-000000000001', 100, '2025-01-01T00:00:00.000Z'),
            ('patty', '01926b3a-0000-7000-8000-000000000001', 50, '2025-01-01T00:00:00.000Z'),
            ('cheese', '01926b3a-0000-7000-8000-000000000001', 200, '2025-01-01T00:00:00.000Z');
         INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required, unit) VALUES
            ('r1', 'burger', 'bun', 1, 'pcs'),
            ('r2', 'burger', 'patty', 1, 'pcs'),
            ('r3', 'burger', 'cheese', 2, 'pcs');",
    )
    .unwrap();
}

#[test]
fn handler_deducts_bom_ingredients_when_recipe_exists() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_bom_products(&conn);
    }

    let handler = InventoryStockHandler::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-bom-1".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "BURGER".into(),
            qty: 3,
            unit_price_minor: 500,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 1500,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);

    // 3 burgers should deduct: 3 buns, 3 patties, 6 cheese slices
    let bun_id = store.product_id_by_sku("BUN").unwrap().unwrap();
    let patty_id = store.product_id_by_sku("PATTY").unwrap().unwrap();
    let cheese_id = store.product_id_by_sku("CHEESE").unwrap().unwrap();

    assert_eq!(store.get_stock(&bun_id).unwrap(), 97); // 100 - 3
    assert_eq!(store.get_stock(&patty_id).unwrap(), 47); // 50 - 3
    assert_eq!(store.get_stock(&cheese_id).unwrap(), 194); // 200 - 6
}

#[test]
fn handler_skips_bom_for_simple_products() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_bom_products(&conn);
    }

    let handler = InventoryStockHandler::new(db.clone());

    // Selling a simple product (BUN has no recipe) should deduct directly.
    let event = SaleCompleted {
        sale_id: "sale-simple-1".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "BUN".into(),
            qty: 5,
            unit_price_minor: 100,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 500,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let bun_id = store.product_id_by_sku("BUN").unwrap().unwrap();
    assert_eq!(store.get_stock(&bun_id).unwrap(), 95); // 100 - 5
}

#[test]
fn handler_mixed_bom_and_simple_products() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_bom_products(&conn);
    }

    let handler = InventoryStockHandler::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-mixed-1".into(),
        store_id: None,
        line_items: vec![
            kasirmu_core::events::SaleCompletedLine {
                sku: "BURGER".into(),
                qty: 2,
                unit_price_minor: 500,
                tax_minor: 0,
                tax_rate_id: None,
            },
            kasirmu_core::events::SaleCompletedLine {
                sku: "BUN".into(),
                qty: 10,
                unit_price_minor: 100,
                tax_minor: 0,
                tax_rate_id: None,
            },
        ],
        total_minor: 2000,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let bun_id = store.product_id_by_sku("BUN").unwrap().unwrap();
    let patty_id = store.product_id_by_sku("PATTY").unwrap().unwrap();
    let cheese_id = store.product_id_by_sku("CHEESE").unwrap().unwrap();

    assert_eq!(store.get_stock(&bun_id).unwrap(), 88); // 100 - 2 (BOM) - 10 (direct)
    assert_eq!(store.get_stock(&patty_id).unwrap(), 48); // 50 - 2
    assert_eq!(store.get_stock(&cheese_id).unwrap(), 196); // 200 - 4
}

#[test]
fn handler_deducts_bom_ingredients_via_event_bus() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_bom_products(&conn);
    }

    let bus = EventBus::new();
    let handler = InventoryStockHandler::new(db.clone());
    bus.subscribe("sale.completed", Box::new(handler));

    let event = SaleCompleted {
        sale_id: "sale-bus-1".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "BURGER".into(),
            qty: 1,
            unit_price_minor: 500,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 500,
        currency: "USD".into(),
        customer_id: None,
    };

    bus.publish(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let cheese_id = store.product_id_by_sku("CHEESE").unwrap().unwrap();
    assert_eq!(store.get_stock(&cheese_id).unwrap(), 198); // 200 - 2 (1 burger * 2 cheese)
}

#[test]
fn handler_skips_service_products() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        // Create a service product (no inventory row needed).
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type, created_at, updated_at)
             VALUES ('svc-1', 'CARWASH', 'Car Wash', 5000, 'USD', 'service', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
        ).unwrap();
    }

    let handler = InventoryStockHandler::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-svc-1".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: "CARWASH".into(),
            qty: 1,
            unit_price_minor: 5000,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 5000,
        currency: "USD".into(),
        customer_id: None,
    };

    // Should succeed without error — service products are skipped silently.
    let result = handler.handle(&event);
    assert!(result.is_ok());
}

#[test]
fn handler_partial_deduction_leaves_inconsistent_stock() {
    // Bug #1: When a sale has multiple line items and one deduction
    // fails (e.g. insufficient stock), earlier successful deductions
    // are already committed because each adjust_stock() call creates
    // its own transaction. This leaves the inventory in an inconsistent
    // state — some products deducted, others not — for a single sale.
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type, created_at, updated_at) VALUES
                ('p-coffee', 'COFFEE', 'Coffee', 350, 'USD', 'retail', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('p-tea', 'TEA', 'Tea', 250, 'USD', 'retail', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES
                ('p-coffee', 5, '2025-01-01T00:00:00.000Z'),
                ('p-tea', 1, '2025-01-01T00:00:00.000Z');
             INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES
                ('p-coffee', '01926b3a-0000-7000-8000-000000000001', 5, '2025-01-01T00:00:00.000Z'),
                ('p-tea', '01926b3a-0000-7000-8000-000000000001', 1, '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }

    let handler = InventoryStockHandler::new(db.clone());

    // COFFEE has 5, TEA has 1. Sell 2 coffee (OK) + 3 tea (FAILS — only 1 in stock).
    let event = SaleCompleted {
        sale_id: "sale-partial-1".into(),
        store_id: None,
        line_items: vec![
            kasirmu_core::events::SaleCompletedLine {
                sku: "COFFEE".into(),
                qty: 2,
                unit_price_minor: 350,
                tax_minor: 0,
                tax_rate_id: None,
            },
            kasirmu_core::events::SaleCompletedLine {
                sku: "TEA".into(),
                qty: 3,
                unit_price_minor: 250,
                tax_minor: 0,
                tax_rate_id: None,
            },
        ],
        total_minor: 1450,
        currency: "USD".into(),
        customer_id: None,
    };

    let result = handler.handle(&event);
    // After the fix, deduction failure propagates as an error and the
    // transaction rolls back — all deductions are atomic.
    assert!(
        result.is_err(),
        "handler should return error when deduction fails"
    );
    assert!(
        result.unwrap_err().to_string().contains("TEA"),
        "error should mention the failing SKU"
    );

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let coffee_id = store.product_id_by_sku("COFFEE").unwrap().unwrap();
    let qty = store.get_stock(&coffee_id).unwrap();
    // FIX VERIFIED: COFFEE stock is still 5 because the transaction
    // rolled back — all-or-nothing atomicity.
    assert_eq!(qty, 5, "COFFEE stock must be 5 (tx rolled back)");
}

#[test]
fn handler_multiple_line_items() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        // Add a second product.
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p2', 'TEA', 'Tea', 250, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 15, '2025-01-01T00:00:00.000Z');
             INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
             VALUES ('p2', '01926b3a-0000-7000-8000-000000000001', 15, '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();
        seed_product(&conn);
    }

    let handler = InventoryStockHandler::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-4".into(),
        store_id: None,
        line_items: vec![
            kasirmu_core::events::SaleCompletedLine {
                sku: "COFFEE".into(),
                qty: 2,
                unit_price_minor: 350,
                tax_minor: 0,
                tax_rate_id: None,
            },
            kasirmu_core::events::SaleCompletedLine {
                sku: "TEA".into(),
                qty: 5,
                unit_price_minor: 250,
                tax_minor: 0,
                tax_rate_id: None,
            },
        ],
        total_minor: 1950,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let coffee_id = store.product_id_by_sku("COFFEE").unwrap().unwrap();
    let tea_id = store.product_id_by_sku("TEA").unwrap().unwrap();
    assert_eq!(store.get_stock(&coffee_id).unwrap(), 8); // 10 - 2
    assert_eq!(store.get_stock(&tea_id).unwrap(), 10); // 15 - 5
}

fn sale_event(sku: &str, qty: i64) -> SaleCompleted {
    SaleCompleted {
        sale_id: "sale-coverage".into(),
        store_id: None,
        line_items: vec![kasirmu_core::events::SaleCompletedLine {
            sku: sku.into(),
            qty,
            unit_price_minor: 350,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 350 * qty,
        currency: "USD".into(),
        customer_id: None,
    }
}

/// Selling more than the shelf holds must refuse the whole deduction:
/// stock going negative silently is how inventory records stop meaning
/// anything.
#[test]
fn handler_refuses_a_sale_beyond_available_stock() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE, qty 10
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("COFFEE", 11))
        .expect_err("overselling must refuse");
    // The refusal must be the insufficient-stock validation, not the
    // schema CHECK (qty >= 0) surfacing as a bare database error: the
    // operator action for a shortage is counting shelves, and a
    // constraint message sends them to the database instead. The
    // unguarded UPDATE used to hit that CHECK first, so this arm of
    // the handler was unreachable for a stocked product.
    let msg = format!("{err:#}");
    assert!(
        msg.contains("insufficient stock for SKU COFFEE"),
        "overselling must refuse as insufficient stock, got: {msg}"
    );
    let conn = db.lock().unwrap();
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p1'",
            [],
            |x| x.get(0),
        )
        .unwrap();
    assert_eq!(qty, 10, "a refused sale must not move stock");
}

/// The BOM arm has the same rule per ingredient: one short ingredient
/// refuses the sale and names that ingredient.
#[test]
fn handler_refuses_when_a_bom_ingredient_is_short() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn);
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 5, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', 'p1', 6);",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    // 2 cakes need 12 COFFEE; only 10 exist.
    let err = handler
        .handle(&sale_event("CAKE", 2))
        .expect_err("a short ingredient must refuse");
    // Same classification rule as the simple arm, naming the short
    // ingredient rather than surfacing the schema CHECK.
    let msg = format!("{err:#}");
    assert!(
        msg.contains("insufficient stock for SKU COFFEE"),
        "a short ingredient must refuse as insufficient stock, got: {msg}"
    );
}

/// A known stocked product with no inventory row at all is a
/// shortage, not an unknown SKU: the unknown-SKU arm skips the line,
/// so collapsing the two would settle the sale with nothing deducted.
#[test]
fn handler_refuses_a_known_product_with_no_stock_row() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p1', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("COFFEE", 1))
        .expect_err("a missing stock row must refuse");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("insufficient stock for SKU COFFEE"),
        "a missing stock row must refuse as insufficient stock, got: {msg}"
    );
}

/// An unmapped stored product_type still deducts (the deliberate product
/// decision recorded in handle_line) rather than skipping the line.
#[test]
fn handler_deducts_despite_an_unmapped_product_type() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn);
        conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        conn.execute(
            "UPDATE products SET product_type = 'mystery' WHERE id = 'p1'",
            [],
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    handler
        .handle(&sale_event("COFFEE", 3))
        .expect("unmapped type deducts anyway");
    let conn = db.lock().unwrap();
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p1'",
            [],
            |x| x.get(0),
        )
        .unwrap();
    assert_eq!(qty, 7);
}

/// A non-positive sale quantity is not a sale: deducting it would
/// ADD stock (qty - (-n)) or silently succeed as a no-op, so the
/// handler must refuse it and leave stock untouched.
#[test]
fn handler_refuses_a_non_positive_sale_quantity() {
    for bad_qty in [0, -3] {
        let db = fresh_db();
        {
            let conn = db.lock().unwrap();
            seed_product(&conn); // COFFEE, qty 10
        }
        let handler = InventoryStockHandler::new(db.clone());
        let r = handler.handle(&sale_event("COFFEE", bad_qty));
        assert!(r.is_err(), "qty {bad_qty} must refuse, got: {r:?}");
        let conn = db.lock().unwrap();
        let qty: i64 = conn
            .query_row(
                "SELECT qty FROM inventory WHERE product_id = 'p1'",
                [],
                |x| x.get(0),
            )
            .unwrap();
        assert_eq!(qty, 10, "a refused sale must not move stock");
    }
}

/// A recipe amount whose total overflows i64 must refuse rather
/// than wrapping the deduction (or panicking in debug builds).
/// Non-positive amounts cannot be stored: the schema CHECKs
/// quantity_required > 0, verified when this test was written.
#[test]
fn handler_refuses_an_incoherent_bom_quantity() {
    let quantity_required = i64::MAX;
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        conn.execute_batch(&format!(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 5, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', 'p1', {quantity_required});"
        ))
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let r = handler.handle(&sale_event("CAKE", 2));
    assert!(
        r.is_err(),
        "quantity_required {quantity_required} must refuse, got: {r:?}"
    );
    let conn = db.lock().unwrap();
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p1'",
            [],
            |x| x.get(0),
        )
        .unwrap();
    assert_eq!(qty, 10, "a refused sale must not move stock");
}

fn inventory_qty(db: &Arc<Mutex<Connection>>, product_id: &str) -> i64 {
    let conn = db.lock().unwrap();
    conn.query_row(
        "SELECT qty FROM inventory WHERE product_id = ?1",
        [product_id],
        |x| x.get(0),
    )
    .unwrap()
}

/// A non-positive recipe amount is not a recipe: deducting
/// `qty * -2` would ADD ingredient stock on every sale, and
/// `qty * 0` would settle the sale while deducting nothing. The
/// schema CHECKs `quantity_required > 0`, so forge the row with
/// SQLite's escape hatch — the shape a value written outside the
/// constraint (external edit, restored database file) actually
/// takes — and require the handler to refuse it anyway, the same
/// defence the non-positive sale quantity already gets.
#[test]
fn handler_refuses_a_non_positive_bom_quantity_required() {
    for bad in [0, -2] {
        let db = fresh_db();
        {
            let conn = db.lock().unwrap();
            seed_product(&conn); // COFFEE p1, qty 10
            conn.execute_batch(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
                 VALUES ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
                 INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 5, '2025-01-01T00:00:00.000Z');
                 PRAGMA ignore_check_constraints = ON;",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
                 VALUES ('r1', 'p2', 'p1', ?1)",
                [bad],
            )
            .unwrap();
        }
        let handler = InventoryStockHandler::new(db.clone());
        let r = handler.handle(&sale_event("CAKE", 2));
        assert!(
            r.is_err(),
            "quantity_required {bad} must refuse, got: {r:?}"
        );
        assert_eq!(
            inventory_qty(&db, "p1"),
            10,
            "a refused sale must not move ingredient stock"
        );
        assert_eq!(
            inventory_qty(&db, "p2"),
            5,
            "a refused sale must not move composite stock"
        );
    }
}

/// A product row that cannot decode is not an unknown SKU. The
/// lookup used to collapse every error into `None`, so a row whose
/// `product_type` could not be read as text took the
/// "product not found, skip the line" arm and the sale settled
/// with no deduction at all. Only a genuinely absent row may skip.
#[test]
fn handler_refuses_an_undecodable_product_row_rather_than_skipping_the_line() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        // A blob in the TEXT column: SQLite column affinity keeps
        // it a blob, so reading it as Option<String> fails. The
        // product_type CHECK must be bypassed to forge the row.
        conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        conn.execute(
            "UPDATE products SET product_type = x'00ff' WHERE id = 'p1'",
            [],
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let r = handler.handle(&sale_event("COFFEE", 3));
    assert!(
        r.is_err(),
        "an undecodable product row must refuse, got: {r:?}"
    );
    assert_eq!(
        inventory_qty(&db, "p1"),
        10,
        "a refused sale must not move stock"
    );
}

/// A database failure during the deduction UPDATE is not
/// "insufficient stock": collapsing the error into the no-row arm
/// refuses the sale (fail-closed) but mislabels an infrastructure
/// fault as a stock shortage, sending the operator to count
/// shelves instead of reading the real error. Both deduction arms
/// (simple product and BOM ingredient) must surface the cause.
#[test]
fn handler_surfaces_a_deduction_write_failure_rather_than_calling_it_insufficient_stock() {
    // Simple-product arm.
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        conn.execute_batch(
            "CREATE TRIGGER forbid_inventory_update
             BEFORE UPDATE ON inventory
             BEGIN SELECT RAISE(ABORT, 'forced inventory write failure'); END;",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("COFFEE", 3))
        .expect_err("a failed deduction write must refuse");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("forced inventory write failure"),
        "the refusal must name the real cause, got: {msg}"
    );
    assert_eq!(inventory_qty(&db, "p1"), 10);

    // BOM-ingredient arm.
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 5, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', 'p1', 2);
             CREATE TRIGGER forbid_inventory_update
             BEFORE UPDATE ON inventory
             BEGIN SELECT RAISE(ABORT, 'forced inventory write failure'); END;",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("CAKE", 1))
        .expect_err("a failed ingredient write must refuse");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("forced inventory write failure"),
        "the refusal must name the real cause, got: {msg}"
    );
    assert_eq!(inventory_qty(&db, "p1"), 10);
    assert_eq!(inventory_qty(&db, "p2"), 5);
}

/// The handler is constructed nowhere in production, so it must
/// keep classifying itself as an internal helper rather than
/// claiming a cross-module seam category it does not exercise
/// (scripts/handler-classification.json records the same fact).
#[test]
fn stock_handler_classifies_itself_as_an_internal_helper() {
    let handler = InventoryStockHandler::new(fresh_db());
    assert!(matches!(
        handler.handler_type(),
        HandlerType::InternalHelper
    ));
}

/// A poisoned database lock must refuse the deduction with the
/// lock failure named, not panic the handler or settle the sale
/// without deducting.
#[test]
fn handler_refuses_when_the_db_lock_is_poisoned() {
    let db = fresh_db();
    let poisoner = db.clone();
    let _ = std::thread::spawn(move || {
        let _guard = poisoner.lock().unwrap();
        panic!("poison the inventory db lock");
    })
    .join();
    let handler = InventoryStockHandler::new(db);
    let err = handler
        .handle(&sale_event("COFFEE", 1))
        .expect_err("a poisoned lock must refuse");
    assert!(
        format!("{err:#}").contains("db lock failed"),
        "the refusal must name the lock failure, got: {err:#}"
    );
}

/// If the recipe table itself cannot be read (schema drift, a
/// half-applied migration), the handler must refuse the deduction
/// rather than fall through to the simple-product arm: deducting
/// the composite while its ingredients stay untouched is the same
/// silent stock drift the undecodable-row refusal exists to stop,
/// one level up. Stock must be exactly where it started.
#[test]
fn handler_refuses_when_the_recipe_table_cannot_be_read() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE, qty 10
        conn.execute_batch("DROP TABLE product_recipes;").unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("COFFEE", 2))
        .expect_err("an unreadable recipe table must refuse");
    assert!(
        format!("{err:#}").contains("deduction failed"),
        "the refusal must surface as a failed deduction, got: {err:#}"
    );
    let conn = db.lock().unwrap();
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(qty, 10, "no stock may move when the recipe read fails");
}

/// Infrastructure failure must refuse, never settle or skip: if the
/// product lookup itself cannot be prepared (schema drift, a
/// half-applied migration), the line is not an unknown SKU — the
/// unknown-SKU arm skips with `Ok`, so collapsing a prepare failure
/// into that arm would settle the sale with nothing deducted.
#[test]
fn handler_refuses_when_the_product_lookup_cannot_be_prepared() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE products;")
            .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("COFFEE", 2))
        .expect_err("an unpreparable product lookup must refuse, not skip");
    assert!(
        format!("{err:#}").contains("deduction failed"),
        "the refusal must surface as a failed deduction, got: {err:#}"
    );
    assert_eq!(
        inventory_qty(&db, "p1"),
        10,
        "no stock may move when the product lookup cannot run"
    );
}

/// Same rule at the deduction write: if the UPDATE cannot even be
/// prepared (the inventory table is gone), both arms must surface
/// the infrastructure failure rather than reporting insufficient
/// stock or settling the sale.
#[test]
fn handler_refuses_when_the_deduction_update_cannot_be_prepared() {
    // Simple-product arm.
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE inventory;")
            .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("COFFEE", 2))
        .expect_err("an unpreparable deduction must refuse");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("deduction failed") && !msg.contains("insufficient stock"),
        "the refusal must name the infrastructure failure, got: {msg}"
    );

    // BOM-ingredient arm.
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', 'p1', 2);
             PRAGMA foreign_keys = OFF;
             DROP TABLE inventory;",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("CAKE", 1))
        .expect_err("an unpreparable ingredient deduction must refuse");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("deduction failed") && !msg.contains("insufficient stock"),
        "the refusal must name the infrastructure failure, got: {msg}"
    );
}

/// A deduction transaction that cannot begin must refuse: the
/// connection is already inside a transaction (another writer holds
/// it), so there is no atomic unit to deduct in. Settling anyway
/// would deduct outside any rollback boundary.
#[test]
fn handler_refuses_when_the_transaction_cannot_begin() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        conn.execute_batch("BEGIN;").unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("COFFEE", 2))
        .expect_err("a transaction that cannot begin must refuse");
    assert!(
        format!("{err:#}").to_lowercase().contains("transaction"),
        "the refusal must name the transaction failure, got: {err:#}"
    );
    {
        let conn = db.lock().unwrap();
        conn.execute_batch("ROLLBACK;").unwrap();
    }
    assert_eq!(inventory_qty(&db, "p1"), 10, "no stock may move");
}

/// Success may only be reported after the deduction commits. A
/// deferred foreign-key violation planted by a trigger makes the
/// UPDATE itself succeed and the COMMIT fail — exactly the shape
/// where swallowing the commit error would report a settled sale
/// whose deduction then rolled back, silently drifting stock.
#[test]
fn handler_refuses_when_the_deduction_cannot_commit() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE commit_fk_parent (id INTEGER PRIMARY KEY);
             CREATE TABLE commit_fk_child (
                 pid INTEGER REFERENCES commit_fk_parent(id)
                     DEFERRABLE INITIALLY DEFERRED
             );
             CREATE TRIGGER plant_deferred_fk_violation
             AFTER UPDATE ON inventory
             BEGIN INSERT INTO commit_fk_child VALUES (999); END;",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let err = handler
        .handle(&sale_event("COFFEE", 2))
        .expect_err("a deduction that cannot commit must refuse");
    assert!(
        format!("{err:#}").contains("transaction commit failed"),
        "the refusal must name the commit failure, got: {err:#}"
    );
    assert_eq!(
        inventory_qty(&db, "p1"),
        10,
        "a refused commit must roll the deduction back"
    );
}

/// A blank SKU is not a sale line identity: `Sku` is trimmed and
/// non-empty by construction and the checkout producer refuses a
/// blank line SKU at the door, so a `SaleCompleted` carrying one is
/// an incoherent event. It must not take the unknown-SKU arm — that
/// arm exists for a real SKU naming a non-inventory item, and
/// collapsing the two settles the deduction with nothing deducted
/// and no signal beyond a log line. Same refusal shape as the
/// non-positive quantity guard, and the whole transaction rolls
/// back, including a valid line deducted before the blank one.
#[test]
fn handler_refuses_a_blank_sale_line_sku() {
    for bad_sku in ["", "   "] {
        let db = fresh_db();
        {
            let conn = db.lock().unwrap();
            seed_product(&conn); // COFFEE p1, qty 10
        }
        let handler = InventoryStockHandler::new(db.clone());
        let err = handler
            .handle(&sale_event(bad_sku, 2))
            .expect_err("a blank sale line SKU must refuse, not skip");
        assert!(
            format!("{err:#}").contains("must not be empty"),
            "the refusal must name the blank SKU, got: {err:#}"
        );
        assert_eq!(
            inventory_qty(&db, "p1"),
            10,
            "a refused sale must not move stock"
        );
    }

    // A blank line after a valid one refuses the whole deduction:
    // the valid line's decrement rolls back with it.
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
    }
    let handler = InventoryStockHandler::new(db.clone());
    let mut event = sale_event("COFFEE", 3);
    event
        .line_items
        .push(kasirmu_core::events::SaleCompletedLine {
            sku: "  ".into(),
            qty: 1,
            unit_price_minor: 350,
            tax_minor: 0,
            tax_rate_id: None,
        });
    handler
        .handle(&event)
        .expect_err("a blank line must refuse the whole deduction");
    assert_eq!(
        inventory_qty(&db, "p1"),
        10,
        "the valid line must roll back with the refused blank line"
    );
}

/// A padded or control-bearing SKU is the same incoherent identity
/// one step on from blank: `Sku` trims on construction and no
/// producer pads or embeds a control in an identity it minted, so
/// `" COFFEE "` / `"COF\tFEE"` can never exact-match the stored
/// `COFFEE` row. Before this guard such a line took the unknown-SKU
/// arm and settled with nothing deducted — silent stock drift for a
/// product that plainly exists. It must refuse (never trim into the
/// row it almost names), naming the SKU, and roll the whole
/// deduction back, including a valid line deducted before it.
/// Interior plain space is deliberately NOT refused: `Sku` permits
/// it, so a stored SKU carrying one can exact-match and deduct.
#[test]
fn handler_refuses_a_padded_or_control_bearing_sale_line_sku() {
    for bad_sku in [
        " COFFEE",
        "COFFEE ",
        " COFFEE ",
        "\tCOFFEE",
        "COF\tFEE",
        "COF\u{7}FEE",
    ] {
        let db = fresh_db();
        {
            let conn = db.lock().unwrap();
            seed_product(&conn); // COFFEE p1, qty 10
        }
        let handler = InventoryStockHandler::new(db.clone());
        let err = handler
            .handle(&sale_event(bad_sku, 2))
            .expect_err("a padded/control sale line SKU must refuse, not skip");
        assert!(
            format!("{err:#}").contains("sku"),
            "the refusal must name the garbled SKU field for {bad_sku:?}, got: {err:#}"
        );
        assert_eq!(
            inventory_qty(&db, "p1"),
            10,
            "a refused sale for {bad_sku:?} must not move stock"
        );
    }

    // A garbled line after a valid one refuses the whole deduction:
    // the valid line's decrement rolls back with it.
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
    }
    let handler = InventoryStockHandler::new(db.clone());
    let mut event = sale_event("COFFEE", 3);
    event
        .line_items
        .push(kasirmu_core::events::SaleCompletedLine {
            sku: " COFFEE ".into(),
            qty: 1,
            unit_price_minor: 350,
            tax_minor: 0,
            tax_rate_id: None,
        });
    handler
        .handle(&event)
        .expect_err("a padded line must refuse the whole deduction");
    assert_eq!(
        inventory_qty(&db, "p1"),
        10,
        "the valid line must roll back with the refused padded line"
    );
}

/// A blank, padded, or control-bearing `ingredient_product_id` is a
/// corrupt recipe identity, not a stock shortage. Product ids are
/// minted unpadded with no controls, so `" p1 "` can never
/// exact-match the ingredient row it almost names. Before this guard
/// the deduction UPDATE simply found no inventory row and refused as
/// "insufficient stock for SKU CAKE" — naming the PARENT, because the
/// LEFT JOIN yields no ingredient SKU to name — so the operator
/// restocks the composite forever while the recipe corruption stays
/// invisible and the sale never settles. The refusal must name
/// `ingredient_product_id` itself, and roll the whole deduction
/// back, including a valid line deducted before the garbled recipe.
#[test]
fn handler_refuses_a_blank_or_padded_ingredient_product_id() {
    for bad_id in ["", "   ", " p1", "p1 ", " p1 ", "p\u{7}1"] {
        let db = fresh_db();
        {
            let conn = db.lock().unwrap();
            seed_product(&conn); // COFFEE p1, qty 10
            conn.execute_batch(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
                 VALUES ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
                 INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 5, '2025-01-01T00:00:00.000Z');",
            )
            .unwrap();
            // Forge the corrupt recipe row the way a restored or
            // externally edited database would carry it: the FK to
            // products(id) is the write-side invariant, and this
            // handler already distrusts stored recipe rows (the
            // quantity_required guard) for the same reason.
            conn.execute("PRAGMA foreign_keys = OFF", []).unwrap();
            conn.execute(
                "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
                 VALUES ('r1', 'p2', ?1, 1)",
                rusqlite::params![bad_id],
            )
            .unwrap();
            conn.execute("PRAGMA foreign_keys = ON", []).unwrap();
        }
        let handler = InventoryStockHandler::new(db.clone());
        let err = handler
            .handle(&sale_event("CAKE", 1))
            .expect_err("a garbled ingredient id must refuse the deduction");
        let msg = format!("{err:#}");
        assert!(
            msg.contains("ingredient_product_id"),
            "the refusal must name the garbled ingredient_product_id for {bad_id:?}, got: {msg}"
        );
        assert!(
            !msg.contains("insufficient stock"),
            "a garbled ingredient id is not a shortage for {bad_id:?}, got: {msg}"
        );
        assert_eq!(
            inventory_qty(&db, "p1"),
            10,
            "a refused sale for {bad_id:?} must not move ingredient stock"
        );
        assert_eq!(
            inventory_qty(&db, "p2"),
            5,
            "a refused sale for {bad_id:?} must not move composite stock"
        );
    }

    // A garbled recipe after a valid line refuses the whole
    // deduction: the valid line's decrement rolls back with it.
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, qty 10
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 5, '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();
        conn.execute("PRAGMA foreign_keys = OFF", []).unwrap();
        conn.execute(
            "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', ' p1 ', 1)",
            [],
        )
        .unwrap();
        conn.execute("PRAGMA foreign_keys = ON", []).unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let mut event = sale_event("COFFEE", 3);
    event
        .line_items
        .push(kasirmu_core::events::SaleCompletedLine {
            sku: "CAKE".into(),
            qty: 1,
            unit_price_minor: 1000,
            tax_minor: 0,
            tax_rate_id: None,
        });
    handler
        .handle(&event)
        .expect_err("a garbled ingredient id must refuse the whole deduction");
    assert_eq!(
        inventory_qty(&db, "p1"),
        10,
        "the valid line must roll back with the refused garbled recipe"
    );
}

/// Stock-ledger conservation over a generated sale sequence: the
/// handler promises (handlers.rs) that each event deducts inside one
/// transaction, that the `qty >= ?1` guard refuses any line the shelf
/// cannot cover, and that a BOM line deducts `qty * quantity_required`
/// per ingredient instead of the composite. So over any sequence of
/// mixed simple/BOM/shared-ingredient events — duplicate lines and
/// oversells included — on-hand must equal initial minus exactly the
/// accepted deductions, a refused event must move nothing (atomic
/// rollback, not partial deduction), and no row may go negative.
///
/// Deterministic seeded LCG instead of proptest: this crate carries no
/// proptest dev-dependency (see Cargo.toml note), and 128 generated
/// events keep the runtime bounded with no new dependency.
#[test]
fn generated_sale_sequence_conserves_stock_and_refuses_atomically() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
                ('coffee', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('burger', 'BURGER', 'Cheeseburger', 500, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('bun', 'BUN', 'Burger Bun', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('patty', 'PATTY', 'Beef Patty', 200, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('cheese', 'CHEESE', 'Cheese Slice', 50, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES
                ('coffee', 90, '2025-01-01T00:00:00.000Z'),
                ('bun', 120, '2025-01-01T00:00:00.000Z'),
                ('patty', 90, '2025-01-01T00:00:00.000Z'),
                ('cheese', 180, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required, unit) VALUES
                ('r1', 'burger', 'bun', 1, 'pcs'),
                ('r2', 'burger', 'patty', 1, 'pcs'),
                ('r3', 'burger', 'cheese', 2, 'pcs');",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());

    // Model on-hand in [coffee, bun, patty, cheese] order. BURGER has
    // no inventory row: its stock is its recipe (1 bun, 1 patty,
    // 2 cheese), and CHEESE/BUN are also sold directly, so shared
    // ingredients are contended by both arms.
    let initial = [90_i64, 120, 90, 180];
    let mut model = initial;
    let mut accepted_deductions = [0_i64; 4];
    let (mut accepted, mut refused) = (0_u32, 0_u32);

    let mut state: u64 = 0x5eed_1823_c0ff_ee01;
    let mut next = move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        state >> 33
    };

    for event_no in 0..128 {
        let line_count = 1 + (next() % 3) as usize;
        let mut lines = Vec::new();
        let mut deduction = [0_i64; 4];
        for _ in 0..line_count {
            // Mostly small sales; roughly one line in eleven oversells
            // so refusals interleave with acceptances all run long.
            let qty = if next() % 11 == 0 {
                40 + (next() % 20) as i64
            } else {
                1 + (next() % 4) as i64
            };
            let (sku, per_unit): (&str, [i64; 4]) = match next() % 4 {
                0 => ("COFFEE", [1, 0, 0, 0]),
                1 => ("BURGER", [0, 1, 1, 2]),
                2 => ("CHEESE", [0, 0, 0, 1]),
                _ => ("BUN", [0, 1, 0, 0]),
            };
            for i in 0..4 {
                deduction[i] += per_unit[i] * qty;
            }
            lines.push(kasirmu_core::events::SaleCompletedLine {
                sku: sku.into(),
                qty,
                unit_price_minor: 100,
                tax_minor: 0,
                tax_rate_id: None,
            });
        }
        let event = SaleCompleted {
            sale_id: format!("sale-gen-{event_no}"),
            store_id: None,
            line_items: lines,
            total_minor: 0,
            currency: "USD".into(),
            customer_id: None,
        };

        let coverable = (0..4).all(|i| deduction[i] <= model[i]);
        let result = handler.handle(&event);
        if coverable {
            result.unwrap_or_else(|e| {
                panic!("event {event_no}: coverable deduction {deduction:?} from {model:?} refused: {e}")
            });
            accepted += 1;
            for i in 0..4 {
                model[i] -= deduction[i];
                accepted_deductions[i] += deduction[i];
            }
        } else {
            assert!(
                result.is_err(),
                "event {event_no}: deduction {deduction:?} exceeds on-hand {model:?} but was accepted"
            );
            refused += 1;
        }

        // After every event the ledger must match the model exactly:
        // accepted events deduct in full, refused events move nothing.
        for (i, id) in ["coffee", "bun", "patty", "cheese"].iter().enumerate() {
            let on_hand = inventory_qty(&db, id);
            assert_eq!(
                on_hand, model[i],
                "event {event_no}: {id} on-hand diverged from conservation model"
            );
            assert!(on_hand >= 0, "event {event_no}: {id} went negative");
        }
    }

    assert!(
        accepted >= 20,
        "sequence must exercise acceptances, got {accepted}"
    );
    assert!(
        refused >= 5,
        "sequence must exercise refusals, got {refused}"
    );
    for i in 0..4 {
        assert_eq!(
            initial[i] - model[i],
            accepted_deductions[i],
            "conservation: initial - final must equal accepted deductions"
        );
    }
}

fn stock_summary_qty(db: &Arc<Mutex<Connection>>, item_id: &str) -> i64 {
    let conn = db.lock().unwrap();
    conn.query_row(
        "SELECT qty FROM stock_summary WHERE item_id = ?1",
        [item_id],
        |x| x.get(0),
    )
    .unwrap()
}

/// Mutation survivor (Coding Agent #3, 2026-12-28): flipping either
/// arm's `stock_summary` update from `qty - ?1` to `qty + ?1` left
/// every test green — the summary rows were seeded in fixtures but
/// never asserted. `stock_summary` is a derived cache, but readers
/// see it between rebuilds, so a sign flip would report stock
/// growing with every sale until the next rebuild. Both arms must
/// move the summary by exactly the deducted quantity, and the BOM
/// composite's own summary row must not move at all.
#[test]
fn handler_moves_stock_summary_by_the_deducted_quantity_in_both_arms() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1: inventory 10, summary 10
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
                ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('p3', 'FLOUR', 'Flour', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES
                ('p2', 5, '2025-01-01T00:00:00.000Z'),
                ('p3', 50, '2025-01-01T00:00:00.000Z');
             INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES
                ('p2', '01926b3a-0000-7000-8000-000000000001', 5, '2025-01-01T00:00:00.000Z'),
                ('p3', '01926b3a-0000-7000-8000-000000000001', 50, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', 'p3', 2);",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let event = SaleCompleted {
        sale_id: "sale-summary-1".into(),
        store_id: None,
        line_items: vec![
            kasirmu_core::events::SaleCompletedLine {
                sku: "COFFEE".into(),
                qty: 3,
                unit_price_minor: 350,
                tax_minor: 0,
                tax_rate_id: None,
            },
            kasirmu_core::events::SaleCompletedLine {
                sku: "CAKE".into(),
                qty: 4,
                unit_price_minor: 1000,
                tax_minor: 0,
                tax_rate_id: None,
            },
        ],
        total_minor: 5050,
        currency: "USD".into(),
        customer_id: None,
    };
    handler.handle(&event).unwrap();

    // Simple arm: summary tracks the deduction, not its negation.
    assert_eq!(inventory_qty(&db, "p1"), 7);
    assert_eq!(stock_summary_qty(&db, "p1"), 7);
    // BOM arm: 4 cakes x 2 flour = 8 off the ingredient summary;
    // the composite's own rows are untouched.
    assert_eq!(inventory_qty(&db, "p3"), 42);
    assert_eq!(stock_summary_qty(&db, "p3"), 42);
    assert_eq!(inventory_qty(&db, "p2"), 5);
    assert_eq!(stock_summary_qty(&db, "p2"), 5);
}

/// Mutation survivor (Coding Agent #3, 2026-12-28): tightening the
/// BOM arm's guard from `qty >= ?1` to `qty > ?1` left every test
/// green — no fixture sold a recipe down to exactly zero ingredient
/// stock (the simple arm's exact boundary is covered by the
/// generated-sequence test, the BOM arm's was not). Selling the last
/// ingredient unit is a legitimate sale, not a shortage; the next
/// one is.
#[test]
fn handler_deducts_a_bom_ingredient_down_to_exactly_zero() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
                ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('p3', 'FLOUR', 'Flour', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES
                ('p2', 5, '2025-01-01T00:00:00.000Z'),
                ('p3', 6, '2025-01-01T00:00:00.000Z');
             INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
             VALUES ('p3', '01926b3a-0000-7000-8000-000000000001', 6, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', 'p3', 3);",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());

    // 2 cakes x 3 flour = exactly the 6 on hand: must settle at zero.
    handler.handle(&sale_event("CAKE", 2)).unwrap();
    assert_eq!(inventory_qty(&db, "p3"), 0);
    assert_eq!(stock_summary_qty(&db, "p3"), 0);

    // The next cake is a genuine shortage and moves nothing. It is a
    // distinct sale, so it carries its own sale_id — reusing the
    // first sale's id would (correctly) read as a replay.
    let mut next_cake = sale_event("CAKE", 1);
    next_cake.sale_id = "sale-coverage-next".into();
    let err = handler
        .handle(&next_cake)
        .expect_err("selling past zero ingredient stock must refuse");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("insufficient stock for SKU FLOUR"),
        "past-zero BOM sale must refuse as insufficient stock, got: {msg}"
    );
    assert_eq!(inventory_qty(&db, "p3"), 0);
    assert_eq!(stock_summary_qty(&db, "p3"), 0);
}

fn stock_summary_qty_at(db: &Arc<Mutex<Connection>>, item_id: &str, location_id: &str) -> i64 {
    let conn = db.lock().unwrap();
    conn.query_row(
        "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
        [item_id, location_id],
        |x| x.get(0),
    )
    .unwrap()
}

/// Conservation across locations: `stock_summary` is keyed by
/// (item_id, location_id), so a location-less sale deduction must move
/// exactly ONE summary row — the canonical default location, the same
/// rule the sync complete-sale applier follows for a payload with no
/// location. An unscoped `WHERE item_id = ?` update deducts the sold
/// quantity from EVERY location row: with 5 at the default and 45 at a
/// second branch, a 2-unit sale left SUM(stock_summary) at 46 against
/// `inventory` 48, silently destroying 2 units per extra location (and
/// driving a thin location negative, as the summary has no qty CHECK).
/// Both arms share the shape, so both are pinned here.
#[test]
fn handler_deducts_stock_summary_at_one_location_only() {
    const DEFAULT_LOC: &str = "01926b3a-0000-7000-8000-000000000001";
    const BRANCH_LOC: &str = "01926b3a-0000-7000-8000-000000000002";
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
                ('p1', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('p3', 'FLOUR', 'Flour', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES
                ('p1', 50, '2025-01-01T00:00:00.000Z'),
                ('p2', 5, '2025-01-01T00:00:00.000Z'),
                ('p3', 50, '2025-01-01T00:00:00.000Z');
             INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES
                ('p1', '01926b3a-0000-7000-8000-000000000001', 5, '2025-01-01T00:00:00.000Z'),
                ('p1', '01926b3a-0000-7000-8000-000000000002', 45, '2025-01-01T00:00:00.000Z'),
                ('p3', '01926b3a-0000-7000-8000-000000000001', 5, '2025-01-01T00:00:00.000Z'),
                ('p3', '01926b3a-0000-7000-8000-000000000002', 45, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
             VALUES ('r1', 'p2', 'p3', 2);",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());

    // Simple arm: 2 coffees off the aggregate and the default row only.
    handler.handle(&sale_event("COFFEE", 2)).unwrap();
    assert_eq!(inventory_qty(&db, "p1"), 48);
    assert_eq!(stock_summary_qty_at(&db, "p1", DEFAULT_LOC), 3);
    assert_eq!(
        stock_summary_qty_at(&db, "p1", BRANCH_LOC),
        45,
        "the branch row must not be deducted for a location-less sale"
    );

    // BOM arm: 2 cakes x 2 flour = 4 off the ingredient, same scoping.
    // Distinct sale_id: this is a second sale, not a redelivery.
    let mut cake_sale = sale_event("CAKE", 2);
    cake_sale.sale_id = "sale-coverage-cake".into();
    handler.handle(&cake_sale).unwrap();
    assert_eq!(inventory_qty(&db, "p3"), 46);
    assert_eq!(stock_summary_qty_at(&db, "p3", DEFAULT_LOC), 1);
    assert_eq!(
        stock_summary_qty_at(&db, "p3", BRANCH_LOC),
        45,
        "the branch ingredient row must not be deducted either"
    );
}

/// Replay dedupe: `SaleCompleted` can be delivered more than once
/// (retries/recovery — the loyalty earn path documents and guards
/// exactly this), so the same sale_id handled twice must deduct
/// ONCE. Without a receipt the second delivery deducts inventory
/// and the canonical stock_summary row again: one 2-unit sale
/// leaves 6 of 10, silently destroying 2 units. A DISTINCT sale_id
/// must still deduct, and a REFUSED sale must not be receipted —
/// its retry after restock has to settle.
#[test]
fn handler_replaying_the_same_sale_deducts_once() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, inventory 10, summary 10
    }
    let handler = InventoryStockHandler::new(db.clone());
    let mut event = sale_event("COFFEE", 2);
    event.sale_id = "sale-replay-1".into();

    handler.handle(&event).unwrap();
    assert_eq!(inventory_qty(&db, "p1"), 8);
    assert_eq!(stock_summary_qty(&db, "p1"), 8);

    // Exact redelivery: no second deduction on either surface.
    handler.handle(&event).unwrap();
    assert_eq!(
        inventory_qty(&db, "p1"),
        8,
        "a replayed SaleCompleted must not deduct inventory twice"
    );
    assert_eq!(
        stock_summary_qty(&db, "p1"),
        8,
        "a replayed SaleCompleted must not deduct stock_summary twice"
    );

    // A distinct sale still deducts.
    let mut other = sale_event("COFFEE", 3);
    other.sale_id = "sale-replay-2".into();
    handler.handle(&other).unwrap();
    assert_eq!(inventory_qty(&db, "p1"), 5);
    assert_eq!(stock_summary_qty(&db, "p1"), 5);

    // A refused sale is not receipted: oversell refuses, then the
    // same sale_id at a satisfiable quantity settles.
    let mut refused = sale_event("COFFEE", 99);
    refused.sale_id = "sale-replay-3".into();
    assert!(handler.handle(&refused).is_err());
    refused.line_items[0].qty = 1;
    handler.handle(&refused).unwrap();
    assert_eq!(inventory_qty(&db, "p1"), 4);
    assert_eq!(stock_summary_qty(&db, "p1"), 4);
}

/// A blank sale_id names no sale, so it cannot carry a dedupe
/// receipt: keying one on "" would suppress every later blank-id
/// sale as a redelivery, and deducting without a receipt reopens
/// the replay hole. Refuse it like the incoherent line identities.
#[test]
fn handler_refuses_a_blank_sale_id() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn);
    }
    let handler = InventoryStockHandler::new(db.clone());
    for bad in ["", " sale-1", "sale-1 ", "sale\u{7}1"] {
        let mut event = sale_event("COFFEE", 2);
        event.sale_id = bad.into();
        assert!(
            handler.handle(&event).is_err(),
            "blank/padded/control sale_id {bad:?} must refuse"
        );
    }
    assert_eq!(inventory_qty(&db, "p1"), 10, "nothing may deduct");
    assert_eq!(stock_summary_qty(&db, "p1"), 10);
}

/// Conservation when the canonical summary row cannot absorb the
/// deduction: the location-less sale deducts `stock_summary` at the
/// canonical default location only, and when that location is bound
/// without `allow_negative_stock` the
/// `stock_summary_qty_nonnegative_update` trigger refuses to drive
/// its thin row below zero — even though branch stock makes the
/// aggregate `inventory` row cover the sale. That refusal must
/// refuse the WHOLE deduction: swallowing it (`.ok()`) settled the
/// sale with `inventory` deducted and SUM(stock_summary) unmoved,
/// so the two surfaces diverged by the sold quantity and the
/// summary readers (the authoritative per-location stock) kept
/// offering units already sold. Both arms share the shape, so both
/// are pinned, and the refused sale must not be receipted: after a
/// branch-to-canonical transfer the same sale_id settles.
#[test]
fn handler_refuses_when_canonical_summary_cannot_absorb_the_deduction() {
    const DEFAULT_LOC: &str = "01926b3a-0000-7000-8000-000000000001";
    const BRANCH_LOC: &str = "01926b3a-0000-7000-8000-000000000002";
    for (sku, item_id) in [("COFFEE", "p1"), ("CAKE", "p3")] {
        let db = fresh_db();
        {
            let conn = db.lock().unwrap();
            conn.execute_batch(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
                    ('p1', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                    ('p2', 'CAKE', 'Cake', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                    ('p3', 'FLOUR', 'Flour', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
                 INSERT INTO inventory (product_id, qty, updated_at) VALUES
                    ('p1', 46, '2025-01-01T00:00:00.000Z'),
                    ('p2', 5, '2025-01-01T00:00:00.000Z'),
                    ('p3', 46, '2025-01-01T00:00:00.000Z');
                 INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES
                    ('p1', '01926b3a-0000-7000-8000-000000000001', 1, '2025-01-01T00:00:00.000Z'),
                    ('p1', '01926b3a-0000-7000-8000-000000000002', 45, '2025-01-01T00:00:00.000Z'),
                    ('p3', '01926b3a-0000-7000-8000-000000000001', 1, '2025-01-01T00:00:00.000Z'),
                    ('p3', '01926b3a-0000-7000-8000-000000000002', 45, '2025-01-01T00:00:00.000Z');
                 INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required)
                 VALUES ('r1', 'p2', 'p3', 2);
                 INSERT OR IGNORE INTO workspace_types (key, name) VALUES ('retail', 'Retail POS');
                 INSERT OR IGNORE INTO locations (id, name) VALUES ('loc-thin', 'Thin Site');
                 INSERT INTO workspace_instances (id, type_key, location_id, name)
                 VALUES ('ws-thin', 'retail', 'loc-thin', 'Thin');
                 INSERT INTO workspace_inventory_locations
                     (id, instance_id, location_id, is_primary, allow_negative_stock, sort_order)
                 VALUES ('wil-thin', 'ws-thin', '01926b3a-0000-7000-8000-000000000001', 1, 0, 0);",
            )
            .unwrap();
        }
        let handler = InventoryStockHandler::new(db.clone());
        // COFFEE 2 deducts 2 from p1; CAKE 1 deducts 1 x 2 flour
        // from p3. Either way the canonical row holds only 1.
        let qty = if sku == "COFFEE" { 2 } else { 1 };
        let mut event = sale_event(sku, qty);
        event.sale_id = format!("sale-thin-{sku}");
        assert!(
            handler.handle(&event).is_err(),
            "{sku}: a summary refusal must refuse the whole deduction"
        );
        assert_eq!(
            inventory_qty(&db, item_id),
            46,
            "{sku}: refused deduction must roll inventory back"
        );
        assert_eq!(stock_summary_qty_at(&db, item_id, DEFAULT_LOC), 1);
        assert_eq!(stock_summary_qty_at(&db, item_id, BRANCH_LOC), 45);

        // Transfer 4 branch -> canonical (SUM conserved), then the
        // same sale_id must settle: the refusal receipted nothing.
        {
            let conn = db.lock().unwrap();
            conn.execute(
                "UPDATE stock_summary SET qty = qty + 4 WHERE item_id = ?1 AND location_id = ?2",
                rusqlite::params![item_id, DEFAULT_LOC],
            )
            .unwrap();
            conn.execute(
                "UPDATE stock_summary SET qty = qty - 4 WHERE item_id = ?1 AND location_id = ?2",
                rusqlite::params![item_id, BRANCH_LOC],
            )
            .unwrap();
        }
        handler.handle(&event).unwrap();
        assert_eq!(inventory_qty(&db, item_id), 44, "{sku}: retry deducts");
        assert_eq!(stock_summary_qty_at(&db, item_id, DEFAULT_LOC), 3);
        assert_eq!(stock_summary_qty_at(&db, item_id, BRANCH_LOC), 41);
    }
}

/// An empty `SaleCompleted` names no deduction, so it must not
/// settle — and above all must not be receipted. Receipting it
/// poisons the sale_id: the real delivery of that sale (the one
/// carrying lines) then reads as a replay and is ignored, so the
/// stock is never deducted while every delivery reports success.
/// Refuse the empty event like the other incoherent identities,
/// leaving the sale_id free to settle when its lines arrive.
#[test]
fn handler_refuses_an_empty_sale_without_receipting_it() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, inventory 10, summary 10
    }
    let handler = InventoryStockHandler::new(db.clone());
    let mut empty = sale_event("COFFEE", 2);
    empty.sale_id = "sale-empty-1".into();
    empty.line_items.clear();
    assert!(
        handler.handle(&empty).is_err(),
        "a SaleCompleted with no line items must refuse, not settle"
    );
    assert_eq!(inventory_qty(&db, "p1"), 10, "nothing may deduct");
    assert_eq!(stock_summary_qty(&db, "p1"), 10);

    // The same sale_id carrying its lines still settles: the
    // refused empty delivery receipted nothing.
    let mut real = sale_event("COFFEE", 2);
    real.sale_id = "sale-empty-1".into();
    handler.handle(&real).unwrap();
    assert_eq!(inventory_qty(&db, "p1"), 8);
    assert_eq!(stock_summary_qty(&db, "p1"), 8);
}

/// Same sale_id, different lines: that is not a redelivery, it is
/// two different sales claiming one identity (or one sale amended
/// in flight). Settling it as a replay no-op silently keeps the
/// FIRST deduction and reports success for the second, so stock
/// drifts by the difference with no error anywhere — the sync
/// appliers refuse this shape as a conflict for the same reason.
/// An exact redelivery must still settle as a no-op, and the
/// refused mismatch must not disturb the original receipt: the
/// exact redelivery still settles afterwards.
#[test]
fn handler_refuses_a_redelivery_with_different_lines() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, inventory 10, summary 10
    }
    let handler = InventoryStockHandler::new(db.clone());
    let mut event = sale_event("COFFEE", 2);
    event.sale_id = "sale-diff-1".into();
    handler.handle(&event).unwrap();
    assert_eq!(inventory_qty(&db, "p1"), 8);
    assert_eq!(stock_summary_qty(&db, "p1"), 8);

    // Exact redelivery: still a no-op.
    handler.handle(&event).unwrap();
    assert_eq!(inventory_qty(&db, "p1"), 8);

    // Same identity, larger quantity: refuse, deduct nothing more.
    let mut bigger = sale_event("COFFEE", 3);
    bigger.sale_id = "sale-diff-1".into();
    assert!(
        handler.handle(&bigger).is_err(),
        "a redelivery carrying different lines must refuse, not settle as a replay"
    );
    assert_eq!(inventory_qty(&db, "p1"), 8);
    assert_eq!(stock_summary_qty(&db, "p1"), 8);

    // Same identity, different SKU: refuse too.
    let mut other_sku = sale_event("TEA", 2);
    other_sku.sale_id = "sale-diff-1".into();
    assert!(handler.handle(&other_sku).is_err());
    assert_eq!(inventory_qty(&db, "p1"), 8);

    // The original receipt is intact: exact redelivery still settles.
    handler.handle(&event).unwrap();
    assert_eq!(inventory_qty(&db, "p1"), 8);
    assert_eq!(stock_summary_qty(&db, "p1"), 8);
}

/// Replay identity is the DEDUCTION, not the line spelling: the same
/// sale redelivered with its lines reordered, or with one SKU's
/// quantity split across lines differently, deducts exactly the same
/// stock per SKU. A producer rebuilding the event on retry (lines
/// re-queried without an ORDER BY, split lines merged) must still
/// settle as a replay no-op. The receipt named lines in delivery
/// order, so such a redelivery refused as "different lines" forever,
/// even though stock was already correctly deducted. A redelivery
/// whose per-SKU totals really differ must still refuse.
#[test]
fn handler_replay_with_reordered_or_resplit_lines_deducts_once() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, inventory 10, summary 10
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('p2', 'TEA', 'Tea', 200, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p2', 10, '2025-01-01T00:00:00.000Z');
             INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
             VALUES ('p2', '01926b3a-0000-7000-8000-000000000001', 10, '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let line = |sku: &str, qty: i64| kasirmu_core::events::SaleCompletedLine {
        sku: sku.into(),
        qty,
        unit_price_minor: 100,
        tax_minor: 0,
        tax_rate_id: None,
    };
    let mut event = sale_event("COFFEE", 2);
    event.sale_id = "sale-replay-resplit".into();
    event.line_items = vec![line("COFFEE", 2), line("TEA", 1), line("COFFEE", 1)];
    handler.handle(&event).unwrap();
    assert_eq!(inventory_qty(&db, "p1"), 7);
    assert_eq!(inventory_qty(&db, "p2"), 9);

    // Same per-SKU totals, reordered and re-split: a replay, not a
    // conflict, and no second deduction on either surface.
    let mut redelivery = event.clone();
    redelivery.line_items = vec![line("TEA", 1), line("COFFEE", 3)];
    handler
        .handle(&redelivery)
        .expect("a redelivery with the same per-SKU totals must settle as a replay");
    assert_eq!(inventory_qty(&db, "p1"), 7);
    assert_eq!(stock_summary_qty(&db, "p1"), 7);
    assert_eq!(inventory_qty(&db, "p2"), 9);
    assert_eq!(stock_summary_qty(&db, "p2"), 9);

    // A genuinely different total under the same identity still
    // refuses and moves nothing.
    let mut different = event.clone();
    different.line_items = vec![line("TEA", 1), line("COFFEE", 4)];
    assert!(
        handler.handle(&different).is_err(),
        "a redelivery with different per-SKU totals must refuse"
    );
    assert_eq!(inventory_qty(&db, "p1"), 7);
    assert_eq!(inventory_qty(&db, "p2"), 9);
}

/// Boundary conservation for the simple arm, split/merge invariant:
/// a sale whose lines sum to EXACTLY the on-hand quantity settles at
/// zero on both surfaces, however the total is split across lines —
/// the last unit on the shelf is sellable, not a shortage. The BOM
/// arm's exact-zero boundary is pinned above; the simple arm's was
/// reached only incidentally, mid-sequence, by the generated-sequence
/// test (which seeds no `stock_summary` rows, so the summary landing
/// on exactly zero was asserted nowhere for this arm). One unit past
/// zero must still refuse and move nothing.
#[test]
fn handler_simple_sale_split_to_exactly_on_hand_settles_at_zero() {
    // (on-hand, line splits that each sum to exactly on-hand)
    let cases: &[(i64, &[&[i64]])] = &[
        (1, &[&[1]]),
        (7, &[&[7], &[3, 4], &[1, 1, 5]]),
        (10, &[&[10], &[4, 6], &[1, 2, 3, 4], &[9, 1]]),
    ];
    for (case_no, (initial, splits)) in cases.iter().enumerate() {
        for (split_no, split) in splits.iter().enumerate() {
            assert_eq!(
                split.iter().sum::<i64>(),
                *initial,
                "fixture split {split:?} must sum to on-hand {initial}"
            );
            let db = fresh_db();
            {
                let conn = db.lock().unwrap();
                conn.execute_batch(&format!(
                    "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
                     VALUES ('p1', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
                     INSERT INTO inventory (product_id, qty, updated_at)
                     VALUES ('p1', {initial}, '2025-01-01T00:00:00.000Z');
                     INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
                     VALUES ('p1', '01926b3a-0000-7000-8000-000000000001', {initial}, '2025-01-01T00:00:00.000Z');"
                ))
                .unwrap();
            }
            let handler = InventoryStockHandler::new(db.clone());
            let mut event = sale_event("COFFEE", *initial);
            event.sale_id = format!("sale-exact-zero-{case_no}-{split_no}");
            event.line_items = split
                .iter()
                .map(|qty| kasirmu_core::events::SaleCompletedLine {
                    sku: "COFFEE".into(),
                    qty: *qty,
                    unit_price_minor: 350,
                    tax_minor: 0,
                    tax_rate_id: None,
                })
                .collect();
            handler.handle(&event).unwrap_or_else(|e| {
                panic!("on-hand {initial} split {split:?} must settle at zero, refused: {e:#}")
            });
            assert_eq!(
                inventory_qty(&db, "p1"),
                0,
                "on-hand {initial} split {split:?}: inventory must land on exactly zero"
            );
            assert_eq!(
                stock_summary_qty(&db, "p1"),
                0,
                "on-hand {initial} split {split:?}: summary must land on exactly zero"
            );

            // One unit past zero is a genuine shortage: refuse, and
            // neither surface moves (no negative stock, ever).
            let mut past_zero = sale_event("COFFEE", 1);
            past_zero.sale_id = format!("sale-past-zero-{case_no}-{split_no}");
            let err = handler
                .handle(&past_zero)
                .expect_err("selling past zero must refuse");
            assert!(
                format!("{err:#}").contains("insufficient stock for SKU COFFEE"),
                "past-zero sale must refuse as insufficient stock, got: {err:#}"
            );
            assert_eq!(inventory_qty(&db, "p1"), 0);
            assert_eq!(stock_summary_qty(&db, "p1"), 0);
        }
    }
}

/// Cross-arm contention conservation: an ingredient contended by a
/// BOM line and a direct line in the SAME sale must be charged once
/// against one on-hand pool. Each arm alone fits here (4 burgers need
/// 8 cheese, the direct line needs 3, on-hand is 10), so a handler
/// that checked either arm against the pre-sale quantity — or
/// committed the earlier lines before the short one — would settle
/// 11 cheese against 10 on the shelf. The refusal must roll every
/// earlier deduction back on BOTH surfaces (inventory and
/// stock_summary) and receipt nothing, so the same sale_id at a
/// satisfiable direct quantity settles, landing the contended
/// ingredient on exactly zero; its exact redelivery is then a replay
/// no-op, not a second deduction. The generated-sequence test
/// contends burger/direct lines on inventory only (it seeds no
/// summary rows) and never retries a refused identity.
#[test]
fn handler_refuses_cross_arm_contention_atomically_and_retry_settles_to_zero() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        seed_product(&conn); // COFFEE p1, inventory 10, summary 10
        conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
                ('p-burger', 'BURGER', 'Burger', 500, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('p-cheese', 'CHEESE', 'Cheese Slice', 50, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('p-bun', 'BUN', 'Burger Bun', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES
                ('p-cheese', 10, '2025-01-01T00:00:00.000Z'),
                ('p-bun', 10, '2025-01-01T00:00:00.000Z');
             INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES
                ('p-cheese', '01926b3a-0000-7000-8000-000000000001', 10, '2025-01-01T00:00:00.000Z'),
                ('p-bun', '01926b3a-0000-7000-8000-000000000001', 10, '2025-01-01T00:00:00.000Z');
             INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required) VALUES
                ('r-cheese', 'p-burger', 'p-cheese', 2),
                ('r-bun', 'p-burger', 'p-bun', 1);",
        )
        .unwrap();
    }
    let handler = InventoryStockHandler::new(db.clone());
    let line = |sku: &str, qty: i64| kasirmu_core::events::SaleCompletedLine {
        sku: sku.into(),
        qty,
        unit_price_minor: 100,
        tax_minor: 0,
        tax_rate_id: None,
    };
    let mut event = sale_event("COFFEE", 2);
    event.sale_id = "sale-cross-arm-1".into();
    // COFFEE and the BOM line deduct before the direct CHEESE line
    // discovers the combined 8 + 3 exceeds the 10 on hand.
    event.line_items = vec![line("COFFEE", 2), line("BURGER", 4), line("CHEESE", 3)];
    let err = handler
        .handle(&event)
        .expect_err("combined cross-arm demand beyond on-hand must refuse");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("insufficient stock for SKU CHEESE"),
        "contention must refuse as insufficient stock naming the ingredient, got: {msg}"
    );
    for (id, what) in [("p1", "coffee"), ("p-cheese", "cheese"), ("p-bun", "bun")] {
        assert_eq!(
            inventory_qty(&db, id),
            10,
            "{what}: refused sale must roll inventory back"
        );
        assert_eq!(
            stock_summary_qty(&db, id),
            10,
            "{what}: refused sale must roll stock_summary back"
        );
    }

    // Same identity, direct quantity now satisfiable: 8 + 2 lands
    // cheese on exactly zero on both surfaces. Settling at all also
    // proves the refusal receipted nothing.
    event.line_items = vec![line("COFFEE", 2), line("BURGER", 4), line("CHEESE", 2)];
    handler
        .handle(&event)
        .expect("retry of a refused sale_id must settle");
    assert_eq!(inventory_qty(&db, "p1"), 8);
    assert_eq!(stock_summary_qty(&db, "p1"), 8);
    assert_eq!(inventory_qty(&db, "p-cheese"), 0);
    assert_eq!(stock_summary_qty(&db, "p-cheese"), 0);
    assert_eq!(inventory_qty(&db, "p-bun"), 6);
    assert_eq!(stock_summary_qty(&db, "p-bun"), 6);

    // Exact redelivery: replay no-op on both surfaces, even though
    // cheese now sits at zero and a fresh deduction would refuse.
    handler
        .handle(&event)
        .expect("exact redelivery must settle as a replay");
    assert_eq!(inventory_qty(&db, "p-cheese"), 0);
    assert_eq!(stock_summary_qty(&db, "p-cheese"), 0);
    assert_eq!(inventory_qty(&db, "p-bun"), 6);
    assert_eq!(inventory_qty(&db, "p1"), 8);
}
