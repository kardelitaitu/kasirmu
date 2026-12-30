//! Sibling tests for `products_stock_query.rs` — C18 P1.9.
//!
//! The discriminating direction: a write that JOINS the caller's transaction
//! disappears on rollback, while one that opens and commits its own does not.

use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

// ── PROBE: does a sync-replay adjustment leave a stale cached qty? ──
#[derive(Default)]
struct ProbeCache {
    inv: std::sync::Mutex<std::collections::HashMap<String, i64>>,
}
impl crate::cache::Cache for ProbeCache {
    fn get_product(&self, _s: &str) -> Option<crate::ProductWithDetails> {
        None
    }
    fn set_product(&self, _s: &str, _p: &crate::ProductWithDetails) {}
    fn invalidate_product(&self, _s: &str) {}
    fn get_inventory(&self, id: &str) -> Option<i64> {
        self.inv.lock().unwrap().get(id).copied()
    }
    fn set_inventory(&self, id: &str, q: i64) {
        self.inv.lock().unwrap().insert(id.to_string(), q);
    }
    fn invalidate_inventory(&self, id: &str) {
        self.inv.lock().unwrap().remove(id);
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

/// A sync-replay adjustment must not leave a stale cached quantity.
///
/// `adjust_stock_in_tx` writes the same three rows as its non-tx sibling
/// `adjust_stock_with_reason`, but it omitted the cache invalidation the
/// sibling performs. That omission is not cosmetic, because `get_stock`
/// serves the cache FIRST and populates it on a miss: a single read before a
/// replayed adjustment was enough to poison the entry, after which every
/// subsequent read served the pre-adjustment figure. Measured: the database
/// held 6 while `get_stock` returned 10 — a phantom 4 units a register would
/// sell against stock that does not exist.
///
/// This is also the second finding of the sibling-divergence class in this
/// audit, where the defect is visible only by comparing twin functions.
#[test]
#[allow(deprecated)] // the deprecated tx path is exactly what is under test
fn sync_replay_adjustment_invalidates_the_cached_quantity() {
    let conn = fresh();
    let cache = std::sync::Arc::new(ProbeCache::default());
    let s = Store::with_cache(&conn, cache.clone());
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('p1', 'SKU-1', 'Thing', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at)
         VALUES ('p1', 10, '2025-01-01T00:00:00.000Z');"
    )
    .unwrap();

    // A read populates the cache (get_stock caches on miss).
    let before = s.get_stock("p1").unwrap();
    assert_eq!(before, 10);
    assert_eq!(
        crate::cache::Cache::get_inventory(cache.as_ref(), "p1"),
        Some(10),
        "the read path caches on miss, which is what makes a missing
         invalidation destructive rather than merely wasteful"
    );

    // Sync replay adjusts stock inside its own transaction.
    let tx = conn.unchecked_transaction().unwrap();
    s.adjust_stock_in_tx(&tx, "SKU-1", -4).unwrap();
    tx.commit().unwrap();

    let raw: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'p1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let via_get_stock = s.get_stock("p1").unwrap();
    assert_eq!(raw, 6, "the adjustment itself must land");
    assert_eq!(
        via_get_stock, raw,
        "a replayed adjustment must not leave the cache serving the pre-adjustment quantity"
    );
}
/// P1.9 — `insert_stock_movement` joins an open transaction.
#[test]
fn insert_stock_movement_joins_a_caller_transaction() {
    let conn = fresh();

    let tx = conn.unchecked_transaction().unwrap();
    Store::new(&conn)
        .insert_stock_movement(
            "mv-rollback",
            "item-1",
            5,
            Some("test"),
            None,
            None,
            "default",
            "2025-01-01T00:00:00.000Z",
        )
        .unwrap();
    let inside: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE id = 'mv-rollback'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inside, 1, "visible inside the caller's transaction");
    tx.rollback().unwrap();

    let after: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE id = 'mv-rollback'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(after, 0, "a rolled-back caller must leave no ledger row");
}

/// A movement id is its own identity: re-inserting the same row is a no-op,
/// never a UNIQUE violation. A flattened CRDT envelope repeats ids across its
/// local/remote/extra deltas, and an abort there would drop the whole apply.
#[test]
fn insert_stock_movement_is_idempotent_by_id() {
    let conn = fresh();
    let store = Store::new(&conn);

    let insert = |delta: i64| {
        store.insert_stock_movement(
            "mv-once",
            "item-1",
            delta,
            Some("replay"),
            None,
            None,
            "default",
            "2025-01-01T00:00:00.000Z",
        )
    };

    insert(5).unwrap();
    // The same id again — different delta on purpose — must be a no-op.
    insert(999).unwrap();

    let rows: Vec<(i64, String)> = conn
        .prepare("SELECT delta, reason FROM stock_movements WHERE id = 'mv-once'")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(rows.len(), 1, "the id is stored once");
    assert_eq!(rows[0].0, 5, "the first write wins; a replay cannot mutate");
}

