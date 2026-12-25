use super::*;
use crate::Money;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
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

/// One product at version 1, price 350, with a distinctive
/// `price_updated_at` stamp so a rename can be told from a reprice.
fn seed(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at, price_updated_at) VALUES
            ('prod-1', 'DRINK-001', 'Espresso', 350, 'USD', NULL, NULL, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
}

/// The four columns a rejected `update_product` must not have touched.
fn row(conn: &Connection) -> (String, i64, i64, String) {
    conn.query_row(
        "SELECT name, price_minor, version, updated_at FROM products WHERE sku = 'DRINK-001'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .unwrap()
}

// ── C18 (slice P1.8): the update is one transaction ──────────────────

/// The invariant the CAS exists for: a writer whose read has been overtaken
/// is refused, and the winner's row survives verbatim.
///
/// Writer 1 reads version 1 and wins. Writer 2 still holds the version 1 it
/// read — its state has moved between its read and its write — so the CAS
/// predicate must reject it rather than let the stale name and price land on
/// top of the committed ones.
#[test]
fn update_product_refuses_a_stale_version_and_leaves_the_row_untouched() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);

    let first = s
        .update_product(
            "DRINK-001",
            "Espresso",
            price(400),
            None,
            None,
            None,
            Some(1),
        )
        .unwrap();
    assert_eq!(first.version, 2);
    assert_eq!(first.price.minor_units, 400);

    let err = s
        .update_product(
            "DRINK-001",
            "Espresso Clobbered",
            price(99),
            None,
            None,
            None,
            Some(1),
        )
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Conflict { entity, field } if *entity == "product" && *field == "version"),
        "a write against a version that has moved must be refused with the conflict, got: {err:?}"
    );

    let (name, minor, version, _) = row(&conn);
    assert_eq!(
        name, "Espresso",
        "the refused write must not have renamed the row"
    );
    assert_eq!(
        minor, 400,
        "the refused write must not have moved the price"
    );
    assert_eq!(
        version, 2,
        "the refused write must not have bumped the version"
    );
}

/// A failed update leaves the row byte-identical — both failure modes.
#[test]
fn a_failed_update_leaves_the_row_untouched() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);
    let before = row(&conn);

    let err = s
        .update_product("DRINK-001", "X", price(1), None, None, None, Some(7))
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Conflict { field, .. } if *field == "version"),
        "got: {err:?}"
    );
    assert_eq!(
        row(&conn),
        before,
        "a conflict must leave the row untouched"
    );

    let err = s
        .update_product("NOPE", "X", price(1), None, None, None, None)
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::NotFound { entity, .. } if *entity == "product"),
        "got: {err:?}"
    );
    assert_eq!(
        row(&conn),
        before,
        "a not-found must leave the row untouched"
    );
}

/// The merged single statement must keep the unconditional arm working:
/// `expected_version = None` writes regardless of the row's version.
#[test]
fn update_product_without_an_expected_version_updates_unconditionally() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);

    // Move the version first, so a predicate that was accidentally kept
    // would refuse this write.
    s.update_product(
        "DRINK-001",
        "Espresso",
        price(400),
        None,
        None,
        None,
        Some(1),
    )
    .unwrap();

    let p = s
        .update_product(
            "DRINK-001",
            "Ristretto",
            price(425),
            None,
            None,
            Some("retail"),
            None,
        )
        .unwrap();
    assert_eq!(p.name, "Ristretto");
    assert_eq!(p.price.minor_units, 425);
    assert_eq!(p.version, 3);

    let stored_type: String = conn
        .query_row(
            "SELECT product_type FROM products WHERE sku = 'DRINK-001'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored_type, "retail");
}

/// The `price_updated_at` CASE travels with the single statement: a rename
/// that leaves the price alone must not restamp it, a reprice must.
#[test]
fn update_product_moves_price_updated_at_only_when_the_price_moves() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);
    let fixture = "2025-01-01T00:00:00.000Z";

    let renamed = s
        .update_product(
            "DRINK-001",
            "Espresso Lungo",
            price(350),
            None,
            None,
            None,
            Some(1),
        )
        .unwrap();
    assert_eq!(
        renamed.price_updated_at, fixture,
        "a rename must not restamp price_updated_at"
    );

    let repriced = s
        .update_product(
            "DRINK-001",
            "Espresso Lungo",
            price(375),
            None,
            None,
            None,
            Some(2),
        )
        .unwrap();
    assert_ne!(
        repriced.price_updated_at, fixture,
        "a price change must restamp price_updated_at"
    );
}

