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
