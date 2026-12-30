//! Tests for product image storage (spec 0046b §3.2–3.3).
//!
//! Covers: slot bounds, menu invariant (set/clear), promotion on clear,
//! slot-1 mirror, version bumps, missing product, idempotent clear.

use super::*;
use crate::migrations::fresh_db;

/// Create a product with the given type and return its id.
fn seed_product(conn: &rusqlite::Connection, sku: &str, product_type: &str) -> String {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version)
         VALUES (?1, ?2, ?3, 1000, 'USD', ?4, 1)",
        rusqlite::params![
            format!("prod-{sku}"),
            sku,
            format!("Product {sku}"),
            product_type
        ],
    )
    .unwrap();
    format!("prod-{sku}")
}

/// Read the slot-1 mirror column.
fn image_hash(conn: &rusqlite::Connection, product_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT image_hash FROM products WHERE id = ?1",
        rusqlite::params![product_id],
        |row| row.get(0),
    )
    .unwrap()
}

/// Read the (slot, hash, position) rows for a product, ordered by slot.
fn image_rows(conn: &rusqlite::Connection, product_id: &str) -> Vec<(i32, String, i32)> {
    let mut stmt = conn
        .prepare(
            "SELECT slot, hash, position FROM product_images
             WHERE product_id = ?1 ORDER BY slot ASC",
        )
        .unwrap();
    let rows = stmt
        .query_map(rusqlite::params![product_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    rows.map(|r| r.unwrap()).collect()
}

fn version(conn: &rusqlite::Connection, product_id: &str) -> i64 {
    conn.query_row(
        "SELECT version FROM products WHERE id = ?1",
        rusqlite::params![product_id],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn set_image_writes_slot_1_and_mirror() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    store
        .set_product_image(&pid, 1, "abc123abc123abc1")
        .unwrap();

    assert_eq!(image_hash(&conn, &pid), Some("abc123abc123abc1".into()));
    assert_eq!(
        image_rows(&conn, &pid),
        vec![(1, "abc123abc123abc1".into(), 0)]
    );
    assert_eq!(version(&conn, &pid), 2);
}

#[test]
fn set_image_writes_alternative_slot_without_mirror() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    store
        .set_product_image(&pid, 1, "1111111111111111")
        .unwrap();
    store
        .set_product_image(&pid, 2, "2222222222222222")
        .unwrap();
    store
        .set_product_image(&pid, 3, "3333333333333333")
        .unwrap();

    assert_eq!(image_hash(&conn, &pid), Some("1111111111111111".into()));
    assert_eq!(
        image_rows(&conn, &pid),
        vec![
            (1, "1111111111111111".into(), 0),
            (2, "2222222222222222".into(), 0),
            (3, "3333333333333333".into(), 0)
        ]
    );
    assert_eq!(version(&conn, &pid), 4);
}

#[test]
fn set_image_replaces_existing_slot() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    store
        .set_product_image(&pid, 1, "5555555555555555")
        .unwrap();
    store
        .set_product_image(&pid, 1, "6666666666666666")
        .unwrap();

    assert_eq!(image_hash(&conn, &pid), Some("6666666666666666".into()));
    assert_eq!(
        image_rows(&conn, &pid),
        vec![(1, "6666666666666666".into(), 0)]
    );
}

#[test]
fn set_image_out_of_range_slot_rejected() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    let err = store
        .set_product_image(&pid, 0, "7777777777777777")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field: "slot", .. }));
    let err = store
        .set_product_image(&pid, 6, "7777777777777777")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field: "slot", .. }));
}

#[test]
fn set_image_menu_item_only_slot_1() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "M", "restaurant");

    store
        .set_product_image(&pid, 1, "7777777777777777")
        .unwrap();
    assert_eq!(image_hash(&conn, &pid), Some("7777777777777777".into()));

    let err = store
        .set_product_image(&pid, 2, "8888888888888888")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field: "slot", .. }));
}

#[test]
fn set_image_missing_product_not_found() {
    let conn = fresh_db();
    let store = Store::new(&conn);

    let err = store
        .set_product_image("missing", 1, "7777777777777777")
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "product",
            ..
        }
    ));
}

