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
        ..CreateProductAttributes::default()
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
        ..UpdateProductAttributes::default()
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

// ── Wave-2: warehouse/store filters, cache, refusals, type switch ────

#[derive(Default)]
struct Wave2Cache {
    products: std::sync::Mutex<std::collections::HashMap<String, ProductWithDetails>>,
    invalidated: std::sync::Mutex<Vec<String>>,
}
impl crate::cache::Cache for Wave2Cache {
    fn get_product(&self, sku: &str) -> Option<ProductWithDetails> {
        self.products.lock().unwrap().get(sku).cloned()
    }
    fn set_product(&self, sku: &str, p: &ProductWithDetails) {
        self.products
            .lock()
            .unwrap()
            .insert(sku.to_string(), p.clone());
    }
    fn invalidate_product(&self, sku: &str) {
        self.products.lock().unwrap().remove(sku);
        self.invalidated.lock().unwrap().push(sku.to_string());
    }
    fn get_inventory(&self, _id: &str) -> Option<i64> {
        None
    }
    fn set_inventory(&self, _id: &str, _q: i64) {}
    fn invalidate_inventory(&self, _id: &str) {}
    fn is_healthy(&self) -> bool {
        true
    }
}

fn wave2_names(products: &[ProductWithDetails]) -> Vec<&str> {
    products.iter().map(|p| p.product.name.as_str()).collect()
}

#[test]
fn wave2_warehouse_lists_exclude_untracked_and_scope_stock_to_location() {
    let conn = fresh();
    let s = Store::new(&conn);
    s.create_product("SKU-A", "Apple", price(100), None, None, 4, Some("retail"))
        .unwrap();
    s.create_product("SKU-B", "Banana", price(100), None, None, 0, Some("retail"))
        .unwrap();
    s.create_product(
        "SVC-C",
        "Car Wash",
        price(500),
        None,
        None,
        0,
        Some("service"),
    )
    .unwrap();
    s.create_product(
        "RST-D",
        "Dine In",
        price(500),
        None,
        None,
        0,
        Some("restaurant"),
    )
    .unwrap();

    let warehouse = s.list_warehouse_products().unwrap();
    assert_eq!(wave2_names(&warehouse), ["Apple", "Banana"]);
    assert_eq!(warehouse[0].stock_qty, Some(4));
    assert_eq!(warehouse[1].stock_qty, Some(0));

    // At the location holding the stock, quantities are that location's;
    // anywhere else every tracked product reads 0 rather than vanishing.
    let location: String = conn
        .query_row(
            "SELECT location_id FROM stock_summary \
             WHERE item_id = (SELECT id FROM products WHERE sku = 'SKU-A')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let here = s.list_warehouse_products_at_location(&location).unwrap();
    assert_eq!(wave2_names(&here), ["Apple", "Banana"]);
    assert_eq!(here[0].stock_qty, Some(4));
    let elsewhere = s
        .list_warehouse_products_at_location("no-such-location")
        .unwrap();
    assert_eq!(wave2_names(&elsewhere), ["Apple", "Banana"]);
    assert!(elsewhere.iter().all(|p| p.stock_qty == Some(0)));
}

#[test]
fn wave2_store_scope_and_empty_catalog_queries() {
    let conn = fresh();
    let s = Store::new(&conn);
    // Empty catalog: every list/lookup shape is empty, never an error.
    assert_eq!(s.list_products().unwrap(), Vec::new());
    assert_eq!(s.list_products_bounded(10, 0).unwrap(), Vec::new());
    assert_eq!(s.list_warehouse_products().unwrap(), Vec::new());
    assert_eq!(
        s.list_warehouse_products_at_location("loc").unwrap(),
        Vec::new()
    );
    assert_eq!(s.list_products_for_store("store-1").unwrap(), Vec::new());
    assert!(s.get_product("NOPE").unwrap().is_none());
    assert!(
        s.lookup_product_with_details_by_barcode("  ")
            .unwrap()
            .is_none()
    );
    assert!(
        s.lookup_product_with_details_by_barcode("BAR-X")
            .unwrap()
            .is_none()
    );
    assert!(s.get_product_by_barcode("").unwrap().is_none());
    assert!(s.get_product_by_barcode("BAR-X").unwrap().is_none());

    for (id, name) in [("store-1", "Store One"), ("store-2", "Store Two")] {
        s.create_location_profile(&crate::LocationProfile {
            id: id.to_string(),
            name: name.to_string(),
            address: String::default(),
            tax_id: String::default(),
            currency: "USD".to_string(),
            timezone: "UTC".to_string(),
            is_primary: false,
            created_at: "2025-01-01T00:00:00.000Z".to_string(),
            updated_at: "2025-01-01T00:00:00.000Z".to_string(),
        })
        .unwrap();
    }
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, store_id, created_at, updated_at, price_updated_at) VALUES
            ('g1', 'GLOBAL', 'Global', 100, 'USD', NULL, '2025-01-01', '2025-01-01', '2025-01-01'),
            ('s1', 'OWN', 'Own', 100, 'USD', 'store-1', '2025-01-01', '2025-01-01', '2025-01-01'),
            ('s2', 'OTHER', 'Other', 100, 'USD', 'store-2', '2025-01-01', '2025-01-01', '2025-01-01');",
    )
    .unwrap();
    let visible = s.list_products_for_store("store-1").unwrap();
    assert_eq!(
        wave2_names(&visible),
        ["Global", "Own"],
        "a store sees the global catalog plus its own rows, never another store's"
    );

    // Pagination edges: zero limit and an offset past the end are empty
    // pages; a negative limit is the documented no-limit form.
    assert_eq!(s.list_products_bounded(0, 0).unwrap(), Vec::new());
    assert_eq!(s.list_products_bounded(10, 99).unwrap(), Vec::new());
    assert_eq!(s.list_products_bounded(-1, 0).unwrap().len(), 3);
    assert_eq!(s.list_products_bounded(1, 1).unwrap().len(), 1);
}

