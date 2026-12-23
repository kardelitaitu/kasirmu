use rusqlite::Connection;

use super::*;
use crate::db::Store;

fn in_memory_db_with_schema() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE locations (
            id TEXT PRIMARY KEY,
            tenant_id TEXT NOT NULL DEFAULT 'default',
            index_id INTEGER
        );
        CREATE TABLE sales (
            id TEXT PRIMARY KEY,
            tenant_id TEXT NOT NULL DEFAULT 'default',
            store_id TEXT NOT NULL,
            terminal_id TEXT,
            display_code TEXT,
            total_minor INTEGER NOT NULL DEFAULT 0,
            currency TEXT NOT NULL DEFAULT 'IDR',
            status TEXT NOT NULL DEFAULT 'completed'
                CHECK (status IN ('active', 'pending', 'completed', 'voided', 'refunded')),
            faktur_pajak_nsfp TEXT,
            faktur_pajak_kode_transaksi TEXT NOT NULL DEFAULT '01',
            faktur_pajak_status TEXT NOT NULL DEFAULT '00',
            created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
        );",
    )
    .unwrap();
    conn
}

#[test]
fn validate_nsfp_accepts_valid_13_digits() {
    assert!(validate_nsfp("2600000000001").is_ok());
    assert!(validate_nsfp("2500000000123").is_ok());
    assert!(validate_nsfp("  2600000000001  ").is_ok());
}

#[test]
fn validate_nsfp_rejects_invalid_inputs() {
    assert!(validate_nsfp("").is_err());
    assert!(validate_nsfp("12345").is_err()); // too short
    assert!(validate_nsfp("26000000000001").is_err()); // 14 digits (too long)
    assert!(validate_nsfp("260000000000A").is_err()); // alphanumeric
    assert!(validate_nsfp("26-0000000001").is_err()); // contains hyphen
}

#[test]
fn validate_kode_transaksi_accepts_djp_codes() {
    for code in &["01", "02", "03", "04", "05", "06", "07", "08", "09", "10"] {
        assert!(validate_kode_transaksi(code).is_ok());
    }
}

#[test]
fn validate_kode_transaksi_rejects_out_of_range() {
    assert!(validate_kode_transaksi("00").is_err());
    assert!(validate_kode_transaksi("11").is_err());
    assert!(validate_kode_transaksi("99").is_err());
    assert!(validate_kode_transaksi("XX").is_err());
}

#[test]
fn format_faktur_pajak_17_assembles_correctly() {
    let formatted = format_faktur_pajak_17("01", "00", "2600000000123");
    assert_eq!(formatted, "01002600000000123");
    assert_eq!(formatted.len(), 17);
}

#[test]
fn get_faktur_pajak_returns_none_when_unstamped() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);

    conn.execute(
        "INSERT INTO sales (id, store_id) VALUES ('sale-1', 'loc-1')",
        [],
    )
    .unwrap();

    let result = store.get_faktur_pajak("sale-1").unwrap();
    assert_eq!(result, None);
}

#[test]
fn stamp_faktur_pajak_updates_sale_and_formats_17_digits() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);

    conn.execute(
        "INSERT INTO sales (id, store_id) VALUES ('sale-1', 'loc-1')",
        [],
    )
    .unwrap();

    let stamped = store
        .stamp_faktur_pajak("sale-1", "2600000000123", Some("01"))
        .unwrap();

    assert_eq!(stamped.nsfp, "2600000000123");
    assert_eq!(stamped.kode_transaksi, "01");
    assert_eq!(stamped.status, "00");
    assert_eq!(stamped.formatted, "01002600000000123");

    // Read back via get_faktur_pajak
    let read = store.get_faktur_pajak("sale-1").unwrap().unwrap();
    assert_eq!(read, stamped);

    // Batch read map
    let map = store
        .get_faktur_pajak_map(&["sale-1".to_string(), "sale-2".to_string()])
        .unwrap();
    assert_eq!(map.len(), 1);
    assert_eq!(map.get("sale-1"), Some(&stamped));
}

