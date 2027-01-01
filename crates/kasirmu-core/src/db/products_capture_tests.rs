//! Tests for the ADR-89 v1.1 product capture seats. The
//! end-to-end seat behaviour is covered in `products_crud_tests`;
//! these pin the helpers directly.

use super::*;

fn seed(conn: &rusqlite::Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, brand, version)
         VALUES ('prod-1', 'SKU-A', 'Apple', 100, 'USD', 'Acme', 3);",
    )
    .unwrap();
}

#[test]
fn pre_image_reads_refuse_a_missing_sku_as_not_found() {
    let conn = crate::migrations::fresh_db();
    let tx = conn.unchecked_transaction().unwrap();
    let err = read_product_pre_image(&tx, "NOPE").unwrap_err();
    assert!(
        matches!(&err, CoreError::NotFound { entity: "product", id } if id == "NOPE"),
        "got {err:?}"
    );
    let err = read_product_attribute_pre_image(&tx, "NOPE").unwrap_err();
    assert!(
        matches!(&err, CoreError::NotFound { entity: "product", id } if id == "NOPE"),
        "got {err:?}"
    );
}

#[test]
fn attribute_capture_excludes_local_only_fields() {
    let conn = crate::migrations::fresh_db();
    seed(&conn);
    let tx = conn.unchecked_transaction().unwrap();
    let pre = read_product_attribute_pre_image(&tx, "SKU-A").unwrap();
    // Same brand, plus local-only changes: empty capturable diff.
    let attrs = UpdateProductAttributes {
        cost_minor: Some(42),
        brand: Some(Some("Acme".to_string())),
        notes: Some(Some("local".to_string())),
        default_supplier_id: Some(None),
        ..UpdateProductAttributes::default()
    };
    capture_product_attributes_in_tx(&tx, "SKU-A", &pre, &attrs).unwrap();
    tx.commit().unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM webhook_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0, "excluded/same-value patch captures nothing");
}

#[test]
fn normalise_barcode_blanks_to_none_and_trims() {
    assert_eq!(normalise_barcode(None), None);
    assert_eq!(normalise_barcode(Some("   ")), None);
    assert_eq!(normalise_barcode(Some(" 8991 ")), Some("8991".to_string()));
}
