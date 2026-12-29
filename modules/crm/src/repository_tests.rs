use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn make_customer(id: &str, name: &str) -> Customer {
    Customer {
        id: id.into(),
        name: name.into(),
        email: None,
        phone: None,
        loyalty_points: 0,
        total_spent_minor: 0,
        currency: "USD".into(),
        notes: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
    }
}

#[test]
fn get_customer_returns_none_for_missing() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    assert!(repo.get_customer("nope").unwrap().is_none());
}

#[test]
fn get_customer_after_create() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let c = make_customer("cust-1", "Alice");
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &c).unwrap();
    tx.commit().unwrap();

    let loaded = repo.get_customer("cust-1").unwrap().unwrap();
    assert_eq!(loaded.name, "Alice");
    assert_eq!(loaded.currency, "USD");
}

#[test]
fn get_customer_with_email_and_phone() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut c = make_customer("cust-2", "Bob");
    c.email = Some(Email::new("bob@example.com").unwrap());
    c.phone = Some(Phone::new("+1-555-0102").unwrap());
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &c).unwrap();
    tx.commit().unwrap();

    let loaded = repo.get_customer("cust-2").unwrap().unwrap();
    assert_eq!(loaded.email.as_ref().unwrap().as_str(), "bob@example.com");
    assert_eq!(loaded.phone.as_ref().unwrap().as_str(), "+1-555-0102");
}

#[test]
fn create_customer_persists_loyalty_points() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut c = make_customer("cust-3", "Carol");
    c.loyalty_points = 750;
    c.total_spent_minor = 50000;
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &c).unwrap();
    tx.commit().unwrap();

    let loaded = repo.get_customer("cust-3").unwrap().unwrap();
    assert_eq!(loaded.loyalty_points, 750);
    assert_eq!(loaded.total_spent_minor, 50000);
}

// ── P3.2/P3.5: the repository is namespace-checked ──────────────────────

/// The wrap must not have widened the module's reach: its own table passes the
/// ownership check, a foreign table through the same handle is refused.
#[test]
fn the_repository_is_scoped_to_its_own_namespace() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let conn = fresh();
    let ns = NamespacedStore::new(Store::new(&conn), ModuleId("crm"), Grants::none());

    ns.own()
        .query("SELECT 1 FROM customers", [], |row| row.get::<_, i64>(0))
        .expect("crm must be allowed to read its own table");

    let err = ns
        .own()
        .query("SELECT 1 FROM sales", [], |row| row.get::<_, i64>(0))
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
        "expected Foreign on sales, got {err:?}"
    );
}

#[test]
fn stored_negative_customer_value_never_projects() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
         VALUES ('cust-neg', 'Negative', -500, -12345, 'USD', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);
    let got = repo.get_customer("cust-neg").unwrap().unwrap();
    assert_eq!(got.loyalty_points, 0);
    assert_eq!(got.total_spent_minor, 0);
}

// ── Mutation slice (Coding Agent #3): survivors of manual mutation ────────

/// Every field carries a distinct value so a column/parameter swap, a
/// blanked field, or an inverted empty-timestamp guard cannot round-trip
/// unnoticed (mutants: created/updated swap both directions, timestamp
/// condition inversion, notes blanked).
#[test]
fn create_get_round_trips_every_field_distinctly() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut c = make_customer("cust-full", "Dewi");
    c.email = Some(Email::new("dewi@example.com").unwrap());
    c.phone = Some(Phone::new("+62-812-3456").unwrap());
    c.loyalty_points = 123;
    c.total_spent_minor = 456_700;
    c.currency = "IDR".into();
    c.notes = "prefers morning pickup".into();
    c.created_at = "2025-01-02T03:04:05.000Z".into();
    c.updated_at = "2025-06-07T08:09:10.000Z".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &c).unwrap();
    tx.commit().unwrap();

    let loaded = repo.get_customer("cust-full").unwrap().unwrap();
    assert_eq!(loaded.id, "cust-full");
    assert_eq!(loaded.name, "Dewi");
    assert_eq!(loaded.email.as_ref().unwrap().as_str(), "dewi@example.com");
    assert_eq!(loaded.phone.as_ref().unwrap().as_str(), "+62-812-3456");
    assert_eq!(loaded.loyalty_points, 123);
    assert_eq!(loaded.total_spent_minor, 456_700);
    assert_eq!(loaded.currency, "IDR");
    assert_eq!(loaded.notes, "prefers morning pickup");
    assert_eq!(loaded.created_at, "2025-01-02T03:04:05.000Z");
    assert_eq!(loaded.updated_at, "2025-06-07T08:09:10.000Z");
}

/// Empty timestamps are stamped at insert, never persisted empty.
#[test]
fn create_stamps_empty_timestamps() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let c = make_customer("cust-stamp", "Eko");
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &c).unwrap();
    tx.commit().unwrap();

    let loaded = repo.get_customer("cust-stamp").unwrap().unwrap();
    assert!(!loaded.created_at.is_empty(), "created_at must be stamped");
    assert!(!loaded.updated_at.is_empty(), "updated_at must be stamped");
}