#[test]
fn clear_image_no_alternatives_clears_mirror() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    store
        .set_product_image(&pid, 1, "1111111111111111")
        .unwrap();
    store.clear_product_image(&pid, 1).unwrap();

    assert_eq!(image_hash(&conn, &pid), None);
    assert!(image_rows(&conn, &pid).is_empty());
}

#[test]
fn clear_image_promotes_first_alternative() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    store
        .set_product_image(&pid, 1, "1111111111111111")
        .unwrap();
    store
        .set_product_image(&pid, 2, "2222222222222222")
        .unwrap();
    store
        .set_product_image(&pid, 3, "3333333333333333")
        .unwrap();

    store.clear_product_image(&pid, 1).unwrap();

    // First alternative (lowest slot) is promoted to primary.
    assert_eq!(image_hash(&conn, &pid), Some("2222222222222222".into()));
    assert_eq!(
        image_rows(&conn, &pid),
        vec![
            (1, "2222222222222222".into(), 0),
            (3, "3333333333333333".into(), 0)
        ]
    );
}

#[test]
fn clear_image_menu_item_slot_1_refused() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "M", "restaurant");

    store
        .set_product_image(&pid, 1, "7777777777777777")
        .unwrap();

    let err = store.clear_product_image(&pid, 1).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field: "slot", .. }));
    // Image still intact
    assert_eq!(image_hash(&conn, &pid), Some("7777777777777777".into()));
}

#[test]
fn clear_image_alternative_only_deletes_row() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    store
        .set_product_image(&pid, 1, "1111111111111111")
        .unwrap();
    store
        .set_product_image(&pid, 2, "2222222222222222")
        .unwrap();

    store.clear_product_image(&pid, 2).unwrap();

    assert_eq!(image_hash(&conn, &pid), Some("1111111111111111".into()));
    assert_eq!(
        image_rows(&conn, &pid),
        vec![(1, "1111111111111111".into(), 0)]
    );
}

#[test]
fn clear_image_idempotent_when_absent() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    // Clearing a non-existent alternative is a no-op success
    store.clear_product_image(&pid, 4).unwrap();
    assert!(image_rows(&conn, &pid).is_empty());
}

#[test]
fn clear_image_missing_product_not_found() {
    let conn = fresh_db();
    let store = Store::new(&conn);

    let err = store.clear_product_image("missing", 1).unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "product",
            ..
        }
    ));
}

#[test]
fn set_image_dedupe_hash_stored_once_per_product_slot() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    // Same hash applied to two different products is stored once per slot
    // (content-addressed) — the DB only records the hash string.
    store
        .set_product_image(&pid, 1, "9999999999999999")
        .unwrap();
    let pid2 = seed_product(&conn, "B", "retail");
    store
        .set_product_image(&pid2, 1, "9999999999999999")
        .unwrap();

    assert_eq!(image_hash(&conn, &pid), Some("9999999999999999".into()));
    assert_eq!(image_hash(&conn, &pid2), Some("9999999999999999".into()));
    // Only one physical file would exist; DB holds two references.
}

#[test]
fn list_product_images_returns_slots_in_order() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    // Empty list for a product with no images.
    assert!(store.list_product_images(&pid).unwrap().is_empty());

    store
        .set_product_image(&pid, 1, "1111111111111111")
        .unwrap();
    store
        .set_product_image(&pid, 2, "2222222222222222")
        .unwrap();
    store
        .set_product_image(&pid, 5, "4444444444444444")
        .unwrap();

    let images = store.list_product_images(&pid).unwrap();
    assert_eq!(
        images,
        vec![
            ProductImage {
                slot: 1,
                hash: "1111111111111111".into(),
                position: 0
            },
            ProductImage {
                slot: 2,
                hash: "2222222222222222".into(),
                position: 0
            },
            ProductImage {
                slot: 5,
                hash: "4444444444444444".into(),
                position: 0
            },
        ]
    );
}