/// P1.9 — the autocommit arm still persists, so the join did not become a
/// silent no-op for every standalone caller.
#[test]
fn insert_stock_movement_still_commits_in_autocommit() {
    let conn = fresh();
    Store::new(&conn)
        .insert_stock_movement(
            "mv-auto",
            "item-1",
            7,
            None,
            None,
            None,
            "default",
            "2025-01-01T00:00:00.000Z",
        )
        .unwrap();
    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE id = 'mv-auto'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1, "the own-transaction arm must still persist");
    assert!(conn.is_autocommit(), "the owned transaction must be closed");
}

// ── Wave-2: stock query lookups, idempotent create, adjustment refusals ──

fn wave2_money(minor: i64, code: &str) -> crate::Money {
    crate::Money {
        minor_units: minor,
        currency: code.parse().unwrap(),
    }
}

fn wave2_count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Run `create_product_if_absent_with_tx` in its own transaction, committing
/// on success and rolling back (by dropping the tx) on refusal — the shape a
/// sync-replay caller has.
#[allow(clippy::too_many_arguments)]
fn wave2_create_absent(
    conn: &Connection,
    sku: &str,
    name: &str,
    price: crate::Money,
    category_id: Option<&str>,
    barcode: Option<&str>,
    initial_stock: i64,
    product_type: Option<&str>,
) -> Result<bool, CoreError> {
    let tx = conn.unchecked_transaction().unwrap();
    let created = Store::new(conn).create_product_if_absent_with_tx(
        &tx,
        sku,
        name,
        price,
        category_id,
        barcode,
        initial_stock,
        product_type,
    )?;
    tx.commit().unwrap();
    Ok(created)
}

#[test]
fn wave2_lookups_hit_and_miss_and_get_stock_cache_hit() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, created_at, updated_at)
         VALUES ('p1', 'SKU-1', 'Thing', 100, 'USD', 'service', '2025-01-01', '2025-01-01');
         INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p1', 7, '2025-01-01');",
    )
    .unwrap();
    let cache = std::sync::Arc::new(ProbeCache::default());
    let s = Store::with_cache(&conn, cache.clone());

    assert_eq!(s.product_id_by_sku("SKU-1").unwrap().as_deref(), Some("p1"));
    assert_eq!(s.product_id_by_sku("NOPE").unwrap(), None);
    assert_eq!(s.product_sku_by_id("p1").unwrap().as_deref(), Some("SKU-1"));
    assert_eq!(s.product_sku_by_id("nope").unwrap(), None);
    assert_eq!(
        s.product_type_by_id("p1").unwrap().as_deref(),
        Some("service")
    );
    assert_eq!(s.product_type_by_id("nope").unwrap(), None);

    // Unknown product and known product both read through the same door.
    assert_eq!(s.get_stock("nope").unwrap(), 0);
    assert_eq!(s.get_stock("p1").unwrap(), 7);
    // Cache hit: a raw write behind the cache is not served until invalidated.
    conn.execute("UPDATE inventory SET qty = 99 WHERE product_id = 'p1'", [])
        .unwrap();
    assert_eq!(s.get_stock("p1").unwrap(), 7, "cache hit serves cached qty");
    crate::cache::Cache::invalidate_inventory(cache.as_ref(), "p1");
    assert_eq!(s.get_stock("p1").unwrap(), 99);
}

#[test]
fn wave2_lookup_and_stock_errors_propagate_instead_of_reading_as_absent() {
    // A blob where text is expected is corruption, not a miss: the lookups
    // must surface Db rather than None/0, or a caller would recreate a
    // product that already exists.
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES (X'FF', 'BLOB-ID', 'Thing', 100, 'USD', '2025-01-01', '2025-01-01'),
                ('p2', X'FE', 'Other', 100, 'USD', '2025-01-01', '2025-01-01'),
                ('p3', 'SKU-3', 'Third', 100, 'USD', '2025-01-01', '2025-01-01');
         INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p3', 'not-a-number', '2025-01-01');",
    )
    .unwrap();
    let s = Store::new(&conn);
    assert!(matches!(
        s.product_id_by_sku("BLOB-ID"),
        Err(CoreError::Db(_))
    ));
    assert!(matches!(s.product_sku_by_id("p2"), Err(CoreError::Db(_))));
    assert!(matches!(s.get_stock("p3"), Err(CoreError::Db(_))));
}