#[test]
fn wave2_barcode_lookups_trim_and_hit() {
    let conn = fresh();
    let s = Store::new(&conn);
    s.create_product(
        "SKU-A",
        "Apple",
        price(100),
        None,
        Some("  BAR-A  "),
        2,
        None,
    )
    .unwrap();
    let detailed = s
        .lookup_product_with_details_by_barcode(" BAR-A ")
        .unwrap()
        .expect("trimmed barcode lookup hits");
    assert_eq!(detailed.product.sku.as_str(), "SKU-A");
    assert_eq!(detailed.stock_qty, Some(2));
    let plain = s
        .get_product_by_barcode("BAR-A")
        .unwrap()
        .expect("plain barcode lookup hits");
    assert_eq!(plain.name, "Apple");
}

#[test]
fn wave2_product_cache_hit_and_every_write_invalidates() {
    let conn = fresh();
    seed(&conn);
    let cache = std::sync::Arc::new(Wave2Cache::default());
    let s = Store::with_cache(&conn, cache.clone());

    // Miss populates; a raw rename behind the cache is not served.
    assert_eq!(
        s.get_product("DRINK-001").unwrap().unwrap().product.name,
        "Espresso"
    );
    conn.execute(
        "UPDATE products SET name = 'Raw Rename' WHERE sku = 'DRINK-001'",
        [],
    )
    .unwrap();
    assert_eq!(
        s.get_product("DRINK-001").unwrap().unwrap().product.name,
        "Espresso",
        "cache hit serves the cached product"
    );

    // update_product invalidates, so the next read is the written row.
    s.update_product("DRINK-001", "Ristretto", price(350), None, None, None, None)
        .unwrap();
    assert_eq!(
        s.get_product("DRINK-001").unwrap().unwrap().product.name,
        "Ristretto"
    );

    // Attribute update invalidates.
    let attrs = UpdateProductAttributes {
        brand: Some(Some("Acme".to_string())),
        ..UpdateProductAttributes::default()
    };
    s.update_product_attributes("DRINK-001", &attrs).unwrap();
    let after_attrs = s.get_product("DRINK-001").unwrap().unwrap();
    assert_eq!(after_attrs.product.brand.as_deref(), Some("Acme"));

    // Track-serial toggle invalidates.
    s.set_product_track_serial("DRINK-001", true).unwrap();
    assert!(
        s.get_product("DRINK-001")
            .unwrap()
            .unwrap()
            .product
            .track_serial
    );

    // Create invalidates a stale entry parked under the new SKU.
    let stale = s.get_product("DRINK-001").unwrap().unwrap();
    cache
        .products
        .lock()
        .unwrap()
        .insert("NEW-1".to_string(), stale);
    s.create_product("NEW-1", "New Drink", price(200), None, None, 0, None)
        .unwrap();
    assert!(
        crate::cache::Cache::get_product(cache.as_ref(), "NEW-1").is_none(),
        "create must evict the stale entry"
    );
    assert_eq!(
        s.get_product("NEW-1").unwrap().unwrap().product.name,
        "New Drink"
    );

    // Delete invalidates; the product is gone, not served from cache.
    s.delete_product("DRINK-001").unwrap();
    assert!(s.get_product("DRINK-001").unwrap().is_none());

    let invalidated = cache.invalidated.lock().unwrap().clone();
    for sku in ["DRINK-001", "NEW-1"] {
        assert!(
            invalidated.iter().any(|i| i == sku),
            "{sku} must have been invalidated, got {invalidated:?}"
        );
    }
}