/// Product SKU and name limits count CHARACTERS, not UTF-8 bytes.
///
/// WHY THIS EXISTS. Both guards read `sku.len()` / `name.len()` -- BYTE counts -- while
/// their messages say "must not exceed 50/255 characters, got {}" and pass the same byte
/// count as the reported number. MEASURED: swapping both guards AND both message
/// arguments to `chars().count()` left all 174 tests in this module GREEN, so the unit was
/// never pinned. The visible failure is a 50-character non-ASCII SKU rejected at roughly
/// 25 characters, with a message reporting a count that cannot be reconciled with its own
/// stated limit.
///
/// The repo already contains the correct convention next door -- `edc_terminals`,
/// `payment_gateways` and `receipt_formats` all count characters -- so this is a fix
/// toward the established rule rather than a new one.
#[test]
fn product_sku_and_name_limits_count_characters_not_bytes() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);

    // 50 multi-byte characters is AT the SKU limit: 100 bytes, 50 chars.
    let sku_at_limit = "\u{00E9}".repeat(50);
    assert_eq!(sku_at_limit.len(), 100, "the fixture must be multi-byte");
    assert!(
        s.create_product(&sku_at_limit, "Coffee", price(350), None, None, 0, None)
            .is_ok(),
        "50 characters is within the SKU limit whatever its byte width"
    );

    // 51 characters is over it, and the refusal must report 51, not the byte count 102.
    let sku_over = "\u{00E9}".repeat(51);
    match s.create_product(&sku_over, "Coffee", price(350), None, None, 0, None) {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "sku");
            assert!(
                message.contains("51") && !message.contains("102"),
                "the refusal must report the CHARACTER count (51), not 102; got: {message}"
            );
        }
        other => panic!("expected a sku validation error, got {other:?}"),
    }

    // The name limit behaves the same way at 255 characters / 510 bytes.
    let name_at_limit = "\u{00E9}".repeat(255);
    assert_eq!(name_at_limit.len(), 510, "multi-byte fixture");
    assert!(
        s.create_product("SKU-CAFE", &name_at_limit, price(350), None, None, 0, None)
            .is_ok(),
        "255 characters is within the name limit"
    );
}

#[test]
fn attach_images_chunks_across_batch_size_without_overflow() {
    let conn = fresh();
    let s = Store::new(&conn);

    // Create 260 products (spanning the 250-item BATCH_SIZE boundary)
    for i in 0..260 {
        let id = format!("prod-chunk-{i:03}");
        let sku = format!("SKU-CHUNK-{i:03}");
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at) \
             VALUES (?1, ?2, 'Test Product', 100, 'USD', '2026-01-01', '2026-01-01', '2026-01-01')",
            rusqlite::params![&id, &sku],
        )
        .unwrap();

        // Add image for first product and 255th product (in second chunk)
        if i == 0 || i == 255 {
            conn.execute(
                "INSERT INTO product_images (product_id, slot, hash, position, updated_at) \
                 VALUES (?1, 1, 'hash-val', 0, '2026-01-01')",
                rusqlite::params![&id],
            )
            .unwrap();
        }
    }

    let products = s.list_products().unwrap();
    assert_eq!(products.len(), 260);

    let p0 = products
        .iter()
        .find(|p| p.product.id == "prod-chunk-000")
        .unwrap();
    assert_eq!(p0.images.len(), 1);
    assert_eq!(p0.images[0].hash, "hash-val");

    let p1 = products
        .iter()
        .find(|p| p.product.id == "prod-chunk-001")
        .unwrap();
    assert_eq!(p1.images.len(), 0);

    let p255 = products
        .iter()
        .find(|p| p.product.id == "prod-chunk-255")
        .unwrap();
    assert_eq!(p255.images.len(), 1);
    assert_eq!(p255.images[0].hash, "hash-val");
}