#[test]
fn wave2_insert_stock_movement_in_tx_commits_rolls_back_and_refuses_duplicate() {
    let conn = fresh();
    let s = Store::new(&conn);

    let tx = conn.unchecked_transaction().unwrap();
    s.insert_stock_movement_in_tx(
        &tx,
        "mv-tx",
        "item-1",
        5,
        Some("receipt"),
        Some("term-1"),
        Some("user-1"),
        "store-1",
        "2025-01-01T00:00:00.000Z",
    )
    .unwrap();
    tx.commit().unwrap();
    let row: (i64, Option<String>, Option<String>, String) = conn
        .query_row(
            "SELECT delta, source_terminal_id, source_user_id, store_id \
             FROM stock_movements WHERE id = 'mv-tx'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        row,
        (
            5,
            Some("term-1".to_string()),
            Some("user-1".to_string()),
            "store-1".to_string()
        )
    );

    // Unlike the standalone twin (ON CONFLICT DO NOTHING), the in-tx form is
    // strict: a duplicate id inside a caller transaction is an error the
    // caller must see, and rolling back leaves the first row untouched.
    let tx = conn.unchecked_transaction().unwrap();
    let err = s.insert_stock_movement_in_tx(
        &tx,
        "mv-tx",
        "item-1",
        999,
        None,
        None,
        None,
        "store-1",
        "2025-01-02T00:00:00.000Z",
    );
    assert!(matches!(err, Err(CoreError::Db(_))), "got {err:?}");
    tx.rollback().unwrap();
    assert_eq!(
        wave2_count(&conn, "SELECT COUNT(*) FROM stock_movements"),
        1
    );
    assert_eq!(
        wave2_count(
            &conn,
            "SELECT delta FROM stock_movements WHERE id = 'mv-tx'"
        ),
        5
    );

    // Rollback of a fresh insert leaves no ledger row.
    let tx = conn.unchecked_transaction().unwrap();
    s.insert_stock_movement_in_tx(
        &tx,
        "mv-gone",
        "item-1",
        1,
        None,
        None,
        None,
        "store-1",
        "2025-01-01T00:00:00.000Z",
    )
    .unwrap();
    tx.rollback().unwrap();
    assert_eq!(
        wave2_count(
            &conn,
            "SELECT COUNT(*) FROM stock_movements WHERE id = 'mv-gone'"
        ),
        0
    );
}

