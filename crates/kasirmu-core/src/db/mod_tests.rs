//! Tests for the `Store` facade helpers in `db/mod.rs`.
//!
//! Covers the pure and query-level logic that previously had no coverage: the
//! online backup path, `check_integrity`, `check_tenant_integrity`, and the
//! `row_to_product` row mapper. Backup durability — atomic promotion and
//! generation rotation — lives in the sibling `recovery_tests.rs`.

use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

/* ── backup / repair_to ─────────────────────────────────────────── */

#[test]
fn backup_creates_valid_copy() {
    let conn = fresh();
    let s = store(&conn);
    // Insert a row so the copy has content.
    s.set_setting("audit.key", "value").unwrap();

    // The guard owns the directory and deletes it on drop.
    let scratch = kasirmu_test_support::ScratchDir::new("db-backup");
    let dir = scratch.path();
    let path = dir.join("backup.sqlite");

    s.backup(&path.to_string_lossy()).unwrap();
    assert!(path.exists());

    // The copy is a valid DB containing the row.
    let copy = rusqlite::Connection::open(&path).unwrap();
    let got: Option<String> = copy
        .query_row(
            "SELECT value FROM settings WHERE key = 'audit.key'",
            [],
            |r| r.get(0),
        )
        .ok();
    assert_eq!(got.as_deref(), Some("value"));
    // Close the read-only copy before the guard drops so Windows can remove
    // the dir (an open handle would make the removal fail, leaving the
    // fixture behind for the next run).
    drop(copy); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/* ── check_integrity ────────────────────────────────────────────── */

#[test]
fn check_integrity_passes_on_healthy_db() {
    let conn = fresh();
    let s = store(&conn);
    assert!(s.check_integrity().is_ok());
}

/* ── check_tenant_integrity ─────────────────────────────────────── */

#[test]
fn tenant_integrity_passes_when_no_foreign_rows() {
    let conn = fresh();
    let s = store(&conn);
    // Fresh DB has no rows — no foreign tenant rows possible.
    assert!(s.check_tenant_integrity().is_ok());
}

#[test]
fn tenant_integrity_detects_foreign_rows() {
    let conn = fresh();
    let s = store(&conn);
    // A product row must carry tenant_id = 'default'. Planting one with a
    // different tenant must trip the guard.
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, created_at, updated_at)
         VALUES ('p-1', 'SKU-X', 'Foreign', 100, 'IDR', 'other-tenant', '2026-01-01', '2026-01-01')",
        [],
    )
    .unwrap();

    let err = s.check_tenant_integrity().unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("foreign-tenant"),
        "error names the failure: {msg}"
    );
    assert!(
        msg.contains("products"),
        "error names the offending table: {msg}"
    );
}

/* ── row_to_product ─────────────────────────────────────────────── */

#[test]
fn row_to_product_maps_full_row() {
    let conn = fresh();
    // products.category_id is a FK — the category must exist first.
    conn.execute(
        "INSERT INTO categories (id, name, created_at, updated_at)
         VALUES ('cat-1', 'Widgets', '2026-01-01', '2026-01-01')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at, price_updated_at, product_type, track_serial, version, cost_minor, brand, rack_location, notes, unit, is_active)
         VALUES ('p-1', 'SKU-1', 'Widget', 2500, 'IDR', 'cat-1', '8991234567890', '2026-01-01', '2026-01-02', '2026-01-03', 'retail', 1, 3, 1500, 'Acme', 'A-1', 'note', 'pc', 1)",
        [],
    )
    .unwrap();

    let mut stmt = conn
        .prepare("SELECT * FROM products WHERE id = 'p-1'")
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    let row = rows.next().unwrap().unwrap();
    let (product, raw_is_active, _raw_track_serial) = row_to_product(row).unwrap();
    assert_eq!(raw_is_active, 1, "mapper carries the raw is_active out");

    assert_eq!(product.id, "p-1");
    assert_eq!(product.sku.as_str(), "SKU-1");
    assert_eq!(product.name, "Widget");
    assert_eq!(product.price.minor_units, 2500);
    assert_eq!(
        std::str::from_utf8(&product.price.currency.0).unwrap(),
        "IDR"
    );
    assert_eq!(product.category_id.as_deref(), Some("cat-1"));
    assert_eq!(
        product.barcode.as_ref().map(foundation::Barcode::as_str),
        Some("8991234567890")
    );
    assert!(product.track_serial);
    assert_eq!(product.version, 3);
    assert_eq!(product.cost_minor, 1500);
    assert_eq!(product.brand.as_deref(), Some("Acme"));
    assert_eq!(product.rack_location.as_deref(), Some("A-1"));
    assert_eq!(product.notes.as_deref(), Some("note"));
    assert_eq!(product.unit.as_deref(), Some("pc"));
    assert!(product.is_active);
}