#[test]
fn wave2_create_refusals_write_nothing() {
    let conn = fresh();
    let s = Store::new(&conn);
    let cases: Vec<(&str, &str, i64, i64, &str)> = vec![
        ("  ", "Name", 100, 0, "sku"),
        ("SKU-1", " ", 100, 0, "name"),
        ("SKU-1", "Name", -5, 0, "price"),
        ("SKU-1", "Name", 100, -1, "initial_stock"),
    ];
    for (sku, name, minor, stock, field) in cases {
        let err = s
            .create_product(sku, name, price(minor), None, None, stock, None)
            .expect_err("invalid create must be refused");
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "expected validation on {field}, got {err:?}"
        );
    }
    // Invalid UTF-8 currency bytes: field refusal, nothing written.
    let bad = Money {
        minor_units: 100,
        currency: Currency([0xFF, 0xFF, 0xFF]),
    };
    let err = s
        .create_product("SKU-1", "Name", bad, None, None, 0, None)
        .expect_err("invalid currency must be refused");
    assert!(
        matches!(
            &err,
            CoreError::Validation {
                field: "currency",
                ..
            }
        ),
        "got {err:?}"
    );
    // A category that does not exist is a category field error, not a
    // SKU/barcode conflict and not a raw database error.
    let err = s
        .create_product(
            "SKU-1",
            "Name",
            price(100),
            Some("cat-ghost"),
            None,
            0,
            None,
        )
        .expect_err("ghost category must be refused");
    assert!(
        matches!(
            &err,
            CoreError::Validation {
                field: "category_id",
                ..
            }
        ),
        "got {err:?}"
    );
    assert!(
        s.list_products().unwrap().is_empty(),
        "no refusal wrote a row"
    );

    // Duplicate SKU and duplicate barcode are both the product conflict.
    s.create_product("SKU-1", "Name", price(100), None, Some("BAR-1"), 0, None)
        .unwrap();
    for (sku, barcode) in [("SKU-1", None), ("SKU-2", Some("BAR-1"))] {
        let err = s
            .create_product(sku, "Other", price(100), None, barcode, 0, None)
            .expect_err("duplicate must conflict");
        assert!(
            matches!(
                err,
                CoreError::Conflict {
                    entity: "product",
                    field: "sku or barcode"
                }
            ),
            "got {err:?}"
        );
    }
    assert_eq!(s.list_products().unwrap().len(), 1);
}

#[test]
fn wave2_update_refusals_leave_the_row_untouched() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);
    let before = row(&conn);

    let long_name = "N".repeat(256);
    let bad_currency = Money {
        minor_units: 100,
        currency: Currency([0xFF, 0xFF, 0xFF]),
    };
    let attempts: Vec<(String, Money, Option<&str>, &str)> = vec![
        ("  ".to_string(), price(100), None, "name"),
        (long_name, price(100), None, "name"),
        ("Name".to_string(), price(-1), None, "price"),
        ("Name".to_string(), bad_currency, None, "currency"),
        (
            "Name".to_string(),
            price(100),
            Some("cat-ghost"),
            "category_id",
        ),
    ];
    for (name, p, category, field) in attempts {
        let err = s
            .update_product("DRINK-001", &name, p, category, None, None, None)
            .expect_err("invalid update must be refused");
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "expected validation on {field}, got {err:?}"
        );
        assert_eq!(
            row(&conn),
            before,
            "refused update on {field} moved the row"
        );
    }
}