// ── COR-UPDATE-BARCODE-CONFLICT-01: `create_product` maps a duplicate
//    barcode to `CoreError::Conflict { field: "sku or barcode" }`, but
//    `update_product` let the SQLite UNIQUE violation escape as `CoreError::Db`
//    ("database error: UNIQUE constraint failed: products.barcode") — the CLI
//    printed the raw storage error instead of the product conflict.
#[test]
fn update_product_maps_a_duplicate_barcode_to_conflict() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, barcode, created_at, updated_at, price_updated_at) VALUES
            ('p1', 'SKU-A', 'A', 100, 'USD', 'BAR-1', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p2', 'SKU-B', 'B', 100, 'USD', NULL, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);

    let err = store
        .update_product("SKU-B", "B", price(200), None, Some("BAR-1"), None, None)
        .expect_err("a duplicate barcode must be refused");
    assert!(
        matches!(
            err,
            CoreError::Conflict {
                entity: "product",
                field: "sku or barcode"
            }
        ),
        "expected Conflict(product, sku or barcode), got: {err:?}"
    );

    // The refused row keeps its old price and barcode.
    let (price_minor, barcode): (i64, Option<String>) = conn
        .query_row(
            "SELECT price_minor, barcode FROM products WHERE sku = 'SKU-B'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(price_minor, 100);
    assert_eq!(barcode, None);
}

/// `cost_minor` is the buy-side money field, and it is the one the product form
/// edits. `price` and `initial_stock` have been validated on the create door since
/// it was written; cost had no guard on EITHER door, and `products.cost_minor` has
/// no CHECK — so a negative cost was persisted and then frozen into
/// `sale_lines.cost_minor` at checkout, which is the number COGS and the profit
/// report read. Two doors, both must answer a field error.
#[test]
fn a_negative_product_cost_is_refused_on_both_doors() {
    let conn = fresh();
    let s = Store::new(&conn);

    let mut attrs = CreateProductAttributes {
        cost_minor: -250,
        ..Default::default()
    };
    let err = s
        .create_product_with_attributes(
            "COST-NEG",
            "Negative Cost",
            price(1000),
            None,
            None,
            0,
            None,
            &attrs,
        )
        .expect_err("create must refuse a negative cost");
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "cost_minor"),
        other => panic!("create: expected Validation{{field: cost_minor}}, got {other:?}"),
    }
    assert!(
        s.get_product("COST-NEG").unwrap().is_none(),
        "nothing was created"
    );

    // Update door: seeded with a good cost, then asked to take a negative one.
    attrs.cost_minor = 500;
    s.create_product_with_attributes(
        "COST-NEG",
        "Negative Cost",
        price(1000),
        None,
        None,
        0,
        None,
        &attrs,
    )
    .unwrap();
    let update = UpdateProductAttributes {
        cost_minor: Some(-1),
        ..Default::default()
    };
    let err = s
        .update_product_attributes("COST-NEG", &update)
        .expect_err("update must refuse a negative cost");
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "cost_minor"),
        other => panic!("update: expected Validation{{field: cost_minor}}, got {other:?}"),
    }
    let after = s.get_product("COST-NEG").unwrap().expect("still there");
    assert_eq!(
        after.product.cost_minor, 500,
        "the refused update changed nothing"
    );
}

#[test]
fn list_products_bounded_pages_without_gaps() {
    let conn = fresh();
    seed(&conn);
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at) VALUES
            ('prod-2', 'DRINK-002', 'Banana', 100, 'USD', '2025-01-01', '2025-01-01', '2025-01-01'),
            ('prod-3', 'DRINK-003', 'Cherry', 100, 'USD', '2025-01-01', '2025-01-01', '2025-01-01');",
    )
    .unwrap();
    let s = Store::new(&conn);

    let full = s.list_products().unwrap();
    assert_eq!(full.len(), 3);

    let mut paged: Vec<String> = s
        .list_products_bounded(2, 0)
        .unwrap()
        .into_iter()
        .map(|p| p.product.name)
        .collect();
    paged.extend(
        s.list_products_bounded(2, 2)
            .unwrap()
            .into_iter()
            .map(|p| p.product.name),
    );
    assert_eq!(
        paged,
        full.iter()
            .map(|p| p.product.name.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(paged, ["Banana", "Cherry", "Espresso"]);
}