#[test]
fn row_to_product_defaults_optional_columns() {
    // A minimal insert — every optional column must default safely.
    let conn = fresh();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('p-2', 'SKU-2', 'Bare', 100, 'USD', '2026-01-01', '2026-01-01')",
        [],
    )
    .unwrap();

    let mut stmt = conn
        .prepare("SELECT * FROM products WHERE id = 'p-2'")
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    let row = rows.next().unwrap().unwrap();
    let (product, raw_is_active, _raw_track_serial) = row_to_product(row).unwrap();
    assert_eq!(raw_is_active, 1, "mapper carries the raw is_active out");

    assert_eq!(product.sku.as_str(), "SKU-2");
    assert_eq!(product.price.minor_units, 100);
    assert_eq!(
        std::str::from_utf8(&product.price.currency.0).unwrap(),
        "USD"
    );
    // Optional fields default.
    assert!(product.category_id.is_none());
    assert!(product.barcode.is_none());
    assert!(!product.track_serial);
    assert_eq!(product.version, 1);
    assert_eq!(product.cost_minor, 0);
    assert!(product.brand.is_none());
    assert!(product.is_active, "is_active defaults to true (1)");
}

#[test]
fn row_to_product_fails_on_invalid_currency() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('p-3', 'SKU-3', 'BadCur', 100, 'NOTACUR', '2026-01-01', '2026-01-01')",
        [],
    )
    .unwrap();

    let mut stmt = conn
        .prepare("SELECT * FROM products WHERE id = 'p-3'")
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    let row = rows.next().unwrap().unwrap();
    assert!(row_to_product(row).is_err(), "invalid currency must error");
}

#[test]
fn row_to_product_fails_when_a_read_column_is_missing() {
    // The mapper reads ten columns through `unwrap_or(..)`, each of which turned
    // a real read error into a plausible default: a missing column, a type
    // mismatch or a corrupt page would have produced a product silently
    // carrying `cost_minor: 0`, `version: 1` or `is_active: false` instead of an
    // error. `row_to_product` maps EVERY product in every listing, so that is a
    // wrong catalogue rather than one bad row.
    //
    // `row_to_product_defaults_optional_columns` above already proves the
    // defaults that matter come from the SCHEMA (`version INTEGER NOT NULL
    // DEFAULT 1`, `cost_minor INTEGER NOT NULL DEFAULT 0`, `is_active INTEGER
    // NOT NULL DEFAULT 1`), so removing them from the mapper loses no default.
    // This pin proves the reads now report their failure.
    let conn = fresh();
    let mut stmt = conn
        .prepare(
            // Every column read with `?` is supplied, so the ONLY thing that can
            // fail is one of the ten that used `unwrap_or`.
            "SELECT 'p-x' AS id, 'SKU-X' AS sku, 'X' AS name, 100 AS price_minor, \
                    'USD' AS currency, '2026-01-01' AS created_at, \
                    '2026-01-01' AS updated_at, \
                    '2026-01-01' AS price_updated_at, \
                    'retail' AS product_type, NULL AS category_id, NULL AS barcode",
        )
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    let row = rows.next().unwrap().unwrap();
    let err = row_to_product(row).expect_err("a missing column must not default");
    assert!(
        matches!(err, rusqlite::Error::InvalidColumnName(_)),
        "expected the missing column to be named, got {err:?}"
    );
}

#[cfg(unix)]
#[test]
fn backup_destination_and_generations_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let conn = fresh();
    let s = store(&conn);
    s.set_setting("audit.key", "value").unwrap();
    let scratch = kasirmu_test_support::ScratchDir::new("db-backup-modes");
    let path = scratch.path().join("kasir.db.backup.db");
    // Two backups so a rotated generation exists beside the destination.
    s.backup(&path.to_string_lossy()).unwrap();
    s.backup(&path.to_string_lossy()).unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    let gen1 = scratch.path().join("kasir.db.backup.1.db");
    assert!(gen1.exists());
    assert_eq!(mode(&gen1), 0o600);
}
