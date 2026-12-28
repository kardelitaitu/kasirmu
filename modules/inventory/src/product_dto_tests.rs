use super::*;

use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour, icon) VALUES
            ('cat-drinks', 'Drinks', '#06b6d4', '');
         INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at) VALUES
            ('p1', 'LATTE', 'Caffè Latte', 450, 'USD', 'cat-drinks', '4901234567890', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p2', 'BAGEL', 'Plain Bagel', 250, 'USD', NULL, NULL, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty) VALUES ('p1', 50);",
    )
    .unwrap();
}

#[test]
fn map_products_to_dtos_maps_fields_and_stock() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let products = store.list_products().unwrap();
    let dtos = map_products_to_dtos(&store, products).unwrap();
    assert_eq!(dtos.len(), 2);

    let latte = dtos.iter().find(|p| p.sku == "LATTE").unwrap();
    assert_eq!(latte.id, "p1");
    assert_eq!(latte.name, "Caffè Latte");
    assert_eq!(latte.category.as_deref(), Some("Drinks"));
    assert_eq!(latte.price.minor_units, 450);
    assert_eq!(latte.price.currency, "USD");
    assert_eq!(latte.barcode.as_deref(), Some("4901234567890"));
    assert!(latte.in_stock);
    assert_eq!(latte.stock_qty, Some(50));
    assert!(latte.tax_rate_ids.is_empty());
    assert_eq!(latte.images.as_ref().map(Vec::len), Some(0));

    let bagel = dtos.iter().find(|p| p.sku == "BAGEL").unwrap();
    assert_eq!(bagel.category, None);
    assert_eq!(bagel.barcode, None);
    assert!(!bagel.in_stock);
}

#[test]
fn map_pwd_to_dto_none_stays_none() {
    let conn = fresh();
    let store = Store::new(&conn);
    assert!(map_pwd_to_dto(&store, None).unwrap().is_none());
}

#[test]
fn map_pwd_to_dto_maps_single_product() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let pwd = store.get_product("LATTE").unwrap();
    let dto = map_pwd_to_dto(&store, pwd).unwrap().unwrap();
    assert_eq!(dto.sku, "LATTE");
    assert_eq!(dto.price.minor_units, 450);
    assert!(dto.in_stock);
}

#[test]
fn map_products_to_dtos_propagates_tax_read_failure() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('p1', 'TEA', 'Green Tea', 275, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         DROP TABLE product_taxes;",
    )
    .unwrap();
    let store = Store::new(&conn);
    let products = store.list_products().unwrap();
    // A failed tax-assignment batch read must not degrade into an
    // empty `tax_rate_ids`: checkout would price the item untaxed.
    let err = map_products_to_dtos(&store, products).expect_err("failed tax read must propagate");
    let text = format!("{err:?}");
    assert!(text.contains("product_taxes"), "unexpected error: {text}");
}

#[test]
fn map_pwd_to_dto_propagates_tax_read_failure() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, barcode, created_at, updated_at) VALUES
            ('p1', 'LATTE', 'Caffè Latte', 450, 'USD', '4901234567890', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         DROP TABLE product_taxes;",
    )
    .unwrap();
    let store = Store::new(&conn);
    let pwd = store
        .lookup_product_with_details_by_barcode("4901234567890")
        .unwrap();
    let err = map_pwd_to_dto(&store, pwd).expect_err("failed tax read must propagate on lookup");
    let text = format!("{err:?}");
    assert!(text.contains("product_taxes"), "unexpected error: {text}");
}

/// Mutation pin (2026-12-28, Coding Agent #3): the DTO mapper survived
/// dropping the batch tax lookup, swapping image slot/position and
/// brand/rack_location, zeroing cost_minor, inverting is_active, and
/// hard-coding product_type to "retail", because the fixtures asserted
/// none of those fields with distinct values (tax_rate_ids was only ever
/// asserted empty). Seed distinct values everywhere — including per-SKU
/// tax assignments, so a lookup keyed by anything but the product's own
/// SKU is observable — and assert every field on both mapping paths.
#[test]
fn map_products_to_dtos_maps_every_field_and_per_sku_tax_assignments() {
    let conn = fresh();
    seed(&conn);
    conn.execute_batch(
        "UPDATE products SET cost_minor = 321, brand = 'BrandX', rack_location = 'A-01',
             notes = 'Some notes', unit = 'pcs', is_active = 1, popularity_score = 42.5,
             image_hash = 'deadbeef', price_updated_at = '2025-03-04T05:06:07.000Z'
         WHERE id = 'p1';
         UPDATE products SET product_type = 'restaurant' WHERE id = 'p2';
         INSERT INTO tax_rates (id, name, rate_bps) VALUES
             ('r-vat', 'VAT', 1100), ('r-city', 'City', 500), ('r-other', 'Other', 250);
         INSERT INTO product_taxes (product_sku, tax_rate_id) VALUES
             ('LATTE', 'r-vat'), ('LATTE', 'r-city'), ('BAGEL', 'r-other');
         INSERT INTO product_images (product_id, slot, hash, position) VALUES
             ('p1', 1, 'hash-primary', 7), ('p1', 2, 'hash-alt', 3);",
    )
    .unwrap();
    let store = Store::new(&conn);
    let dtos = map_products_to_dtos(&store, store.list_products().unwrap()).unwrap();

    let latte = dtos.iter().find(|p| p.sku == "LATTE").unwrap();
    let mut latte_tax = latte.tax_rate_ids.clone();
    latte_tax.sort();
    assert_eq!(latte_tax, vec!["r-city".to_string(), "r-vat".to_string()]);
    assert_eq!(latte.cost_minor, 321);
    assert_eq!(latte.brand.as_deref(), Some("BrandX"));
    assert_eq!(latte.rack_location.as_deref(), Some("A-01"));
    assert_eq!(latte.notes.as_deref(), Some("Some notes"));
    assert_eq!(latte.unit.as_deref(), Some("pcs"));
    assert!(latte.is_active);
    assert_eq!(latte.popularity_score, 42.5);
    assert_eq!(latte.image_hash.as_deref(), Some("deadbeef"));
    assert_eq!(latte.created_at, "2025-01-01T00:00:00.000Z");
    assert_eq!(latte.price_updated_at, "2025-03-04T05:06:07.000Z");
    assert_eq!(latte.product_type, "retail");
    let images = latte.images.as_ref().unwrap();
    assert_eq!(images.len(), 2);
    let primary = images.iter().find(|i| i.hash == "hash-primary").unwrap();
    assert_eq!((primary.slot, primary.position), (1, 7));
    let alt = images.iter().find(|i| i.hash == "hash-alt").unwrap();
    assert_eq!((alt.slot, alt.position), (2, 3));

    let bagel = dtos.iter().find(|p| p.sku == "BAGEL").unwrap();
    assert_eq!(bagel.tax_rate_ids, vec!["r-other".to_string()]);
    assert_eq!(bagel.product_type, "restaurant");

    // The single-product path resolves the same assignments.
    let single = map_pwd_to_dto(&store, store.get_product("LATTE").unwrap())
        .unwrap()
        .unwrap();
    let mut single_tax = single.tax_rate_ids.clone();
    single_tax.sort();
    assert_eq!(single_tax, vec!["r-city".to_string(), "r-vat".to_string()]);
    assert_eq!(single.cost_minor, 321);
    assert_eq!(single.brand.as_deref(), Some("BrandX"));
    assert!(single.is_active);
}