#[test]
fn stamp_faktur_pajak_defaults_kode_transaksi_to_01() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);

    conn.execute(
        "INSERT INTO sales (id, store_id) VALUES ('sale-2', 'loc-1')",
        [],
    )
    .unwrap();

    let stamped = store
        .stamp_faktur_pajak("sale-2", "2600000000456", None)
        .unwrap();

    assert_eq!(stamped.kode_transaksi, "01");
    assert_eq!(stamped.status, "00");
    assert_eq!(stamped.formatted, "01002600000000456");
}

#[test]
fn stamp_faktur_pajak_returns_not_found_for_missing_sale() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);

    let err = store
        .stamp_faktur_pajak("nonexistent-sale", "2600000000123", None)
        .unwrap_err();

    match err {
        CoreError::NotFound { entity, id } => {
            assert_eq!(entity, "sale");
            assert_eq!(id, "nonexistent-sale");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
}

#[test]
fn stamp_faktur_pajak_refuses_a_sale_that_never_settled() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);

    // A real DJP number must not be consumed by a transaction that does not exist:
    // pending/active is an open bill, voided was cancelled before (or after) payment.
    for (id, status) in [
        ("sale-pending", "pending"),
        ("sale-active", "active"),
        ("sale-voided", "voided"),
    ] {
        conn.execute(
            "INSERT INTO sales (id, store_id, status) VALUES (?1, 'loc-1', ?2)",
            rusqlite::params![id, status],
        )
        .unwrap();

        let stamped = store.stamp_faktur_pajak(id, "2600000000123", None);
        assert!(
            stamped.is_err(),
            "a {status} sale must not take a DJP e-Faktur number"
        );
        let err = stamped.unwrap_err();

        match err {
            CoreError::Validation { field, message } => {
                assert_eq!(&field[..], "faktur_pajak");
                assert!(
                    message.contains(status),
                    "the refusal should name the status it refused: {message}"
                );
            }
            other => panic!("expected a Validation refusal for a {status} sale, got {other:?}"),
        }

        assert_eq!(
            store.get_faktur_pajak(id).unwrap(),
            None,
            "a refused stamp must not persist any part of the e-Faktur"
        );
    }
}

#[test]
fn stamp_faktur_pajak_does_not_report_a_read_failure_as_a_missing_sale() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);
    // A sales table that cannot be read is not a sale that does not exist: collapsing
    // the read error into NotFound tells the operator the row is gone (COR-25R class).
    conn.execute_batch("DROP TABLE sales").unwrap();

    let err = store
        .stamp_faktur_pajak("sale-1", "2600000000123", None)
        .unwrap_err();

    assert!(
        !matches!(err, CoreError::NotFound { .. }),
        "an unreadable sales table must surface as itself, got {err:?}"
    );
}

#[test]
fn create_faktur_pengganti_fails_for_unstamped_sale() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);

    conn.execute(
        "INSERT INTO sales (id, store_id) VALUES ('sale-3', 'loc-1')",
        [],
    )
    .unwrap();

    let err = store.create_faktur_pengganti("sale-3").unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(&field[..], "faktur_pajak");
            assert!(message.contains("has no approved NSFP"));
        }
        other => panic!("expected Validation, got {other:?}"),
    }
}

#[test]
fn create_faktur_pengganti_increments_status_and_preserves_nsfp() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);

    conn.execute(
        "INSERT INTO sales (id, store_id) VALUES ('sale-4', 'loc-1')",
        [],
    )
    .unwrap();

    // Initial stamp
    let initial = store
        .stamp_faktur_pajak("sale-4", "2600000000789", Some("01"))
        .unwrap();
    assert_eq!(initial.status, "00");
    assert_eq!(initial.formatted, "01002600000000789");

    // First replacement: status 00 -> 01
    let rev1 = store.create_faktur_pengganti("sale-4").unwrap();
    assert_eq!(rev1.nsfp, "2600000000789"); // NSFP intact!
    assert_eq!(rev1.status, "01");
    assert_eq!(rev1.formatted, "01012600000000789");

    // Second replacement: status 01 -> 02
    let rev2 = store.create_faktur_pengganti("sale-4").unwrap();
    assert_eq!(rev2.nsfp, "2600000000789"); // NSFP still intact!
    assert_eq!(rev2.status, "02");
    assert_eq!(rev2.formatted, "01022600000000789");

    // Check read-back
    let current = store.get_faktur_pajak("sale-4").unwrap().unwrap();
    assert_eq!(current, rev2);
}

