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