#[test]
fn wave2_update_attributes_empty_patch_noop_and_set_then_clear() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);

    // Empty patch is a documented no-op — even for a SKU that does not
    // exist, because there is nothing to apply.
    s.update_product_attributes("DRINK-001", &UpdateProductAttributes::default())
        .unwrap();
    s.update_product_attributes("NOPE", &UpdateProductAttributes::default())
        .unwrap();
    // A real patch against a missing SKU is NotFound.
    let patch = UpdateProductAttributes {
        brand: Some(Some("Acme".to_string())),
        ..UpdateProductAttributes::default()
    };
    let err = s.update_product_attributes("NOPE", &patch).unwrap_err();
    assert!(
        matches!(&err, CoreError::NotFound { entity: "product", id } if id == "NOPE"),
        "got {err:?}"
    );

    let set = UpdateProductAttributes {
        brand: Some(Some("Acme".to_string())),
        rack_location: Some(Some("A3".to_string())),
        is_active: Some(false),
        ..UpdateProductAttributes::default()
    };
    s.update_product_attributes("DRINK-001", &set).unwrap();
    let p = s.get_product("DRINK-001").unwrap().unwrap().product;
    assert_eq!(p.brand.as_deref(), Some("Acme"));
    assert_eq!(p.rack_location.as_deref(), Some("A3"));
    assert!(!p.is_active);

    // Some(None) clears; omitted fields keep their values.
    let clear = UpdateProductAttributes {
        brand: Some(None),
        ..UpdateProductAttributes::default()
    };
    s.update_product_attributes("DRINK-001", &clear).unwrap();
    let p = s.get_product("DRINK-001").unwrap().unwrap().product;
    assert_eq!(p.brand, None);
    assert_eq!(p.rack_location.as_deref(), Some("A3"));
}

#[test]
fn wave2_track_serial_and_batch_lookups() {
    let conn = fresh();
    conn.execute_batch("INSERT INTO categories (id, name) VALUES ('cat-1', 'Drinks');")
        .unwrap();
    let s = Store::new(&conn);
    s.create_product("SKU-A", "Apple", price(100), Some("cat-1"), None, 0, None)
        .unwrap();
    s.create_product("SKU-B", "Banana", price(100), None, None, 0, None)
        .unwrap();

    assert_eq!(s.get_product_track_serial("SKU-A").unwrap(), Some(false));
    assert_eq!(s.get_product_track_serial("NOPE").unwrap(), None);
    s.set_product_track_serial("SKU-A", true).unwrap();
    assert_eq!(s.get_product_track_serial("SKU-A").unwrap(), Some(true));
    let err = s.set_product_track_serial("NOPE", true).unwrap_err();
    assert!(
        matches!(
            &err,
            CoreError::NotFound {
                entity: "product",
                ..
            }
        ),
        "got {err:?}"
    );

    // Empty batches are empty maps; unknown SKUs are absent from the
    // track-serial map but present-with-None in the category map.
    assert!(s.get_products_track_serial_batch(&[]).unwrap().is_empty());
    assert!(s.get_products_category_batch(&[]).unwrap().is_empty());
    let batch = s
        .get_products_track_serial_batch(&[
            "SKU-A".to_string(),
            "SKU-B".to_string(),
            "NOPE".to_string(),
        ])
        .unwrap();
    assert_eq!(batch.get("SKU-A"), Some(&true));
    assert_eq!(batch.get("SKU-B"), Some(&false));
    assert!(!batch.contains_key("NOPE"));
    let cats = s
        .get_products_category_batch(&["SKU-A", "SKU-B", "NOPE"])
        .unwrap();
    assert_eq!(cats.get("SKU-A"), Some(&Some("cat-1".to_string())));
    assert_eq!(cats.get("SKU-B"), Some(&None));
    assert_eq!(cats.get("NOPE"), Some(&None));
}