/// `EFAKTUR-RESTAMP-RESETS-PENGGANTI-01`. The status code IS the replacement
/// counter: a sale at `02` has had two faktur pengganti issued against it. Nothing
/// stopped a second stamp, and the stamp sets `faktur_pajak_status = '00'` — so
/// re-stamping a corrected invoice silently reset the revision chain to "no
/// replacements yet" and overwrote the approved NSFP, which is the invoice's DJP
/// identity. A mistyped NSFP has exactly one sanctioned remedy (a pengganti), so the
/// stamp refuses a sale that already carries one.
#[test]
fn a_stamped_sale_cannot_be_restamped_and_lose_its_pengganti_chain() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);

    conn.execute(
        "INSERT INTO sales (id, store_id) VALUES ('sale-restamp', 'loc-1')",
        [],
    )
    .unwrap();

    store
        .stamp_faktur_pajak("sale-restamp", "2600000000123", Some("01"))
        .unwrap();
    store.create_faktur_pengganti("sale-restamp").unwrap();
    store.create_faktur_pengganti("sale-restamp").unwrap();

    let refused = store
        .stamp_faktur_pajak("sale-restamp", "2600000000999", Some("01"))
        .unwrap_err();
    match &refused {
        CoreError::Validation { field, message } => {
            assert_eq!(&field[..], "faktur_pajak");
            assert!(
                message.contains("pengganti"),
                "the refusal must point at the sanctioned remedy, got: {message}"
            );
        }
        other => panic!("expected a Validation refusal, got {other:?}"),
    }

    let current = store.get_faktur_pajak("sale-restamp").unwrap().unwrap();
    assert_eq!(
        current.nsfp, "2600000000123",
        "the approved NSFP must survive"
    );
    assert_eq!(current.status, "02", "the pengganti chain must survive");
}

/// `EFAKTUR-PENGGANTI-IGNORES-SALE-STATUS-01`. The stamp refuses a sale that is not
/// `completed`, because an e-Faktur describes a sale that happened. The replacement
/// path had no such guard: void the sale, and `create_faktur_pengganti` still issued
/// a revision — a DJP-visible replacement invoice for a sale the shop has voided, with
/// the counter advancing. The UPDATE also carried no status predicate, so a sale
/// voided between the read and the write kept the same window the stamp closes.
#[test]
fn a_voided_sale_cannot_receive_a_faktur_pengganti() {
    let conn = in_memory_db_with_schema();
    let store = Store::new(&conn);

    conn.execute(
        "INSERT INTO sales (id, store_id) VALUES ('sale-void', 'loc-1')",
        [],
    )
    .unwrap();
    store
        .stamp_faktur_pajak("sale-void", "2600000000456", Some("01"))
        .unwrap();

    conn.execute(
        "UPDATE sales SET status = 'voided' WHERE id = 'sale-void'",
        [],
    )
    .unwrap();

    let refused = store.create_faktur_pengganti("sale-void").unwrap_err();
    match &refused {
        CoreError::Validation { field, message } => {
            assert_eq!(&field[..], "faktur_pajak");
            assert!(
                message.contains("voided"),
                "the refusal must name the sale status, got: {message}"
            );
        }
        other => panic!("expected a Validation refusal, got {other:?}"),
    }

    let current = store.get_faktur_pajak("sale-void").unwrap().unwrap();
    assert_eq!(current.status, "00", "no replacement may have been issued");
}
