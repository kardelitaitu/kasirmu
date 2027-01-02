use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

#[test]
fn get_customer_delegates_to_repository() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO customers (id, name, currency) VALUES ('c-1', 'Alice', 'USD')",
        [],
    )
    .unwrap();
    let c = CrmService::get_customer(&conn, "c-1").unwrap().unwrap();
    assert_eq!(c.name, "Alice");
}

#[test]
fn get_customer_missing_returns_none() {
    let conn = fresh();
    assert!(CrmService::get_customer(&conn, "nope").unwrap().is_none());
}

#[test]
fn create_customer_persists() {
    let mut conn = fresh();
    let c = Customer {
        id: "c-2".into(),
        name: "Bob".into(),
        email: None,
        phone: None,
        loyalty_points: 0,
        total_spent_minor: 0,
        currency: "USD".into(),
        notes: String::default(),
        created_at: String::default(),
        updated_at: String::default(),
    };
    CrmService::create_customer(&mut conn, &c).unwrap();
    let loaded = CrmService::get_customer(&conn, "c-2").unwrap().unwrap();
    assert_eq!(loaded.name, "Bob");
}

// ── Mutation slice 2 (Coding Agent #3, 2026-12-29): survivors ────────────

fn make_service_customer(id: &str) -> Customer {
    Customer {
        id: id.into(),
        name: "Service".into(),
        email: None,
        phone: None,
        loyalty_points: 0,
        total_spent_minor: 0,
        currency: "IDR".into(),
        notes: String::default(),
        created_at: String::default(),
        updated_at: String::default(),
    }
}

/// The service must propagate the repository's refusal of a negative
/// balance, not report success while persisting nothing (or worse).
#[test]
fn create_customer_refuses_negative_balance_and_persists_nothing() {
    let mut conn = fresh();
    let mut c = make_service_customer("svc-neg");
    c.loyalty_points = -5;
    let err = CrmService::create_customer(&mut conn, &c).unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "loyalty_points"),
        "expected Validation on loyalty_points, got {err:?}"
    );
    assert!(
        CrmService::get_customer(&conn, "svc-neg")
            .unwrap()
            .is_none()
    );
}

/// A database failure through the service surfaces as an error, never as
/// "no such customer".
#[test]
fn get_customer_surfaces_database_error_not_none() {
    let conn = fresh();
    conn.execute("DROP TABLE customers", []).unwrap();
    let result = CrmService::get_customer(&conn, "c-1");
    assert!(
        result.is_err(),
        "expected Err on missing table, got {result:?}"
    );
}

/// A duplicate create through the service surfaces the database refusal,
/// preserves the original row, and leaves the connection usable: the
/// failed transaction rolls back instead of wedging later creates.
#[test]
fn create_customer_duplicate_refuses_and_connection_stays_usable() {
    let mut conn = fresh();
    let mut original = make_service_customer("svc-dup");
    original.loyalty_points = 42;
    CrmService::create_customer(&mut conn, &original).unwrap();

    let mut impostor = make_service_customer("svc-dup");
    impostor.name = "Impostor".into();
    let result = CrmService::create_customer(&mut conn, &impostor);
    assert!(result.is_err(), "duplicate id must refuse, got {result:?}");

    let loaded = CrmService::get_customer(&conn, "svc-dup").unwrap().unwrap();
    assert_eq!(loaded.name, "Service");
    assert_eq!(loaded.loyalty_points, 42);

    CrmService::create_customer(&mut conn, &make_service_customer("svc-after")).unwrap();
    assert!(
        CrmService::get_customer(&conn, "svc-after")
            .unwrap()
            .is_some()
    );
}

/// The service create reads before it writes (the erased/duplicate
/// check), so its transaction must hold the write lock before that
/// scan: a deferred transaction holds only a shared read lock while
/// scanning, and the read-to-write upgrade then fails busy-snapshot
/// under a concurrent writer instead of serialising — a spurious
/// transient database error for a create that conflicts with nothing,
/// and a retry-burning transient classification where the serialised
/// verdict is the permanent erased/duplicate refusal. The settings
/// mirror funnel begins immediate for exactly this reason; the twin
/// door must not be looser. A rival connection probes
/// `BEGIN IMMEDIATE` from the progress handler while the scan runs
/// over enough rows to fire it many times; it can only take the
/// reserved lock while the create transaction is still deferred.
#[test]
fn create_customer_holds_the_write_lock_before_its_existing_row_scan() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let dir = std::env::temp_dir().join(format!("kasirmu-crm-create-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("crm.sqlite");
    let _ = std::fs::remove_file(&path);

    let mut conn = Connection::open(&path).unwrap();
    // No primary key on id: the rebuilt-table shape the repository's
    // own duplicate check already guards, and the shape whose
    // existing-row scan actually walks the table.
    conn.execute_batch(
        "CREATE TABLE customers (
            id TEXT,
            name TEXT NOT NULL,
            email TEXT,
            phone TEXT,
            loyalty_points INTEGER NOT NULL DEFAULT 0,
            total_spent_minor INTEGER NOT NULL DEFAULT 0,
            currency TEXT NOT NULL DEFAULT 'USD',
            notes TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL DEFAULT '',
            erased_at TEXT
        )",
    )
    .unwrap();
    {
        let tx = conn.unchecked_transaction().unwrap();
        let mut stmt = tx
            .prepare(
                "INSERT INTO customers (id, name, currency, created_at, updated_at)
                 VALUES (?1, 'Probe', 'IDR', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            )
            .unwrap();
        for i in 0..1500 {
            stmt.execute([format!("probe-{i}")]).unwrap();
        }
        drop(stmt);
        tx.commit().unwrap();
    }

    let rival = Connection::open(&path).unwrap();
    rival.busy_timeout(std::time::Duration::ZERO).unwrap();
    let rival_took_write_lock = Arc::new(AtomicBool::new(false));
    let probes = Arc::new(AtomicUsize::new(0));
    let flag = Arc::clone(&rival_took_write_lock);
    let counter = Arc::clone(&probes);
    conn.progress_handler(
        100,
        Some(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            if rival.execute_batch("BEGIN IMMEDIATE").is_ok() {
                flag.store(true, Ordering::Relaxed);
                let _ = rival.execute_batch("ROLLBACK");
            }
            false
        }),
    )
    .unwrap();

    let mut customer = make_service_customer("svc-locked");
    customer.loyalty_points = 42;
    CrmService::create_customer(&mut conn, &customer).unwrap();
    conn.progress_handler::<fn() -> bool>(0, None).unwrap();

    assert!(
        probes.load(Ordering::Relaxed) > 0,
        "the probe must actually fire during the create, or this pin is vacuous"
    );
    assert!(
        !rival_took_write_lock.load(Ordering::Relaxed),
        "a rival writer took the reserved lock during the service create: \
         the transaction is deferred while its existing-row scan reads, so \
         the read-to-write upgrade can fail busy-snapshot instead of \
         serialising like the settings mirror funnel"
    );
    let loaded = CrmService::get_customer(&conn, "svc-locked")
        .unwrap()
        .unwrap();
    assert_eq!(loaded.loyalty_points, 42);
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}