#[test]
fn wave2_create_if_absent_retail_writes_product_stock_and_ledger_once() {
    let conn = fresh();
    // The in-tx wrapper (type always carried) with padded sku/name: stored trimmed.
    let tx = conn.unchecked_transaction().unwrap();
    let created = Store::new(&conn)
        .create_product_if_absent_in_tx(
            &tx,
            "  SKU-A  ",
            "  Apple  ",
            wave2_money(150, "USD"),
            None,
            Some("BAR-A"),
            5,
            "retail",
        )
        .unwrap();
    tx.commit().unwrap();
    assert!(created);

    let (id, sku, name): (String, String, String) = conn
        .query_row("SELECT id, sku, name FROM products", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((sku.as_str(), name.as_str()), ("SKU-A", "Apple"));
    assert_eq!(Store::new(&conn).get_stock(&id).unwrap(), 5);
    assert_eq!(
        wave2_count(
            &conn,
            "SELECT qty FROM stock_summary WHERE item_id = (SELECT id FROM products)"
        ),
        5
    );
    let movement: (i64, String) = conn
        .query_row(
            "SELECT delta, reason FROM stock_movements WHERE item_id = ?1",
            rusqlite::params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(movement, (5, "initial-stock".to_string()));

    // Idempotent replay: same payload (even unpadded) is a no-op, and a
    // different initial_stock is creation metadata, not a conflict — the
    // live quantity must not be reset by a replay.
    let replay = wave2_create_absent(
        &conn,
        "SKU-A",
        "Apple",
        wave2_money(150, "USD"),
        None,
        Some("BAR-A"),
        99,
        Some("retail"),
    )
    .unwrap();
    assert!(!replay, "identical replay reports not-created");
    assert_eq!(wave2_count(&conn, "SELECT COUNT(*) FROM products"), 1);
    assert_eq!(Store::new(&conn).get_stock(&id).unwrap(), 5);
    assert_eq!(
        wave2_count(&conn, "SELECT COUNT(*) FROM stock_movements"),
        1
    );
}

#[test]
fn wave2_create_if_absent_same_sku_different_payload_is_a_conflict() {
    let conn = fresh();
    assert!(
        wave2_create_absent(
            &conn,
            "SKU-A",
            "Apple",
            wave2_money(150, "USD"),
            None,
            Some("BAR-A"),
            5,
            Some("retail"),
        )
        .unwrap()
    );

    // Each single-field divergence must be refused, not silently discarded:
    // accepting any of these would record a sync receipt for a catalog
    // change that never landed.
    let variants = vec![
        (
            "Apricot",
            wave2_money(150, "USD"),
            None,
            Some("BAR-A"),
            Some("retail"),
        ),
        (
            "Apple",
            wave2_money(151, "USD"),
            None,
            Some("BAR-A"),
            Some("retail"),
        ),
        (
            "Apple",
            wave2_money(150, "EUR"),
            None,
            Some("BAR-A"),
            Some("retail"),
        ),
        (
            "Apple",
            wave2_money(150, "USD"),
            Some("cat-1"),
            Some("BAR-A"),
            Some("retail"),
        ),
        (
            "Apple",
            wave2_money(150, "USD"),
            None,
            Some("BAR-B"),
            Some("retail"),
        ),
        ("Apple", wave2_money(150, "USD"), None, None, Some("retail")),
        (
            "Apple",
            wave2_money(150, "USD"),
            None,
            Some("BAR-A"),
            Some("service"),
        ),
    ];
    for (name, price, category, barcode, ty) in variants {
        let err = wave2_create_absent(&conn, "SKU-A", name, price, category, barcode, 5, ty)
            .expect_err("divergent replay must conflict");
        assert!(
            matches!(
                err,
                CoreError::Conflict {
                    entity: "product",
                    field: "sku"
                }
            ),
            "name={name} category={category:?} barcode={barcode:?} type={ty:?}: got {err:?}"
        );
    }
    // Nothing moved.
    let (name, minor): (String, i64) = conn
        .query_row(
            "SELECT name, price_minor FROM products WHERE sku = 'SKU-A'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((name.as_str(), minor), ("Apple", 150));
    assert_eq!(wave2_count(&conn, "SELECT COUNT(*) FROM products"), 1);
}

#[test]
fn wave2_create_if_absent_service_and_zero_stock_write_no_stock_rows() {
    let conn = fresh();
    // Service: initial_stock is meaningless and must not create stock rows.
    assert!(
        wave2_create_absent(
            &conn,
            "SVC-1",
            "Car Wash",
            wave2_money(500, "USD"),
            None,
            None,
            10,
            Some("service"),
        )
        .unwrap()
    );
    // Retail at zero: product only, no inventory/ledger/summary rows.
    assert!(
        wave2_create_absent(
            &conn,
            "SKU-Z",
            "Zero",
            wave2_money(100, "USD"),
            None,
            None,
            0,
            Some("retail"),
        )
        .unwrap()
    );
    assert_eq!(wave2_count(&conn, "SELECT COUNT(*) FROM inventory"), 0);
    assert_eq!(
        wave2_count(&conn, "SELECT COUNT(*) FROM stock_movements"),
        0
    );
    assert_eq!(wave2_count(&conn, "SELECT COUNT(*) FROM stock_summary"), 0);

    // A replay whose payload carries no type (the product.created sync
    // shape) must recognise the service product, not conflict with it.
    let replay = wave2_create_absent(
        &conn,
        "SVC-1",
        "Car Wash",
        wave2_money(500, "USD"),
        None,
        None,
        0,
        None,
    )
    .unwrap();
    assert!(!replay);

    // Absent type on a genuine create defaults to retail, with stock rows.
    assert!(
        wave2_create_absent(
            &conn,
            "SKU-D",
            "Defaulted",
            wave2_money(100, "USD"),
            None,
            None,
            3,
            None,
        )
        .unwrap()
    );
    let ty: String = conn
        .query_row(
            "SELECT product_type FROM products WHERE sku = 'SKU-D'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ty, "retail");
    assert_eq!(
        wave2_count(&conn, "SELECT qty FROM inventory"),
        3,
        "only the defaulted retail product carries stock"
    );
}

#[test]
fn wave2_create_if_absent_refusals_write_nothing() {
    let conn = fresh();
    let long_sku = "S".repeat(51);
    let long_name = "N".repeat(256);
    let cases: Vec<(&str, &str, i64, i64, &str)> = vec![
        ("   ", "Name", 100, 0, "sku"),
        (&long_sku, "Name", 100, 0, "sku"),
        ("SKU-1", "  ", 100, 0, "name"),
        ("SKU-1", &long_name, 100, 0, "name"),
        ("SKU-1", "Name", -1, 0, "price"),
        ("SKU-1", "Name", 100, -1, "initial_stock"),
    ];
    for (sku, name, minor, stock, field) in cases {
        let err = wave2_create_absent(
            &conn,
            sku,
            name,
            wave2_money(minor, "USD"),
            None,
            None,
            stock,
            Some("retail"),
        )
        .expect_err("invalid create must be refused");
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "expected validation on {field}, got {err:?}"
        );
    }
    // Invalid UTF-8 currency bytes are a field refusal, not a panic or a
    // lossy write.
    let bad_currency = crate::Money {
        minor_units: 100,
        currency: crate::Currency([0xFF, 0xFF, 0xFF]),
    };
    let err = wave2_create_absent(
        &conn,
        "SKU-1",
        "Name",
        bad_currency,
        None,
        None,
        0,
        Some("retail"),
    )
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
    assert_eq!(wave2_count(&conn, "SELECT COUNT(*) FROM products"), 0);
    assert_eq!(wave2_count(&conn, "SELECT COUNT(*) FROM inventory"), 0);
}

#[test]
fn wave2_create_if_absent_rolls_back_with_the_caller() {
    let conn = fresh();
    let tx = conn.unchecked_transaction().unwrap();
    let created = Store::new(&conn)
        .create_product_if_absent_in_tx(
            &tx,
            "SKU-R",
            "Rolled Back",
            wave2_money(100, "USD"),
            None,
            None,
            4,
            "retail",
        )
        .unwrap();
    assert!(created);
    tx.rollback().unwrap();
    assert_eq!(wave2_count(&conn, "SELECT COUNT(*) FROM products"), 0);
    assert_eq!(wave2_count(&conn, "SELECT COUNT(*) FROM inventory"), 0);
    assert_eq!(
        wave2_count(&conn, "SELECT COUNT(*) FROM stock_movements"),
        0
    );
}

#[test]
#[allow(deprecated)]
fn wave2_adjust_stock_in_tx_refusals_and_first_stock_row() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('p1', 'SKU-1', 'Thing', 100, 'USD', '2025-01-01', '2025-01-01');",
    )
    .unwrap();
    let s = Store::new(&conn);

    // Unknown SKU is NotFound naming the SKU, inside the caller's tx.
    let tx = conn.unchecked_transaction().unwrap();
    let err = s.adjust_stock_in_tx(&tx, "NOPE", 1).unwrap_err();
    assert!(
        matches!(&err, CoreError::NotFound { entity: "product", id } if id == "NOPE"),
        "got {err:?}"
    );
    tx.rollback().unwrap();

    // No inventory row yet: previous qty reads as 0 and the adjustment
    // creates inventory, ledger and summary together.
    let tx = conn.unchecked_transaction().unwrap();
    assert_eq!(s.adjust_stock_in_tx(&tx, "SKU-1", 3).unwrap(), 3);
    tx.commit().unwrap();
    assert_eq!(s.get_stock("p1").unwrap(), 3);
    assert_eq!(
        wave2_count(&conn, "SELECT qty FROM stock_summary WHERE item_id = 'p1'"),
        3
    );

    // Driving stock negative is refused and writes no ledger row. The
    // first adjustment created a per-location summary row, so this second
    // one routes through the canonical writer and refuses with its typed
    // shortfall — the same variant the sync applier surfaces — not the
    // legacy Validation.
    let movements_before = wave2_count(&conn, "SELECT COUNT(*) FROM stock_movements");
    let tx = conn.unchecked_transaction().unwrap();
    let err = s.adjust_stock_in_tx(&tx, "SKU-1", -4).unwrap_err();
    assert!(
        matches!(
            &err,
            CoreError::InsufficientStockAtLocation {
                available_qty: 3,
                ..
            }
        ),
        "got {err:?}"
    );
    tx.rollback().unwrap();
    assert_eq!(s.get_stock("p1").unwrap(), 3);
    assert_eq!(
        wave2_count(&conn, "SELECT COUNT(*) FROM stock_movements"),
        movements_before
    );

    // Overflow is a range refusal, not a wrap to negative stock. The
    // summary row is the authoritative qty on the canonical path, so the
    // ceiling is set there (and on the aggregate, keeping the two in
    // agreement as every writer leaves them).
    conn.execute(
        "UPDATE inventory SET qty = ?1 WHERE product_id = 'p1'",
        rusqlite::params![i64::MAX],
    )
    .unwrap();
    conn.execute(
        "UPDATE stock_summary SET qty = ?1 WHERE item_id = 'p1'",
        rusqlite::params![i64::MAX],
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    let err = s.adjust_stock_in_tx(&tx, "SKU-1", 1).unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field: "qty", .. }),
        "got {err:?}"
    );
    tx.rollback().unwrap();
}