#[test]
fn wave2_type_switch_refuses_held_stock_and_reconciles_zero_stock() {
    let conn = fresh();
    let s = Store::new(&conn);
    s.create_product("SKU-A", "Apple", price(100), None, None, 5, Some("retail"))
        .unwrap();

    // Retail -> service while holding stock would strand units: refused,
    // and the row (type and version) is untouched.
    let err = s
        .update_product(
            "SKU-A",
            "Apple",
            price(100),
            None,
            None,
            Some("service"),
            None,
        )
        .expect_err("held stock must block the switch");
    assert!(
        matches!(
            &err,
            CoreError::Validation {
                field: "product_type",
                ..
            }
        ),
        "got {err:?}"
    );
    let p = s.get_product("SKU-A").unwrap().unwrap();
    assert_eq!(p.stock_qty, Some(5));
    assert_eq!(p.product.version, 1);

    // At zero the switch succeeds and the stock rows move to the archive.
    conn.execute_batch(
        "UPDATE inventory SET qty = 0;
         UPDATE stock_summary SET qty = 0;",
    )
    .unwrap();
    s.update_product(
        "SKU-A",
        "Apple",
        price(100),
        None,
        None,
        Some("service"),
        None,
    )
    .unwrap();
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(count("SELECT COUNT(*) FROM inventory"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM stock_summary"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM stock_movements"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM stock_movements_archive"), 1);

    // Service -> retail creates the authoritative zero-stock rows.
    s.update_product(
        "SKU-A",
        "Apple",
        price(100),
        None,
        None,
        Some("retail"),
        None,
    )
    .unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM inventory WHERE qty = 0"), 1);
    assert_eq!(count("SELECT COUNT(*) FROM stock_summary WHERE qty = 0"), 1);
    assert_eq!(
        count("SELECT COUNT(*) FROM stock_movements WHERE reason = 'initial-stock' AND delta = 0"),
        1
    );
    assert_eq!(s.get_product("SKU-A").unwrap().unwrap().stock_qty, Some(0));
}

#[test]
fn wave2_delete_unknown_and_versioned_delete() {
    let conn = fresh();
    let s = Store::new(&conn);
    let err = s.delete_product("NOPE").unwrap_err();
    assert!(
        matches!(&err, CoreError::NotFound { entity: "product", id } if id == "NOPE"),
        "got {err:?}"
    );

    let created = s
        .create_product("SKU-A", "Apple", price(100), None, None, 3, None)
        .unwrap();
    // The versioned delete reports version + 1 so a sync tombstone beats a
    // same-version remote update, and the ledger row is archived, not orphaned.
    assert_eq!(
        s.delete_product_versioned("SKU-A").unwrap(),
        created.version + 1
    );
    assert!(s.get_product("SKU-A").unwrap().is_none());
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(count("SELECT COUNT(*) FROM stock_movements"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM stock_movements_archive"), 1);
}

/// A stored product `is_active` outside {0, 1} must refuse on every
/// projection door, never read as sellable: the column has no schema
/// CHECK, so a legacy/imported/sync-mirrored 2 / -1 row used to project
/// as `is_active: true` through `row_to_product`'s `!= 0` while any
/// `is_active = 1` gate considered it inactive.
#[test]
fn non_boolean_product_is_active_refuses_on_projection_doors() {
    let conn = fresh();
    seed(&conn);
    conn.execute(
        "UPDATE products SET barcode = '5901234123457' WHERE sku = 'DRINK-001'",
        [],
    )
    .unwrap();
    let s = Store::new(&conn);
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        conn.execute(
            "UPDATE products SET is_active = ?1 WHERE sku = 'DRINK-001'",
            rusqlite::params![bad],
        )
        .unwrap();
        for (door, err) in [
            ("list_products", s.list_products().unwrap_err()),
            (
                "list_products_for_store",
                s.list_products_for_store("store-1").unwrap_err(),
            ),
            (
                "list_warehouse_products",
                s.list_warehouse_products().unwrap_err(),
            ),
            (
                "list_warehouse_products_at_location",
                s.list_warehouse_products_at_location("loc-1").unwrap_err(),
            ),
            ("get_product", s.get_product("DRINK-001").unwrap_err()),
            (
                "lookup_product_with_details_by_barcode",
                s.lookup_product_with_details_by_barcode("5901234123457")
                    .unwrap_err(),
            ),
            (
                "get_product_by_barcode",
                s.get_product_by_barcode("5901234123457").unwrap_err(),
            ),
        ] {
            assert!(
                matches!(&err, CoreError::Validation { field, .. } if *field == "is_active"),
                "stored is_active={bad} {door} must refuse, got {err:?}"
            );
        }
        let stored: i64 = conn
            .query_row(
                "SELECT is_active FROM products WHERE sku = 'DRINK-001'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, bad, "refusal must not rewrite the row");
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    // Exact booleans still project, both ways.
    for (stored, active) in [(1_i64, true), (0, false)] {
        conn.execute(
            "UPDATE products SET is_active = ?1 WHERE sku = 'DRINK-001'",
            rusqlite::params![stored],
        )
        .unwrap();
        assert_eq!(
            s.get_product("DRINK-001")
                .unwrap()
                .unwrap()
                .product
                .is_active,
            active
        );
    }
}

/// Stored `track_serial` outside {0, 1} (CHECKed 20261229) must refuse
/// on the single/batch lookups checkout uses to demand serial capture,
/// never read as tracking via `!= 0`.
#[test]
fn non_boolean_track_serial_refuses_on_lookups() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        conn.execute(
            "UPDATE products SET track_serial = ?1",
            rusqlite::params![bad],
        )
        .unwrap();
        for err in [
            s.get_product_track_serial("DRINK-001").unwrap_err(),
            s.get_products_track_serial_batch(&["DRINK-001".to_string()])
                .unwrap_err(),
        ] {
            assert!(
                matches!(&err, CoreError::Validation { field, .. } if *field == "track_serial"),
                "stored track_serial={bad} must refuse, got {err:?}"
            );
        }
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    conn.execute("UPDATE products SET track_serial = 1", [])
        .unwrap();
    assert_eq!(s.get_product_track_serial("DRINK-001").unwrap(), Some(true));
    conn.execute("UPDATE products SET track_serial = 0", [])
        .unwrap();
    assert_eq!(
        s.get_product_track_serial("DRINK-001").unwrap(),
        Some(false)
    );
}

/// Stored `track_serial` outside {0, 1} (CHECKed 20261229) must refuse on
/// every product projection door, never project as serial-tracking:
/// checkout's single/batch lookups already refuse it (exact_bool), so a
/// listing projecting `true` via `!= 0` disagreed with the door that
/// demands serial capture.
#[test]
fn non_boolean_track_serial_refuses_on_projection_doors() {
    let conn = fresh();
    seed(&conn);
    conn.execute(
        "UPDATE products SET barcode = '5901234123457' WHERE sku = 'DRINK-001'",
        [],
    )
    .unwrap();
    let s = Store::new(&conn);
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        conn.execute(
            "UPDATE products SET track_serial = ?1 WHERE sku = 'DRINK-001'",
            rusqlite::params![bad],
        )
        .unwrap();
        for (door, err) in [
            ("list_products", s.list_products().unwrap_err()),
            (
                "list_products_for_store",
                s.list_products_for_store("store-1").unwrap_err(),
            ),
            (
                "list_warehouse_products",
                s.list_warehouse_products().unwrap_err(),
            ),
            (
                "list_warehouse_products_at_location",
                s.list_warehouse_products_at_location("loc-1").unwrap_err(),
            ),
            ("get_product", s.get_product("DRINK-001").unwrap_err()),
            (
                "lookup_product_with_details_by_barcode",
                s.lookup_product_with_details_by_barcode("5901234123457")
                    .unwrap_err(),
            ),
            (
                "get_product_by_barcode",
                s.get_product_by_barcode("5901234123457").unwrap_err(),
            ),
        ] {
            assert!(
                matches!(&err, CoreError::Validation { field, .. } if *field == "track_serial"),
                "stored track_serial={bad} {door} must refuse, got {err:?}"
            );
        }
        let stored: i64 = conn
            .query_row(
                "SELECT track_serial FROM products WHERE sku = 'DRINK-001'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, bad, "refusal must not rewrite the row");
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    for (stored, tracking) in [(1_i64, true), (0, false)] {
        conn.execute(
            "UPDATE products SET track_serial = ?1 WHERE sku = 'DRINK-001'",
            rusqlite::params![stored],
        )
        .unwrap();
        assert_eq!(
            s.get_product("DRINK-001")
                .unwrap()
                .unwrap()
                .product
                .track_serial,
            tracking
        );
    }
}

// ── ADR-89 v1.1 slice C: product capture seats ───────────────────────

/// (type, entity_id, parsed body) for every captured webhook event.
fn adr89_events(conn: &Connection) -> Vec<(String, String, serde_json::Value)> {
    let mut stmt = conn
        .prepare("SELECT type, entity_id, body FROM webhook_events ORDER BY type, entity_id")
        .unwrap();
    stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })
    .unwrap()
    .map(|row| {
        let (kind, entity, body) = row.unwrap();
        (kind, entity, serde_json::from_str(&body).unwrap())
    })
    .collect()
}

#[test]
fn adr89_update_product_captures_every_changed_field_at_the_bumped_version() {
    let conn = fresh();
    seed(&conn);
    conn.execute_batch("INSERT INTO categories (id, name) VALUES ('cat-1', 'Drinks');")
        .unwrap();
    let s = Store::new(&conn);
    let eur = Money {
        minor_units: 400,
        currency: "EUR".parse().unwrap(),
    };
    let updated = s
        .update_product(
            "DRINK-001",
            "Espresso Doppio",
            eur,
            Some("cat-1"),
            Some("8991234"),
            Some("service"),
            Some(1),
        )
        .unwrap();
    assert_eq!(updated.version, 2);
    let events = adr89_events(&conn);
    assert_eq!(events.len(), 1, "one product.updated, got {events:?}");
    let (kind, entity, body) = &events[0];
    assert_eq!(kind, "product.updated");
    assert_eq!(entity, "DRINK-001");
    assert_eq!(body["data"]["sku"], "DRINK-001");
    assert_eq!(body["data"]["id"], "prod-1");
    assert_eq!(body["data"]["version"], 2, "version after the bump");
    assert_eq!(
        body["data"]["changed_fields"],
        serde_json::json!([
            "name",
            "price_minor",
            "currency",
            "category_id",
            "barcode",
            "product_type"
        ])
    );
}

#[test]
fn adr89_update_product_empty_diff_captures_nothing() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);
    // Byte-identical values: the version still bumps (existing
    // contract) but an empty diff announces nothing.
    let updated = s
        .update_product(
            "DRINK-001",
            "Espresso",
            price(350),
            None,
            None,
            None,
            Some(1),
        )
        .unwrap();
    assert_eq!(updated.version, 2);
    assert!(
        adr89_events(&conn).is_empty(),
        "empty diff must capture nothing"
    );
}

#[test]
fn adr89_update_attributes_captures_patched_fields_excluding_local_only() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);

    // Same-value patch (brand already NULL, already active): no diff.
    let noop = UpdateProductAttributes {
        brand: Some(None),
        is_active: Some(true),
        ..UpdateProductAttributes::default()
    };
    s.update_product_attributes("DRINK-001", &noop).unwrap();
    assert!(adr89_events(&conn).is_empty(), "same-value patch is a noop");

    // Local-only fields ride along but are excluded entirely.
    let patch = UpdateProductAttributes {
        cost_minor: Some(123),
        brand: Some(Some("Acme".to_string())),
        notes: Some(Some("local note".to_string())),
        unit: Some(Some("cup".to_string())),
        is_active: Some(false),
        default_supplier_id: Some(None),
        ..UpdateProductAttributes::default()
    };
    s.update_product_attributes("DRINK-001", &patch).unwrap();
    let events = adr89_events(&conn);
    assert_eq!(events.len(), 1, "got {events:?}");
    assert_eq!(events[0].0, "product.updated");
    assert_eq!(events[0].1, "DRINK-001");
    assert_eq!(
        events[0].2["data"]["changed_fields"],
        serde_json::json!(["brand", "unit", "is_active"]),
        "cost_minor/notes/default_supplier_id never appear"
    );
    // Attributes do not bump the product version; the event carries
    // the version as state.
    assert_eq!(events[0].2["data"]["version"], 1);
    assert_eq!(row(&conn).2, 1, "stored version unchanged");

    // A patch touching only excluded fields captures nothing new:
    // the coalesced body must keep the earlier field names.
    let local_only = UpdateProductAttributes {
        cost_minor: Some(999),
        notes: Some(Some("other note".to_string())),
        ..UpdateProductAttributes::default()
    };
    s.update_product_attributes("DRINK-001", &local_only)
        .unwrap();
    let events = adr89_events(&conn);
    assert_eq!(events.len(), 1);
    assert_eq!(
        events[0].2["data"]["changed_fields"],
        serde_json::json!(["brand", "unit", "is_active"]),
        "excluded-only patch must not rewrite the event"
    );
}