#[test]
fn list_product_images_missing_product_returns_empty() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    assert!(store.list_product_images("missing").unwrap().is_empty());
}

#[test]
fn set_image_refuses_hash_outside_the_hash16_grammar() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");
    for bad in ["../escape", "0123456789ABCDEF", "abc123", ""] {
        let err = store
            .set_product_image(&pid, 1, bad)
            .expect_err("set_product_image must refuse a non-hash16 hash");
        assert!(
            matches!(err, CoreError::Validation { field: "hash", .. }),
            "set_product_image({bad:?}) must be a hash validation error, got {err:?}"
        );
    }
    assert_eq!(image_hash(&conn, &pid), None, "mirror must stay unset");
    assert!(image_rows(&conn, &pid).is_empty(), "no row may be stored");
    assert_eq!(
        version(&conn, &pid),
        1,
        "a refused set must not bump version"
    );
}

// ── ADR-89 v1.1 slice C: image capture seat ──────────────────────────

fn adr89_image_events(conn: &rusqlite::Connection) -> Vec<serde_json::Value> {
    let mut stmt = conn
        .prepare(
            "SELECT body FROM webhook_events WHERE type = 'product.updated' ORDER BY entity_id",
        )
        .unwrap();
    stmt.query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|body| serde_json::from_str(&body.unwrap()).unwrap())
        .collect()
}

#[test]
fn adr89_image_capture_only_on_a_real_hash_change() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");

    store
        .set_product_image(&pid, 1, "1111111111111111")
        .unwrap();
    let events = adr89_image_events(&conn);
    assert_eq!(events.len(), 1, "got {events:?}");
    assert_eq!(events[0]["data"]["sku"], "A");
    assert_eq!(events[0]["data"]["id"], pid);
    assert_eq!(events[0]["data"]["version"], 2, "version after the bump");
    assert_eq!(
        events[0]["data"]["changed_fields"],
        serde_json::json!(["image_hash"])
    );

    // Re-setting the identical hash bumps the version (existing
    // contract) but is not a real change: the coalesced event must
    // keep the earlier version.
    store
        .set_product_image(&pid, 1, "1111111111111111")
        .unwrap();
    assert_eq!(version(&conn, &pid), 3);
    assert_eq!(adr89_image_events(&conn)[0]["data"]["version"], 2);

    // A different alternative slot is a real assignment change.
    store
        .set_product_image(&pid, 2, "2222222222222222")
        .unwrap();
    assert_eq!(adr89_image_events(&conn)[0]["data"]["version"], 4);

    // Clearing it is a change; clearing the now-absent slot is not.
    store.clear_product_image(&pid, 2).unwrap();
    assert_eq!(adr89_image_events(&conn)[0]["data"]["version"], 5);
    store.clear_product_image(&pid, 2).unwrap();
    assert_eq!(version(&conn, &pid), 6);
    assert_eq!(adr89_image_events(&conn)[0]["data"]["version"], 5);

    // Clearing the primary with no alternative changes the mirror;
    // clearing it again does not.
    store.clear_product_image(&pid, 1).unwrap();
    assert_eq!(adr89_image_events(&conn)[0]["data"]["version"], 7);
    store.clear_product_image(&pid, 1).unwrap();
    assert_eq!(version(&conn, &pid), 8);
    assert_eq!(adr89_image_events(&conn)[0]["data"]["version"], 7);
    assert_eq!(adr89_image_events(&conn).len(), 1, "one coalesced event");
}

#[test]
fn adr89_clear_primary_promoting_an_alternative_captures() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    let pid = seed_product(&conn, "A", "retail");
    store
        .set_product_image(&pid, 1, "1111111111111111")
        .unwrap();
    store
        .set_product_image(&pid, 2, "2222222222222222")
        .unwrap();
    store.clear_product_image(&pid, 1).unwrap();
    assert_eq!(image_hash(&conn, &pid), Some("2222222222222222".into()));
    let events = adr89_image_events(&conn);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["data"]["version"], 4);
    assert_eq!(
        events[0]["data"]["changed_fields"],
        serde_json::json!(["image_hash"])
    );
}