#[test]
#[allow(deprecated)]
fn wave2_adjust_stock_wrapper_adjusts_and_refuses_unknown_sku() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('p1', 'SKU-1', 'Thing', 100, 'USD', '2025-01-01', '2025-01-01');
         INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p1', 10, '2025-01-01');",
    )
    .unwrap();
    let s = Store::new(&conn);
    assert_eq!(s.adjust_stock("SKU-1", -4).unwrap(), 6);
    assert_eq!(s.get_stock("p1").unwrap(), 6);
    let err = s.adjust_stock("NOPE", 1).unwrap_err();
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
    assert_eq!(s.get_stock("p1").unwrap(), 6, "refusal changed nothing");
}

/// ADR-89 section 9 slice B: the legacy `adjust_stock_in_tx` arm
/// captures `stock.changed` at the canonical default location when
/// called through its existing (originator) signature; sync appliers
/// use the suppressed variant instead.
#[test]
#[allow(deprecated)]
fn webhook_stock_legacy_in_tx_arm_captures() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('p1', 'SKU-1', 'Thing', 100, 'USD', '2025-01-01', '2025-01-01');
         INSERT INTO inventory (product_id, qty, updated_at) VALUES ('p1', 10, '2025-01-01');",
    )
    .unwrap();
    let s = Store::new(&conn);

    let tx = conn.unchecked_transaction().unwrap();
    assert_eq!(s.adjust_stock_in_tx(&tx, "SKU-1", -4).unwrap(), 6);
    tx.commit().unwrap();

    let (event_type, entity_id, body): (String, String, String) = conn
        .query_row(
            "SELECT type, entity_id, body FROM webhook_events",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(event_type, "stock.changed");
    assert_eq!(
        entity_id,
        format!("p1:{}", crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID)
    );
    let data = serde_json::from_str::<serde_json::Value>(&body).unwrap()["data"].clone();
    assert_eq!(data["sku"], "SKU-1");
    assert_eq!(data["qty"], 6, "absolute qty");
    assert_eq!(data["delta"], -4);
    assert_eq!(data["reason"], "remote-sync");
}