#[test]
fn adr89_one_ui_save_coalesces_to_one_event_with_union_of_fields() {
    let conn = fresh();
    seed(&conn);
    let s = Store::new(&conn);
    let rate = s.create_tax_rate("VAT", 1000, false, false).unwrap();
    // The bridge update_scoped save, in its three transactions:
    // update_product, set_product_tax_rates, update_product_attributes.
    s.update_product(
        "DRINK-001",
        "Espresso Doppio",
        price(350),
        None,
        None,
        None,
        Some(1),
    )
    .unwrap();
    s.set_product_tax_rates("DRINK-001", std::slice::from_ref(&rate.id))
        .unwrap();
    s.update_product_attributes(
        "DRINK-001",
        &UpdateProductAttributes {
            brand: Some(Some("Acme".to_string())),
            ..UpdateProductAttributes::default()
        },
    )
    .unwrap();
    let events = adr89_events(&conn);
    assert_eq!(
        events.len(),
        1,
        "one save, one pre-fan-out event, got {events:?}"
    );
    assert_eq!(events[0].0, "product.updated");
    assert_eq!(
        events[0].2["data"]["changed_fields"],
        serde_json::json!(["name", "tax_rate_ids", "brand"]),
        "union across the save transactions, first-seen order"
    );
}

#[test]
fn adr89_delete_product_versioned_captures_the_tombstone() {
    let conn = fresh();
    let s = Store::new(&conn);
    let created = s
        .create_product("SKU-A", "Apple", price(100), None, None, 0, None)
        .unwrap();
    let tombstone = s.delete_product_versioned("SKU-A").unwrap();
    assert_eq!(tombstone, created.version + 1);
    let events = adr89_events(&conn);
    assert_eq!(events.len(), 1, "got {events:?}");
    assert_eq!(events[0].0, "product.deleted");
    assert_eq!(events[0].1, "SKU-A");
    assert_eq!(events[0].2["data"]["id"], created.id);
    assert_eq!(events[0].2["data"]["version"], tombstone);
    assert_eq!(events[0].2["data"]["changed_fields"], serde_json::json!([]));
}