/// Lookup is by id alone: with other customers present, a missing id is
/// None (never some other customer) and each id returns its own row.
/// Kills the dropped-WHERE mutant, which messaged/returned the first row.
#[test]
fn get_customer_never_returns_a_different_customer() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    for (id, name) in [("cust-a", "Ani"), ("cust-b", "Budi")] {
        let tx = conn.unchecked_transaction().unwrap();
        repo.create_customer_tx(&tx, &make_customer(id, name))
            .unwrap();
        tx.commit().unwrap();
    }

    assert!(repo.get_customer("cust-missing").unwrap().is_none());
    let b = repo.get_customer("cust-b").unwrap().unwrap();
    assert_eq!(b.id, "cust-b");
    assert_eq!(b.name, "Budi");
}

/// Re-creating an existing id refuses and leaves the original row intact;
/// it must never silently overwrite identity, contact, or loyalty balance
/// (kills INSERT OR REPLACE).
#[test]
fn create_duplicate_id_refuses_and_preserves_original() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut original = make_customer("cust-dup", "Original");
    original.loyalty_points = 900;
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &original).unwrap();
    tx.commit().unwrap();

    let mut impostor = make_customer("cust-dup", "Impostor");
    impostor.loyalty_points = 0;
    let tx = conn.unchecked_transaction().unwrap();
    let result = repo.create_customer_tx(&tx, &impostor);
    assert!(result.is_err(), "duplicate id must refuse, got {result:?}");
    drop(tx);

    let loaded = repo.get_customer("cust-dup").unwrap().unwrap();
    assert_eq!(loaded.name, "Original");
    assert_eq!(loaded.loyalty_points, 900);
}

/// A stored contact value that no longer validates projects as absent —
/// matching the kasirmu-core twin — while the rest of the customer still
/// loads, so a bad legacy email cannot hide the whole record.
#[test]
fn stored_invalid_contact_projects_absent_not_fatal() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO customers (id, name, email, phone, currency)
         VALUES ('cust-bad-contact', 'Sari', 'not-an-email', '!!', 'IDR')",
        [],
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);
    let loaded = repo.get_customer("cust-bad-contact").unwrap().unwrap();
    assert_eq!(loaded.name, "Sari");
    assert!(loaded.email.is_none());
    assert!(loaded.phone.is_none());
}

/// Twin parity with the kasirpkg and bridge import doors, which refuse a
/// negative customer balance by name: this create door must not plant a
/// stored negative that every read then has to floor.
#[test]
fn create_customer_refuses_negative_loyalty_points() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut c = make_customer("cust-neg-points", "NegPoints");
    c.loyalty_points = -1;
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo.create_customer_tx(&tx, &c).unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "loyalty_points"),
        "expected Validation on loyalty_points, got {err:?}"
    );
    drop(tx);
    assert!(repo.get_customer("cust-neg-points").unwrap().is_none());
}

#[test]
fn create_customer_refuses_negative_total_spent() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut c = make_customer("cust-neg-spent", "NegSpent");
    c.total_spent_minor = -1;
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo.create_customer_tx(&tx, &c).unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "total_spent_minor"),
        "expected Validation on total_spent_minor, got {err:?}"
    );
    drop(tx);
    assert!(repo.get_customer("cust-neg-spent").unwrap().is_none());
}

// ── Mutation slice 2 (Coding Agent #3, 2026-12-29): survivors ────────────

/// Absent contact details stay absent: create must never fabricate an
/// email or phone the customer did not provide.
#[test]
fn absent_contact_stays_absent_after_create() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-nocontact", "NoContact"))
        .unwrap();
    tx.commit().unwrap();

    let loaded = repo.get_customer("cust-nocontact").unwrap().unwrap();
    assert!(
        loaded.email.is_none(),
        "email must stay absent, got {:?}",
        loaded.email
    );
    assert!(
        loaded.phone.is_none(),
        "phone must stay absent, got {:?}",
        loaded.phone
    );
}

/// Each timestamp is stamped independently: a supplied created_at survives
/// an empty updated_at (and vice versa) instead of being overwritten by the
/// insert-time stamp.
#[test]
fn create_stamps_only_the_empty_timestamp() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);

    let mut created_only = make_customer("cust-created-only", "CreatedOnly");
    created_only.created_at = "2024-03-04T05:06:07.000Z".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &created_only).unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-created-only").unwrap().unwrap();
    assert_eq!(loaded.created_at, "2024-03-04T05:06:07.000Z");
    assert!(
        !loaded.updated_at.is_empty(),
        "empty updated_at must be stamped"
    );

    let mut updated_only = make_customer("cust-updated-only", "UpdatedOnly");
    updated_only.updated_at = "2024-09-10T11:12:13.000Z".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &updated_only).unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-updated-only").unwrap().unwrap();
    assert_eq!(loaded.updated_at, "2024-09-10T11:12:13.000Z");
    assert!(
        !loaded.created_at.is_empty(),
        "empty created_at must be stamped"
    );
}

/// A database failure on lookup surfaces as an error, never as "no such
/// customer" — the two must not be conflated.
#[test]
fn get_customer_surfaces_database_error_not_none() {
    let conn = fresh();
    conn.execute("DROP TABLE customers", []).unwrap();
    let repo = CrmRepository::new(&conn);
    let result = repo.get_customer("cust-1");
    assert!(
        result.is_err(),
        "expected Err on missing table, got {result:?}"
    );
}