/// The suppressed `adjust_stock_in_tx` variant (the sync-applier
/// door) captures nothing on either arm: the legacy stamp arm and
/// the multi-location canonical dispatch.
#[test]
#[allow(deprecated)]
fn webhook_stock_suppressed_in_tx_variant_captures_nothing() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('p1', 'SKU-1', 'Thing', 100, 'USD', '2025-01-01', '2025-01-01'),
                ('p2', 'SKU-2', 'Other', 100, 'USD', '2025-01-01', '2025-01-01');
         INSERT INTO inventory (product_id, qty, updated_at)
         VALUES ('p1', 10, '2025-01-01'), ('p2', 10, '2025-01-01');",
    )
    .unwrap();
    // p2 tracks per-location rows, so its adjustment dispatches
    // through the canonical writer at the canonical default location.
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
         VALUES ('p2', ?1, 10, '2025-01-01')",
        params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    let s = Store::new(&conn);

    let tx = conn.unchecked_transaction().unwrap();
    assert_eq!(
        s.adjust_stock_in_tx_suppressed(&tx, "SKU-1", -4).unwrap(),
        6
    );
    assert_eq!(
        s.adjust_stock_in_tx_suppressed(&tx, "SKU-2", -4).unwrap(),
        6
    );
    tx.commit().unwrap();

    let events: i64 = conn
        .query_row("SELECT COUNT(*) FROM webhook_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(events, 0, "sync-applied stock captures no webhook event");
    assert_eq!(
        s.get_stock("p1").unwrap(),
        6,
        "legacy arm still moves stock"
    );
    assert_eq!(
        s.get_stock("p2").unwrap(),
        6,
        "dispatch arm still moves stock"
    );
}