#[test]
fn adr89_delete_product_in_tx_is_the_suppressed_sync_seat() {
    let conn = fresh();
    let s = Store::new(&conn);
    s.create_product("SKU-A", "Apple", price(100), None, None, 0, None)
        .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    s.delete_product_in_tx(&tx, "SKU-A").unwrap();
    tx.commit().unwrap();
    assert!(
        adr89_events(&conn).is_empty(),
        "the sync applier seat captures nothing"
    );
}

#[test]
fn adr89_create_with_initial_stock_captures_stock_changed() {
    let conn = fresh();
    let s = Store::new(&conn);
    let created = s
        .create_product("SKU-A", "Apple", price(100), None, None, 7, None)
        .unwrap();
    let events = adr89_events(&conn);
    assert_eq!(events.len(), 1, "got {events:?}");
    assert_eq!(events[0].0, "stock.changed");
    assert_eq!(
        events[0].1,
        format!(
            "{}:{}",
            created.id,
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID
        )
    );
    assert_eq!(events[0].2["data"]["sku"], "SKU-A");
    assert_eq!(events[0].2["data"]["qty"], 7);
    assert_eq!(events[0].2["data"]["delta"], 7);
    assert_eq!(events[0].2["data"]["reason"], "initial-stock");

    // Zero opening stock and untracked types announce nothing.
    s.create_product("SKU-B", "Banana", price(100), None, None, 0, None)
        .unwrap();
    s.create_product(
        "SKU-C",
        "Consulting",
        price(100),
        None,
        None,
        5,
        Some("service"),
    )
    .unwrap();
    assert_eq!(adr89_events(&conn).len(), 1);
}
