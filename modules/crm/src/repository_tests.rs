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
        notes: String::default(),
        created_at: String::default(),
        updated_at: String::default(),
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
         VALUES ('cust-neg', 'Negative', -500, -12345, 'USD', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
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

/// A supplied timestamp survives an empty twin (and vice versa) instead of
/// being overwritten by the insert-time stamp; the empty side mirrors the
/// supplied instant so the stored pair is never inverted.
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
    assert_eq!(loaded.updated_at, loaded.created_at);

    let mut updated_only = make_customer("cust-updated-only", "UpdatedOnly");
    updated_only.updated_at = "2024-09-10T11:12:13.000Z".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &updated_only).unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-updated-only").unwrap().unwrap();
    assert_eq!(loaded.updated_at, "2024-09-10T11:12:13.000Z");
    assert_eq!(loaded.created_at, loaded.updated_at);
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

// ── Mutation slice 3 (Coding Agent #3, 2026-12-30): survivors + twin doors ──

/// Twin parity with the kasirmu-core and bridge create doors, which refuse
/// a blank customer name: this door must not plant an unnamed customer.
#[test]
fn create_refuses_blank_customer_name() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    for (id, name) in [("cust-empty-name", ""), ("cust-blank-name", "   ")] {
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo
            .create_customer_tx(&tx, &make_customer(id, name))
            .unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "name"),
            "expected Validation on name for {name:?}, got {err:?}"
        );
        drop(tx);
        assert!(repo.get_customer(id).unwrap().is_none());
    }
}

/// The core door stores the trimmed name; a padded name must not create a
/// second spelling of the same customer here.
#[test]
fn create_trims_customer_name_like_core_door() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-padded-name", "  Alice  "))
        .unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-padded-name").unwrap().unwrap();
    assert_eq!(loaded.name, "Alice");
}

/// The core door caps names at 255 characters; 255 is accepted, 256 refused.
#[test]
fn create_refuses_overlong_customer_name() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let at_cap = "a".repeat(255);
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-name-cap", &at_cap))
        .unwrap();
    tx.commit().unwrap();

    let over_cap = "a".repeat(256);
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-name-over", &over_cap))
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "name"),
        "expected Validation on name, got {err:?}"
    );
    drop(tx);
    assert!(repo.get_customer("cust-name-over").unwrap().is_none());
}

/// A blank or whitespace-padded id plants a row no canonical lookup can
/// reach, or a second identity beside the unpadded one. Refuse both.
#[test]
fn create_refuses_blank_or_padded_customer_id() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    for id in ["", "   ", " cust-padded", "cust-padded "] {
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo
            .create_customer_tx(&tx, &make_customer(id, "Padded"))
            .unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "expected Validation on id for {id:?}, got {err:?}"
        );
        drop(tx);
    }
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0, "no refused id may plant a row");
}

/// `currency` labels `total_spent_minor`: the core door stores the canonical
/// uppercase code, so a lowercase or padded code canonicalises here and a
/// blank or malformed code refuses instead of labelling money with garbage.
#[test]
fn create_canonicalises_currency_and_refuses_garbage() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);

    let mut lower = make_customer("cust-idr", "Idr");
    lower.currency = "idr".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &lower).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-idr").unwrap().unwrap().currency,
        "IDR"
    );

    let mut padded = make_customer("cust-eur", "Eur");
    padded.currency = " eur ".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &padded).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-eur").unwrap().unwrap().currency,
        "EUR"
    );

    for (id, currency) in [
        ("cust-cur-blank", ""),
        ("cust-cur-space", "   "),
        ("cust-cur-short", "US"),
        ("cust-cur-long", "USDD"),
        ("cust-cur-digit", "U1D"),
    ] {
        let mut c = make_customer(id, "BadCurrency");
        c.currency = currency.into();
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo.create_customer_tx(&tx, &c).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "currency"),
            "expected Validation on currency for {currency:?}, got {err:?}"
        );
        drop(tx);
        assert!(repo.get_customer(id).unwrap().is_none());
    }
}

/// A whitespace-only timestamp is an absent timestamp, not a value: it is
/// stamped at insert like an empty one, never persisted as blanks that break
/// timestamp ordering and parsing downstream.
#[test]
fn create_stamps_whitespace_only_timestamps() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut c = make_customer("cust-ws-stamp", "WsStamp");
    c.created_at = " ".into();
    c.updated_at = "\t".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &c).unwrap();
    tx.commit().unwrap();

    let loaded = repo.get_customer("cust-ws-stamp").unwrap().unwrap();
    assert!(
        chrono::DateTime::parse_from_rfc3339(&loaded.created_at).is_ok(),
        "created_at must be a stamped timestamp, got {:?}",
        loaded.created_at
    );
    assert!(
        chrono::DateTime::parse_from_rfc3339(&loaded.updated_at).is_ok(),
        "updated_at must be a stamped timestamp, got {:?}",
        loaded.updated_at
    );
}

/// Stamped timestamps use the canonical UTC millisecond form every other
/// door writes (core create, schema default), so string ordering across
/// rows stays chronological; both stamps of one insert are the same instant.
#[test]
fn stamped_timestamps_are_canonical_utc_millis() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let before = chrono::Utc::now() - chrono::Duration::seconds(2);
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-stamp-form", "StampForm"))
        .unwrap();
    tx.commit().unwrap();
    let after = chrono::Utc::now() + chrono::Duration::seconds(2);

    let loaded = repo.get_customer("cust-stamp-form").unwrap().unwrap();
    assert_eq!(loaded.created_at, loaded.updated_at);
    for stamp in [&loaded.created_at, &loaded.updated_at] {
        assert!(
            stamp.ends_with('Z'),
            "stamp must be UTC Z form, got {stamp}"
        );
        let fractional = stamp
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches('Z');
        assert_eq!(
            fractional.len(),
            3,
            "stamp must carry millisecond precision, got {stamp}"
        );
        let parsed = chrono::DateTime::parse_from_rfc3339(stamp)
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert!(
            (before..=after).contains(&parsed),
            "stamp must be the insert instant, not a fixed epoch, got {stamp}"
        );
    }
}

/// The insert belongs to the transaction the caller passed, not to whatever
/// connection the repository handle was built on: rolling that transaction
/// back leaves no row anywhere, and committing it writes only there.
#[test]
fn create_writes_inside_the_passed_transaction() {
    let conn_a = fresh();
    let conn_b = fresh();
    let repo_a = CrmRepository::new(&conn_a);
    let customer = make_customer("cust-tx-boundary", "TxBoundary");

    let tx_b = conn_b.unchecked_transaction().unwrap();
    repo_a.create_customer_tx(&tx_b, &customer).unwrap();
    drop(tx_b);
    assert!(
        repo_a.get_customer("cust-tx-boundary").unwrap().is_none(),
        "rolled-back insert must not appear on the repository connection"
    );
    let in_b: i64 = conn_b
        .query_row(
            "SELECT COUNT(*) FROM customers WHERE id = 'cust-tx-boundary'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(in_b, 0, "rolled-back insert must not persist");

    let tx_b = conn_b.unchecked_transaction().unwrap();
    repo_a.create_customer_tx(&tx_b, &customer).unwrap();
    tx_b.commit().unwrap();
    let in_b: i64 = conn_b
        .query_row(
            "SELECT COUNT(*) FROM customers WHERE id = 'cust-tx-boundary'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        in_b, 1,
        "committed insert must land in the passed transaction"
    );
    assert!(
        repo_a.get_customer("cust-tx-boundary").unwrap().is_none(),
        "insert must not leak onto the repository connection"
    );
}

// ── Mutation slice 4 (Coding Agent #3, 2026-12-30): survivors ────────────

/// A supplied timestamp that is not a real RFC 3339 instant must refuse by
/// field name instead of being stored verbatim: every other door stamps
/// canonical UTC millis, and a garbage or padded stamp breaks the string
/// ordering and parsing downstream readers rely on. Empty and
/// whitespace-only stamps still mean "stamp at insert" (pinned above).
#[test]
fn create_refuses_garbage_supplied_timestamps() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    for (id, created, updated, field) in [
        ("cust-ts-garbage", "not-a-date", "", "created_at"),
        ("cust-ts-date-only", "2025-01-02", "", "created_at"),
        (
            "cust-ts-padded",
            " 2025-01-02T03:04:05.000Z ",
            "",
            "created_at",
        ),
        ("cust-ts-updated", "", "yesterday", "updated_at"),
        ("cust-ts-both", "junk", "also-junk", "created_at"),
        (
            "cust-ts-impossible",
            "",
            "2025-13-40T99:99:99.000Z",
            "updated_at",
        ),
    ] {
        let mut c = make_customer(id, "BadStamp");
        c.created_at = created.into();
        c.updated_at = updated.into();
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo.create_customer_tx(&tx, &c).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field: f, .. } if f == field),
            "expected Validation on {field} for {id}, got {err:?}"
        );
        drop(tx);
        assert!(repo.get_customer(id).unwrap().is_none());
    }
}

/// The 255 cap counts characters of the stored (trimmed) name, not bytes
/// and not the caller's padding: 255 multibyte characters fit, 256 refuse,
/// and a padded at-cap name stores at exactly the cap.
#[test]
fn name_cap_counts_trimmed_characters_not_bytes() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);

    let multibyte_at_cap = "é".repeat(255);
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-name-mb", &multibyte_at_cap))
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-name-mb")
            .unwrap()
            .unwrap()
            .name
            .chars()
            .count(),
        255
    );

    let multibyte_over_cap = "é".repeat(256);
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(
            &tx,
            &make_customer("cust-name-mb-over", &multibyte_over_cap),
        )
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "name"),
        "expected Validation on name, got {err:?}"
    );
    drop(tx);

    let padded_at_cap = format!("  {}  ", "a".repeat(255));
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-name-padded-cap", &padded_at_cap))
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-name-padded-cap")
            .unwrap()
            .unwrap()
            .name
            .len(),
        255
    );
}

/// Notes are the customer's own text and round-trip verbatim, padding
/// included, exactly as the core door stores them; only the name is trimmed.
#[test]
fn notes_round_trip_verbatim() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut c = make_customer("cust-notes", "Notes");
    c.notes = "  prefers morning pickup\nsecond line  ".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &c).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-notes").unwrap().unwrap().notes,
        "  prefers morning pickup\nsecond line  "
    );
}

/// Lookup is exact-id, like the core door: a padded spelling of an existing
/// id is a different (absent) identity, never a fuzzy match onto the row.
#[test]
fn get_customer_lookup_is_exact_id() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-exact", "Exact"))
        .unwrap();
    tx.commit().unwrap();
    assert!(repo.get_customer("cust-exact").unwrap().is_some());
    assert!(repo.get_customer(" cust-exact ").unwrap().is_none());
    assert!(repo.get_customer("CUST-EXACT").unwrap().is_none());
}

/// Contact values store verbatim: `Email` trims but preserves case (the
/// core door stores the same spelling), so a mixed-case address must
/// round-trip exactly, never lowercased at insert.
#[test]
fn email_case_round_trips_verbatim() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut c = make_customer("cust-email-case", "Casey");
    c.email = Some(Email::new("Casey.Sari@Example.COM").unwrap());
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &c).unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-email-case").unwrap().unwrap();
    assert_eq!(
        loaded.email.as_ref().unwrap().as_str(),
        "Casey.Sari@Example.COM"
    );
}

/// A supplied stamp is preserved as an instant, not as a spelling: an
/// offset or non-millisecond form stored verbatim breaks the lexicographic
/// ordering every canonical UTC-millis stamp relies on (the sync settings
/// twin normalises for exactly this reason), so the create door stores the
/// canonical UTC-millisecond form of the same instant. A pair whose
/// updated instant precedes its created instant is incoherent and refuses
/// by field name; equal instants are legitimate.
#[test]
fn create_canonicalises_supplied_stamps_and_refuses_inverted_pair() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);

    let mut offset = make_customer("cust-stamp-offset", "Offset");
    offset.created_at = "2025-01-02T10:04:05+07:00".into();
    offset.updated_at = "2025-01-02T03:04:06.5Z".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &offset).unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-stamp-offset").unwrap().unwrap();
    assert_eq!(loaded.created_at, "2025-01-02T03:04:05.000Z");
    assert_eq!(loaded.updated_at, "2025-01-02T03:04:06.500Z");

    let mut equal = make_customer("cust-stamp-equal", "Equal");
    equal.created_at = "2025-03-04T05:06:07.000Z".into();
    equal.updated_at = "2025-03-04T12:06:07+07:00".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &equal).unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-stamp-equal").unwrap().unwrap();
    assert_eq!(loaded.created_at, loaded.updated_at);

    let mut inverted = make_customer("cust-stamp-inverted", "Inverted");
    inverted.created_at = "2025-06-07T08:09:10.000Z".into();
    inverted.updated_at = "2025-06-07T15:09:09+07:00".into();
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo.create_customer_tx(&tx, &inverted).unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "updated_at"),
        "expected Validation on updated_at, got {err:?}"
    );
    drop(tx);
    assert!(repo.get_customer("cust-stamp-inverted").unwrap().is_none());
}

/// One-sided stamps must not plant an inverted pair: stamping the absent
/// side at insert time puts `created_at` (now) after a supplied past
/// `updated_at`, and `updated_at` (now) before a supplied future
/// `created_at` — exactly the incoherence the supplied-pair check refuses.
/// The absent side inherits the supplied instant instead, so a restore
/// carrying one stamp stays coherent and does not fabricate a fresh
/// modification time that could win last-writer-wins over real edits.
#[test]
fn create_one_sided_stamp_mirrors_supplied_instant() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);

    let mut updated_only = make_customer("cust-one-updated", "UpdatedOnly");
    updated_only.updated_at = "2024-09-10T11:12:13.000Z".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &updated_only).unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-one-updated").unwrap().unwrap();
    assert_eq!(loaded.updated_at, "2024-09-10T11:12:13.000Z");
    assert_eq!(loaded.created_at, loaded.updated_at);

    let mut created_only = make_customer("cust-one-created", "CreatedOnly");
    created_only.created_at = "2999-01-02T03:04:05+07:00".into();
    created_only.updated_at = "   ".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &created_only).unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-one-created").unwrap().unwrap();
    assert_eq!(loaded.created_at, "2999-01-01T20:04:05.000Z");
    assert_eq!(loaded.updated_at, loaded.created_at);
}

/// A supplied stamp must canonicalise inside the stamp space every other
/// door writes: fixed-width four-digit UTC years and seconds 00-59. An
/// offset that pushes the UTC instant into year 10000 (or before year
/// 0000) stores an expanded-year spelling that sorts before every
/// digit-year stamp and that `parse_from_rfc3339` itself refuses on
/// re-supply; a leap second stores `:60`, which downstream readers such
/// as JS `Date` reject outright. Both refuse by field name; the exact
/// boundary instants still plant.
#[test]
fn create_refuses_stamps_canonicalising_outside_canonical_space() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    for (id, created, updated, field) in [
        (
            "cust-stamp-year-over",
            "9999-12-31T23:00:00-02:00",
            "",
            "created_at",
        ),
        (
            "cust-stamp-year-under",
            "",
            "0000-01-01T00:30:00+01:00",
            "updated_at",
        ),
        (
            "cust-stamp-leap-second",
            "2025-06-30T23:59:60Z",
            "",
            "created_at",
        ),
    ] {
        let mut c = make_customer(id, "OutOfSpaceStamp");
        c.created_at = created.into();
        c.updated_at = updated.into();
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo.create_customer_tx(&tx, &c).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field: f, .. } if f == field),
            "expected Validation on {field} for {id}, got {err:?}"
        );
        drop(tx);
        assert!(repo.get_customer(id).unwrap().is_none());
    }

    for (id, stamp) in [
        ("cust-stamp-year-min", "0000-01-01T00:00:00.000Z"),
        ("cust-stamp-year-max", "9999-12-31T23:59:59.999Z"),
    ] {
        let mut c = make_customer(id, "BoundaryStamp");
        c.created_at = stamp.into();
        c.updated_at = stamp.into();
        let tx = conn.unchecked_transaction().unwrap();
        repo.create_customer_tx(&tx, &c).unwrap();
        tx.commit().unwrap();
        let loaded = repo.get_customer(id).unwrap().unwrap();
        assert_eq!(loaded.created_at, stamp);
        assert_eq!(loaded.updated_at, stamp);
    }
}

/// An erased customer is retired, not readable: core list/search hide the
/// tombstone, update refuses to edit it back into a person, and the loyalty
/// projection refuses to write it. The CRM by-id read must agree — returning
/// the scrubbed row (id, lifetime spend, stamps) lets a caller re-attach
/// activity to an identity the owner erased, and the id stays retired: a
/// create reusing it refuses and leaves the tombstone untouched rather than
/// resurrecting the customer over the ledger references that keep the row.
#[test]
fn get_customer_never_returns_an_erased_customer() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let mut erased = make_customer("cust-erased", "Erased Person");
    erased.email = Some(Email::new("erased@example.com").unwrap());
    erased.loyalty_points = 900;
    erased.total_spent_minor = 50_000;
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &erased).unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-live", "Live Person"))
        .unwrap();
    // A live customer may legitimately carry the scrub placeholder as a
    // name; only the tombstone stamp retires a row, never the name text.
    repo.create_customer_tx(&tx, &make_customer("cust-named", "Erased customer"))
        .unwrap();
    tx.commit().unwrap();

    // The core erasure scrub: person gone, money stays, tombstone stamped.
    conn.execute(
        "UPDATE customers SET name = 'Erased customer', email = NULL, phone = NULL,
                notes = '', loyalty_points = 0, erased_at = '2026-01-01T00:00:00.000Z'
         WHERE id = 'cust-erased'",
        [],
    )
    .unwrap();

    assert!(repo.get_customer("cust-live").unwrap().is_some());
    assert!(repo.get_customer("cust-named").unwrap().is_some());
    assert!(
        repo.get_customer("cust-erased").unwrap().is_none(),
        "an erased customer must read as absent, not as a scrubbed row"
    );

    let tx = conn.unchecked_transaction().unwrap();
    assert!(
        repo.create_customer_tx(&tx, &make_customer("cust-erased", "Resurrected"))
            .is_err(),
        "the erased id stays retired and cannot be recreated over the tombstone"
    );
    drop(tx);
    assert!(repo.get_customer("cust-erased").unwrap().is_none());
    let (name, erased_at): (String, Option<String>) = conn
        .query_row(
            "SELECT name, erased_at FROM customers WHERE id = 'cust-erased'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(name, "Erased customer");
    assert_eq!(erased_at.as_deref(), Some("2026-01-01T00:00:00.000Z"));
}

/// Coherence is judged in the canonical millisecond space the stamps are
/// stored in, not at the supplied precision: a restore carrying
/// microsecond stamps (the PostgreSQL twin precision) whose pair
/// canonicalises to one instant is coherent and plants, even when the
/// supplied updated instant precedes the supplied created instant by
/// less than a millisecond. A pair still inverted after canonicalisation
/// refuses by field name.
#[test]
fn create_judges_stamp_coherence_in_canonical_millis() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);

    let mut sub_ms = make_customer("cust-stamp-sub-ms", "SubMs");
    sub_ms.created_at = "2025-01-02T03:04:05.123999Z".into();
    sub_ms.updated_at = "2025-01-02T03:04:05.123001Z".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &sub_ms).unwrap();
    tx.commit().unwrap();
    let loaded = repo.get_customer("cust-stamp-sub-ms").unwrap().unwrap();
    assert_eq!(loaded.created_at, "2025-01-02T03:04:05.123Z");
    assert_eq!(loaded.updated_at, loaded.created_at);

    let mut inverted = make_customer("cust-stamp-sub-ms-inverted", "SubMsInverted");
    inverted.created_at = "2025-01-02T03:04:05.124000Z".into();
    inverted.updated_at = "2025-01-02T03:04:05.123999Z".into();
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo.create_customer_tx(&tx, &inverted).unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "updated_at"),
        "expected Validation on updated_at, got {err:?}"
    );
    drop(tx);
    assert!(
        repo.get_customer("cust-stamp-sub-ms-inverted")
            .unwrap()
            .is_none()
    );
}

/// Recreating an erased id is a permanent identity refusal, not a storage
/// failure: the core update door refuses to edit a tombstone back into a
/// person with a Validation error, and this create door must classify the
/// same retired identity the same way. A generic Db (UNIQUE constraint)
/// error is indistinguishable from a transient storage failure, so a caller
/// retrying on Db would burn retries on an id that can never plant, and a
/// caller reporting it would blame the database for a retired identity.
/// A live duplicate stays a storage conflict: that row exists and is readable,
/// so the storage layer is the honest reporter there.
#[test]
fn create_reusing_erased_id_refuses_as_validation_not_db() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-retired", "Retired Person"))
        .unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-still-live", "Live Person"))
        .unwrap();
    tx.commit().unwrap();

    conn.execute(
        "UPDATE customers SET name = 'Erased customer', email = NULL, phone = NULL,
                notes = '', loyalty_points = 0, erased_at = '2026-01-01T00:00:00.000Z'
         WHERE id = 'cust-retired'",
        [],
    )
    .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-retired", "Resurrected"))
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "expected Validation on id for an erased id, got {err:?}"
    );
    drop(tx);
    assert!(repo.get_customer("cust-retired").unwrap().is_none());

    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-still-live", "Impostor"))
        .unwrap_err();
    assert!(
        matches!(
            err,
            CrmError::Namespace(kasirmu_core::db::namespaced::NamespaceError::Db(_))
        ),
        "expected storage conflict for a live duplicate, got {err:?}"
    );
    drop(tx);
    assert_eq!(
        repo.get_customer("cust-still-live").unwrap().unwrap().name,
        "Live Person"
    );
}

/// `currency` labels `total_spent_minor`, so a stored code that does not
/// parse must not project verbatim beside the balance: a blank or garbage
/// label re-denominates the spend (wrong exponent, wrong unit) for every
/// reader, the same silent-money class the create door refuses and the
/// tax module's exact-projection refusals close on the read side. A
/// stored lowercase code is unambiguous legacy spelling and canonicalises,
/// exactly as the create door canonicalises it on the way in.
#[test]
fn get_customer_refuses_stored_garbage_currency_and_canonicalises_case() {
    let conn = fresh();
    for (id, currency) in [
        ("cust-cur-blank", ""),
        ("cust-cur-garbage", "US1"),
        ("cust-cur-long", "USDD"),
    ] {
        conn.execute(
            "INSERT INTO customers (id, name, total_spent_minor, currency, notes, created_at, updated_at)
             VALUES (?1, 'Stored', 12345, ?2, '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            rusqlite::params![id, currency],
        )
        .unwrap();
    }
    for (id, currency) in [("cust-cur-lower", "idr"), ("cust-cur-padded", " usd ")] {
        conn.execute(
            "INSERT INTO customers (id, name, total_spent_minor, currency, notes, created_at, updated_at)
             VALUES (?1, 'Stored', 12345, ?2, '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            rusqlite::params![id, currency],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    for id in ["cust-cur-blank", "cust-cur-garbage", "cust-cur-long"] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "currency"),
            "expected Validation on currency for {id}, got {err:?}"
        );
    }
    let lower = repo.get_customer("cust-cur-lower").unwrap().unwrap();
    assert_eq!(lower.currency, "IDR");
    assert_eq!(lower.total_spent_minor, 12345);
    let padded = repo.get_customer("cust-cur-padded").unwrap().unwrap();
    assert_eq!(padded.currency, "USD");
}

/// The create door refuses a blank name and stores the trimmed spelling,
/// so the read door must not project a stored blank or padded name
/// verbatim: a blank identity carrying loyalty points and lifetime spend
/// is an unnamed customer every reader would attach money to, and a
/// padded spelling is a second identity beside the trimmed one the
/// create door would have planted. Blank refuses by field name, the
/// classification the create door gives the same value; padded
/// canonicalises exactly as create canonicalises it, as stored padded
/// currency already does in this projection.
#[test]
fn get_customer_refuses_stored_blank_name_and_trims_padded() {
    let conn = fresh();
    for (id, name) in [
        ("cust-name-blank", ""),
        ("cust-name-spaces", "   "),
        ("cust-name-padded", "  Sari Dewi  "),
    ] {
        conn.execute(
            "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
             VALUES (?1, ?2, 40, 12345, 'IDR', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            rusqlite::params![id, name],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    for id in ["cust-name-blank", "cust-name-spaces"] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "name"),
            "expected Validation on name for {id}, got {err:?}"
        );
    }
    let padded = repo.get_customer("cust-name-padded").unwrap().unwrap();
    assert_eq!(padded.name, "Sari Dewi");
    assert_eq!(padded.loyalty_points, 40);
    assert_eq!(padded.total_spent_minor, 12345);
}

/// The create door refuses a garbage or inverted stamp pair and stores
/// only canonical UTC-millis, so the read door must not project a stored
/// garbage, empty, or inverted pair verbatim: a non-timestamp sorts
/// lexicographically among real stamps and parses as invalid downstream,
/// and an updated-before-created pair is incoherent for every reader
/// ordering or merging by modification time. Garbage refuses by field
/// name, the classification the create door gives the same value; an
/// unambiguous offset or non-millisecond spelling canonicalises exactly
/// as create canonicalises it, as stored padded name and currency
/// already do in this projection.
#[test]
fn get_customer_refuses_stored_garbage_or_inverted_stamps_and_canonicalises_offset() {
    let conn = fresh();
    for (id, created_at, updated_at) in [
        ("cust-ts-garbage", "not-a-date", "2025-01-02T03:04:05.000Z"),
        ("cust-ts-empty", "", "2025-01-02T03:04:05.000Z"),
        (
            "cust-ts-date-only",
            "2025-01-02",
            "2025-01-02T03:04:05.000Z",
        ),
        (
            "cust-ts-updated-garbage",
            "2025-01-02T03:04:05.000Z",
            "yesterday",
        ),
        (
            "cust-ts-inverted",
            "2025-06-07T08:09:10.000Z",
            "2025-06-07T08:09:09.000Z",
        ),
        (
            "cust-ts-offset",
            "2025-01-02T10:04:05+07:00",
            "2025-01-02T03:04:06.5Z",
        ),
    ] {
        conn.execute(
            "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
             VALUES (?1, 'Stored', 40, 12345, 'IDR', '', ?2, ?3)",
            rusqlite::params![id, created_at, updated_at],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    for (id, field) in [
        ("cust-ts-garbage", "created_at"),
        ("cust-ts-empty", "created_at"),
        ("cust-ts-date-only", "created_at"),
        ("cust-ts-updated-garbage", "updated_at"),
        ("cust-ts-inverted", "updated_at"),
    ] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field: f, .. } if f == field),
            "expected Validation on {field} for {id}, got {err:?}"
        );
    }
    let offset = repo.get_customer("cust-ts-offset").unwrap().unwrap();
    assert_eq!(offset.created_at, "2025-01-02T03:04:05.000Z");
    assert_eq!(offset.updated_at, "2025-01-02T03:04:06.500Z");
    assert_eq!(offset.loyalty_points, 40);
    assert_eq!(offset.total_spent_minor, 12345);
}

/// The create door refuses a blank or padded id, so the read door must
/// not resolve a stored blank, padded, or control-bearing id either:
/// such a row is legacy/mirrored material, and answering it hands every
/// blank-id caller the same shared customer identity — loyalty points
/// and lifetime spend included — so accrual or redemption keyed on a
/// blank id lands on a stranger's balance. The create door must also
/// refuse a control-bearing id instead of planting an identity no
/// canonical reader can exact-match, splitting the balance beside the
/// canonical row. A padded spelling naming no row still reads absent
/// (exact-id lookup, pinned above); only a matching stored row refuses.
#[test]
fn stored_noncanonical_customer_id_refuses_and_create_refuses_control_id() {
    let conn = fresh();
    for id in ["", " cust-padded", "cust-padded ", "cust\tcontrol"] {
        conn.execute(
            "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
             VALUES (?1, 'Stored', 40, 12345, 'IDR', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            rusqlite::params![id],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    for id in ["", " cust-padded", "cust-padded ", "cust\tcontrol"] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "expected Validation on id for stored {id:?}, got {err:?}"
        );
    }
    assert!(
        repo.get_customer(" cust-absent ").unwrap().is_none(),
        "a padded spelling naming no row stays absent, not an error"
    );

    for id in ["cust\ncontrol", "cust\u{7}control"] {
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo
            .create_customer_tx(&tx, &make_customer(id, "Control"))
            .unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "expected Validation on id for create {id:?}, got {err:?}"
        );
        drop(tx);
    }
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM customers WHERE name = 'Control'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "no control-bearing id may plant a row");
}

/// The create door caps the trimmed name at 255 characters, so the read
/// door must not project a stored overlong name verbatim: such a row is
/// legacy/mirrored material no door here can plant, and the core update
/// door refuses the same value, so projecting it presents an identity
/// carrying loyalty points and lifetime spend that can never be re-saved
/// as shown. Refuse by field name, the classification the create door
/// gives the same value. The cap counts trimmed characters, not bytes
/// or padding: a padded 255-character multibyte name projects trimmed,
/// exactly as create would have stored it.
#[test]
fn get_customer_refuses_stored_overlong_name_and_counts_trimmed_chars() {
    let conn = fresh();
    let over_cap = "a".repeat(256);
    let at_cap_padded = format!("  {}  ", "é".repeat(255));
    for (id, name) in [
        ("cust-name-over-stored", over_cap.as_str()),
        ("cust-name-at-cap-stored", at_cap_padded.as_str()),
    ] {
        conn.execute(
            "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
             VALUES (?1, ?2, 40, 12345, 'IDR', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            rusqlite::params![id, name],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    let err = repo.get_customer("cust-name-over-stored").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "name"),
        "expected Validation on name for stored overlong name, got {err:?}"
    );
    let at_cap = repo
        .get_customer("cust-name-at-cap-stored")
        .unwrap()
        .unwrap();
    assert_eq!(at_cap.name.chars().count(), 255);
    assert_eq!(at_cap.loyalty_points, 40);
    assert_eq!(at_cap.total_spent_minor, 12345);
}

/// Erasure is fail-closed on a blank tombstone stamp: `erased_at` is
/// written once and never cleared, and NULL is the only live spelling,
/// so a legacy/mirrored row whose stamp degraded to blank or whitespace
/// is still a tombstone — never a live customer. The blank-means-absent
/// idiom the stamp and contact doors use must not be applied here:
/// reading such a row back would resurrect a scrubbed identity, and
/// freeing its id for reuse would attach a new person to the old
/// customer's ledger references (sales, loyalty, receivables all key on
/// this id). Both doors pin it: get reads absent, create refuses reuse
/// as Validation on id, and the tombstone row is left untouched.
#[test]
fn blank_erased_at_tombstone_never_resurrects_or_frees_id() {
    let conn = fresh();
    for (id, erased_at) in [("cust-erased-blank", ""), ("cust-erased-spaces", "   ")] {
        conn.execute(
            "INSERT INTO customers (id, name, email, phone, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at, erased_at)
             VALUES (?1, 'Erased customer', NULL, NULL, 0, 12345, 'IDR', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', ?2)",
            rusqlite::params![id, erased_at],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    for id in ["cust-erased-blank", "cust-erased-spaces"] {
        assert!(
            repo.get_customer(id).unwrap().is_none(),
            "blank erased_at must read as erased, not live, for {id}"
        );
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo
            .create_customer_tx(&tx, &make_customer(id, "New Person"))
            .unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "expected Validation on id reusing blank tombstone {id}, got {err:?}"
        );
        drop(tx); // skipcq: RS-E1011 -- rusqlite Transaction is not Copy; early drop rolls it back before the row check
        let (name, total_spent): (String, i64) = conn
            .query_row(
                "SELECT name, total_spent_minor FROM customers WHERE id = ?1",
                rusqlite::params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(name, "Erased customer", "tombstone row must be untouched");
        assert_eq!(
            total_spent, 12345,
            "tombstone money columns must be untouched"
        );
    }
}

/// The read door shares the create door's canonicaliser, so a stored
/// stamp that canonicalises outside the canonical UTC-millis space
/// refuses by field name instead of projecting: an expanded year
/// (10000, or before 0000) sorts before every digit-year stamp and
/// cannot be re-supplied to the create door, and a leap second
/// canonicalises to `:60`, which downstream readers such as JS `Date`
/// reject. A padded spelling is likewise not a stamp the create door
/// could have planted. Boundary stamps inside the space read back
/// verbatim with their balances intact.
#[test]
fn get_customer_refuses_stored_stamp_outside_canonical_space() {
    let conn = fresh();
    for (id, created_at, updated_at) in [
        (
            "cust-ts-read-year-over",
            "9999-12-31T23:00:00-02:00",
            "9999-12-31T23:59:59.999Z",
        ),
        (
            "cust-ts-read-year-under",
            "0000-01-01T00:00:00.000Z",
            "0000-01-01T00:30:00+01:00",
        ),
        (
            "cust-ts-read-leap-second",
            "2025-06-30T23:59:60Z",
            "2025-07-01T00:00:00.000Z",
        ),
        (
            "cust-ts-read-padded",
            " 2025-01-02T03:04:05.000Z ",
            "2025-01-02T03:04:05.000Z",
        ),
        (
            "cust-ts-read-boundary",
            "0000-01-01T00:00:00.000Z",
            "9999-12-31T23:59:59.999Z",
        ),
    ] {
        conn.execute(
            "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
             VALUES (?1, 'Stored', 40, 12345, 'IDR', '', ?2, ?3)",
            rusqlite::params![id, created_at, updated_at],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    for (id, field) in [
        ("cust-ts-read-year-over", "created_at"),
        ("cust-ts-read-year-under", "updated_at"),
        ("cust-ts-read-leap-second", "created_at"),
        ("cust-ts-read-padded", "created_at"),
    ] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field: f, .. } if f == field),
            "expected Validation on {field} for {id}, got {err:?}"
        );
    }
    let boundary = repo.get_customer("cust-ts-read-boundary").unwrap().unwrap();
    assert_eq!(boundary.created_at, "0000-01-01T00:00:00.000Z");
    assert_eq!(boundary.updated_at, "9999-12-31T23:59:59.999Z");
    assert_eq!(boundary.loyalty_points, 40);
    assert_eq!(boundary.total_spent_minor, 12345);
}

/// Read/write door parity as a fixed point: every customer the read door
/// projects must be plantable through the create door verbatim and read
/// back identical (id aside). Each canonicalisation is pinned on its own
/// elsewhere; this pins their composition over one legacy-spelled stored
/// row — padded name, padded contact spellings, floored negative
/// balances, a lowercase padded currency, and offset stamps. If any
/// read-side projection drifted from what create accepts or stores
/// (verbatim currency, untrimmed name, an unfloored balance create
/// refuses by name), a restore/export round-trip through these doors
/// would either refuse a customer the read door just handed out or
/// silently rewrite the identity on the way back in.
#[test]
fn read_projection_is_a_create_door_fixed_point() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO customers (id, name, email, phone, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
         VALUES ('cust-legacy-a', '  Legacy Person  ', ' Legacy@Example.COM ', ' +62-812-3456 ', -50, -999, ' idr ', '  keep verbatim  ', '2025-01-02T10:04:05+07:00', '2025-01-02T03:04:06.500Z')",
        [],
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);
    let projected = repo.get_customer("cust-legacy-a").unwrap().unwrap();
    assert_eq!(projected.name, "Legacy Person");
    assert_eq!(
        projected.email.as_ref().unwrap().as_str(),
        "Legacy@Example.COM"
    );
    assert_eq!(projected.phone.as_ref().unwrap().as_str(), "+62-812-3456");
    assert_eq!(projected.loyalty_points, 0);
    assert_eq!(projected.total_spent_minor, 0);
    assert_eq!(projected.currency, "IDR");
    assert_eq!(projected.notes, "  keep verbatim  ");
    assert_eq!(projected.created_at, "2025-01-02T03:04:05.000Z");
    assert_eq!(projected.updated_at, "2025-01-02T03:04:06.500Z");

    let mut replanted = projected.clone();
    replanted.id = "cust-legacy-b".into();
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &replanted).unwrap();
    tx.commit().unwrap();

    let round_tripped = repo.get_customer("cust-legacy-b").unwrap().unwrap();
    assert_eq!(round_tripped.id, "cust-legacy-b");
    assert_eq!(round_tripped.name, projected.name);
    assert_eq!(round_tripped.email, projected.email);
    assert_eq!(round_tripped.phone, projected.phone);
    assert_eq!(round_tripped.loyalty_points, projected.loyalty_points);
    assert_eq!(round_tripped.total_spent_minor, projected.total_spent_minor);
    assert_eq!(round_tripped.currency, projected.currency);
    assert_eq!(round_tripped.notes, projected.notes);
    assert_eq!(round_tripped.created_at, projected.created_at);
    assert_eq!(round_tripped.updated_at, projected.updated_at);
}

/// A stored balance that is not an integer (SQLite type affinity lets a
/// REAL or TEXT value sit in an INTEGER column) is stored garbage in a
/// money field: it must refuse by field name like every other stored
/// garbage field, never truncate to a plausible balance and never
/// surface as a transient database error a caller would retry.
#[test]
fn get_customer_refuses_stored_non_integer_balances() {
    let conn = fresh();
    for (id, loyalty, spent) in [
        ("cust-real-points", "12.9", "100"),
        ("cust-text-points", "'lots'", "100"),
        ("cust-real-spent", "10", "999.99"),
        ("cust-text-spent", "10", "'lots'"),
    ] {
        conn.execute(
            &format!(
                "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
                 VALUES (?1, 'Stored', {loyalty}, {spent}, 'IDR', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')"
            ),
            rusqlite::params![id],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    for (id, field) in [
        ("cust-real-points", "loyalty_points"),
        ("cust-text-points", "loyalty_points"),
        ("cust-real-spent", "total_spent_minor"),
        ("cust-text-spent", "total_spent_minor"),
    ] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field: f, .. } if f == field),
            "expected Validation on {field} for {id}, got {err:?}"
        );
    }
}

/// The same type garbage in a stored TEXT field refuses by field name
/// instead of surfacing as a transient database error, while a
/// non-text stored contact projects absent under the same contract as
/// invalid contact text.
#[test]
fn get_customer_refuses_stored_non_text_fields_and_drops_non_text_contact() {
    let conn = fresh();
    for (id, name, email, phone, currency, notes, created) in [
        (
            "cust-blob-name",
            "X'00FF'",
            "NULL",
            "NULL",
            "'IDR'",
            "''",
            "'2025-01-01T00:00:00.000Z'",
        ),
        (
            "cust-blob-currency",
            "'Stored'",
            "NULL",
            "NULL",
            "X'00FF'",
            "''",
            "'2025-01-01T00:00:00.000Z'",
        ),
        (
            "cust-blob-notes",
            "'Stored'",
            "NULL",
            "NULL",
            "'IDR'",
            "X'00FF'",
            "'2025-01-01T00:00:00.000Z'",
        ),
        (
            "cust-blob-created",
            "'Stored'",
            "NULL",
            "NULL",
            "'IDR'",
            "''",
            "X'00FF'",
        ),
        (
            "cust-blob-contact",
            "'Stored'",
            "X'00FF'",
            "X'00FF'",
            "'IDR'",
            "''",
            "'2025-01-01T00:00:00.000Z'",
        ),
    ] {
        conn.execute(
            &format!(
                "INSERT INTO customers (id, name, email, phone, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
                 VALUES (?1, {name}, {email}, {phone}, 10, 100, {currency}, {notes}, {created}, '2025-01-01T00:00:00.000Z')"
            ),
            rusqlite::params![id],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    for (id, field) in [
        ("cust-blob-name", "name"),
        ("cust-blob-currency", "currency"),
        ("cust-blob-notes", "notes"),
        ("cust-blob-created", "created_at"),
    ] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field: f, .. } if f == field),
            "expected Validation on {field} for {id}, got {err:?}"
        );
    }
    let contact = repo.get_customer("cust-blob-contact").unwrap().unwrap();
    assert!(contact.email.is_none());
    assert!(contact.phone.is_none());
    assert_eq!(contact.loyalty_points, 10);
}

/// Erasure is fail-closed on a non-text tombstone stamp too: SQLite
/// type affinity lets a BLOB, INTEGER, or REAL sit in the TEXT
/// `erased_at` column (legacy/mirrored corruption), and NULL is the
/// only live spelling, so any non-NULL value is still a tombstone.
/// The read door already hides such a row (`erased_at IS NULL`), but
/// the create door read the stamp as `Option<String>`, so reusing
/// the retired id surfaced a transient database error a caller
/// would retry forever instead of the permanent Validation on id
/// every other tombstone spelling gives. Both doors pin it: get
/// reads absent, create refuses reuse as Validation on id, and the
/// tombstone row (money columns included) is left untouched.
#[test]
fn non_text_erased_at_tombstone_never_resurrects_or_frees_id() {
    let conn = fresh();
    for (id, erased_at) in [
        ("cust-erased-blob", "X'00FF'"),
        ("cust-erased-int", "0"),
        ("cust-erased-real", "1.5"),
    ] {
        conn.execute(
            &format!(
                "INSERT INTO customers (id, name, email, phone, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at, erased_at)
                 VALUES (?1, 'Erased customer', NULL, NULL, 0, 12345, 'IDR', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', {erased_at})"
            ),
            rusqlite::params![id],
        )
        .unwrap();
    }

    let repo = CrmRepository::new(&conn);
    for id in ["cust-erased-blob", "cust-erased-int", "cust-erased-real"] {
        assert!(
            repo.get_customer(id).unwrap().is_none(),
            "non-text erased_at must read as erased, not live, for {id}"
        );
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo
            .create_customer_tx(&tx, &make_customer(id, "New Person"))
            .unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "expected Validation on id reusing non-text tombstone {id}, got {err:?}"
        );
        drop(tx);
        let (name, total_spent): (String, i64) = conn
            .query_row(
                "SELECT name, total_spent_minor FROM customers WHERE id = ?1",
                rusqlite::params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(name, "Erased customer", "tombstone row must be untouched");
        assert_eq!(
            total_spent, 12345,
            "tombstone money columns must be untouched"
        );
    }
}

/// The tombstone check must fail closed when it cannot run: on a legacy
/// schema with no `erased_at` column the erased-id query errors, and
/// create must surface that database error and plant nothing — never
/// treat an unreadable tombstone state as "not erased" and insert past
/// the check (the planted row would also be unreadable through
/// `get_customer`, whose filter names the same column). Classification
/// is the namespaced store's database error, not `Validation`: the
/// caller supplied a valid customer, the storage shape is what is
/// broken.
#[test]
fn create_fails_closed_when_tombstone_column_is_unreadable() {
    let conn = fresh();
    conn.execute("DROP TABLE customers", []).unwrap();
    conn.execute(
        "CREATE TABLE customers (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            email TEXT,
            phone TEXT,
            loyalty_points INTEGER NOT NULL DEFAULT 0,
            total_spent_minor INTEGER NOT NULL DEFAULT 0,
            currency TEXT NOT NULL DEFAULT 'USD',
            notes TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL DEFAULT ''
        )",
        [],
    )
    .unwrap();

    let repo = CrmRepository::new(&conn);
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-legacy-schema", "Legacy Schema"))
        .unwrap_err();
    assert!(
        matches!(
            err,
            CrmError::Namespace(kasirmu_core::db::namespaced::NamespaceError::Db(_))
        ),
        "expected namespaced Db error when erased_at is unreadable, got {err:?}"
    );
    drop(tx);

    let planted: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(planted, 0, "no row may plant past a failed tombstone check");
}

/// An id built only from characters that render as nothing (zero-width
/// space/joiner, BOM, word joiner, bidi override, braille blank, tag
/// space) is not whitespace or control, so `validate_identity_exact`
/// alone lets it plant: the row renders blank in every customer list
/// while carrying loyalty points and lifetime spend, and whoever
/// presents that effectively blank spelling resolves the balance.
/// The loyalty and terminal balance/identity doors already refuse
/// this class via the `is_blank_identity` supplement; the CRM doors
/// that plant and project the same balance must not be looser. A
/// visible character alongside a format character stays a real,
/// byte-exact identity.
#[test]
fn invisible_only_customer_id_never_plants_or_resolves_a_balance() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    for id in [
        "\u{200b}",
        "\u{feff}\u{2060}",
        "\u{202e}",
        "\u{2800}",
        "\u{e0020}",
    ] {
        let mut impostor = make_customer(id, "Invisible");
        impostor.loyalty_points = 900;
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo.create_customer_tx(&tx, &impostor).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "expected Validation on id for create {id:?}, got {err:?}"
        );
        drop(tx);
    }
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0, "no invisible-only id may plant a row");

    conn.execute(
        "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
         VALUES (?1, 'Stored', 900, 12345, 'IDR', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        rusqlite::params!["\u{200d}"],
    )
    .unwrap();
    let err = repo.get_customer("\u{200d}").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "expected Validation on id for stored invisible id, got {err:?}"
    );
    assert!(
        repo.get_customer("\u{200c}").unwrap().is_none(),
        "an invisible spelling naming no row stays absent, not an error"
    );

    let visible = make_customer("cust-\u{200d}1", "Visible");
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &visible).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-\u{200d}1").unwrap().unwrap().name,
        "Visible"
    );
}

/// A name built only from characters that render as nothing (zero-width
/// space, BOM/word joiner, bidi override, braille blank, tag space) is
/// not whitespace, so the trimmed-empty check alone lets it plant: the
/// row renders blank in every customer list and search result while
/// carrying loyalty points and lifetime spend, indistinguishable from
/// any other blank-rendering customer a cashier might attach a sale or
/// redemption to. The terminal door already refuses an invisible-only
/// stored `name`, and this module refuses an invisible-only `id` for
/// the same balance; the name doors that plant and project that
/// balance must not be looser. A visible character alongside a format
/// character stays a real name.
#[test]
fn invisible_only_customer_name_never_plants_or_projects_a_balance() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    for (index, name) in [
        "\u{200b}",
        "\u{feff}\u{2060}",
        "\u{202e}",
        "\u{2800}",
        "\u{e0020}",
        " \u{200d} ",
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("cust-invisible-name-{index}");
        let mut impostor = make_customer(&id, name);
        impostor.loyalty_points = 900;
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo.create_customer_tx(&tx, &impostor).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "name"),
            "expected Validation on name for create {name:?}, got {err:?}"
        );
        drop(tx);
        assert!(repo.get_customer(&id).unwrap().is_none());
    }
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0, "no invisible-only name may plant a row");

    conn.execute(
        "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
         VALUES ('cust-stored-invisible-name', ?1, 900, 12345, 'IDR', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        rusqlite::params!["\u{200c}"],
    )
    .unwrap();
    let err = repo.get_customer("cust-stored-invisible-name").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "name"),
        "expected Validation on name for stored invisible name, got {err:?}"
    );

    let visible = make_customer("cust-visible-name", "Sari\u{200d} Dewi");
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &visible).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-visible-name")
            .unwrap()
            .unwrap()
            .name,
        "Sari\u{200d} Dewi"
    );
}

/// The exact-id match must not depend on the column collation a
/// rebuilt/restored table happens to declare, the twin of the
/// terminal lookup pin: under `COLLATE NOCASE` a case-variant
/// spelling would otherwise resolve the row, loyalty points and
/// lifetime spend included, and under `COLLATE RTRIM` a padded
/// spelling would resolve it too — both spellings the exact-id pin
/// above says resolve nothing. The erased-id check on the create
/// door judges the same exact spelling: a case-variant of an erased
/// id is a different identity, so under a NOCASE primary key it
/// meets the storage conflict a live duplicate meets, never the
/// erased-id validation the exact spelling earns. The exact
/// spelling still resolves on the same rebuilt schema, so the
/// refusal is the spelling, not the schema.
#[test]
fn exact_match_ignores_column_collation() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id TEXT PRIMARY KEY COLLATE NOCASE, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency, created_at, updated_at)
         VALUES
             ('cust-case', 'Case', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
             ('cust-gone', 'Gone', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         UPDATE customers SET erased_at = '2025-06-01T00:00:00.000Z'
             WHERE id = 'cust-gone';",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    assert!(
        repo.get_customer("CUST-CASE").unwrap().is_none(),
        "case-variant id must resolve nothing even under COLLATE NOCASE"
    );
    let exact = repo.get_customer("cust-case").unwrap().unwrap();
    assert_eq!(exact.loyalty_points, 900);
    assert_eq!(exact.total_spent_minor, 12345);

    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-gone", "Reuse"))
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "exact erased id reuse stays Validation under COLLATE NOCASE, got {err:?}"
    );
    drop(tx);

    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("CUST-GONE", "Variant"))
        .unwrap_err();
    assert!(
        matches!(&err, CrmError::Namespace(inner) if format!("{inner:?}").contains("UNIQUE")),
        "case-variant of an erased id is a different identity meeting the \
         storage conflict, not the erased-id refusal, got {err:?}"
    );
    drop(tx);
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 2, "neither reuse spelling may plant a row");

    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id TEXT PRIMARY KEY COLLATE RTRIM, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency, created_at, updated_at)
         VALUES
             ('cust-pad', 'Pad', 700, 54321, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    assert!(
        repo.get_customer("cust-pad   ").unwrap().is_none(),
        "padded id must resolve nothing even under COLLATE RTRIM"
    );
    let exact = repo.get_customer("cust-pad").unwrap().unwrap();
    assert_eq!(exact.loyalty_points, 700);
}

/// Two live rows carrying one id is an ambiguous identity, never a
/// first-row-wins lookup, the twin of the terminal lookup refusal:
/// the schema declares `id` the primary key, so duplicates mean the
/// table was rebuilt/restored outside the writers, and the rows can
/// disagree on exactly the balances a caller trusts — one row with
/// 900 loyalty points and a lifetime spend, its twin with none.
/// Picking whichever row the scan returns first would present one
/// customer's balance as the other's, nondeterministically.
/// Identical duplicates refuse too: the identity is ambiguous even
/// when today's rows happen to agree. A single row on the same
/// rebuilt schema still resolves, so the refusal is the
/// multiplicity, not the schema.
#[test]
fn get_customer_refuses_duplicate_id_rows() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id TEXT, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency, created_at, updated_at)
         VALUES
             ('cust-dup', 'Sari', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
             ('cust-dup', 'Sari', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
             ('cust-same', 'Bima', 500, 777, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
             ('cust-same', 'Bima', 500, 777, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
             ('cust-single', 'Dewi', 700, 54321, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    for id in ["cust-dup", "cust-same"] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "{id}: duplicate id rows must refuse as ambiguous identity, got {err:?}"
        );
    }

    let single = repo.get_customer("cust-single").unwrap().unwrap();
    assert_eq!(single.loyalty_points, 700);
    assert_eq!(single.total_spent_minor, 54321);
}

/// A live row scanned before its erased twin must not free the id:
/// the erased-id check on the create door read only the first
/// matching row, so in a rebuilt/restored table without the primary
/// key a live-plus-erased duplicate pair planted a fresh customer
/// over the tombstone whenever the live row scanned first —
/// resurrecting an identity that was erased, with new PII and
/// balances, while the erased-first ordering refused. The verdict
/// must not depend on scan order: any erased row retires the id.
#[test]
fn create_refuses_erased_id_behind_a_live_duplicate_row() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id TEXT, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              created_at, updated_at, erased_at)
         VALUES
             ('cust-live-first', 'Sari', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-live-first', 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-01T00:00:00.000Z'),
             ('cust-erased-first', 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-01T00:00:00.000Z'),
             ('cust-erased-first', 'Sari', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    for id in ["cust-live-first", "cust-erased-first"] {
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo
            .create_customer_tx(&tx, &make_customer(id, "Resurrected"))
            .unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "{id}: an erased twin retires the id in either scan order, got {err:?}"
        );
        drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM customers WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 2, "{id}: the refused create must plant no row");
    }
}

/// A live row beside its erased twin must not resurrect the retired
/// identity on the read door: `get_customer` filtered tombstones out
/// before judging multiplicity, so in a rebuilt/restored table
/// without the primary key a live-plus-erased pair presented the
/// live row — loyalty points and lifetime spend included — for an
/// id the create door refuses as permanently erased, in either scan
/// order. The read verdict must match: any erased twin beside a
/// live row refuses as an ambiguous/retired identity, never a
/// balance. An erased row alone still reads absent (pinned above),
/// and a single live row on the same rebuilt schema still resolves.
#[test]
fn get_customer_refuses_live_row_beside_erased_twin() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id TEXT, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              created_at, updated_at, erased_at)
         VALUES
             ('cust-live-first', 'Sari', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-live-first', 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-01T00:00:00.000Z'),
             ('cust-erased-first', 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-01T00:00:00.000Z'),
             ('cust-erased-first', 'Sari', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-single-live', 'Dewi', 700, 54321, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    for id in ["cust-live-first", "cust-erased-first"] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "{id}: a live row beside an erased twin must refuse, got {err:?}"
        );
    }

    let single = repo.get_customer("cust-single-live").unwrap().unwrap();
    assert_eq!(single.loyalty_points, 700);
}

/// A control-bearing customer name must not plant or project: the name
/// is the display identity rendered beside the loyalty balance in
/// every list and search result and forwarded to printed customer
/// documents, so an interior ESC is a printer command (ESC p kicks
/// the cash drawer, the inventory stored-name twin's rationale) and
/// an interior newline forges an extra line under a balance-bearing
/// identity. Trimming only strips the edges, so interior tab, DEL,
/// and C1 controls survive it. The id door already refuses control
/// spellings and the inventory name door refuses this class; the
/// customer name doors must not be looser. Interior plain space and
/// non-ASCII letters stay a real name.
#[test]
fn control_bearing_customer_name_never_plants_or_projects_a_balance() {
    let conn = fresh();
    let repo = CrmRepository::new(&conn);
    for (index, name) in [
        "Sari\nDewi",
        "Sari\u{1b}pDewi",
        "Sari\tDewi",
        "Sari\u{7f}Dewi",
        "Sari\u{85}Dewi",
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("cust-control-name-{index}");
        let mut impostor = make_customer(&id, name);
        impostor.loyalty_points = 900;
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo.create_customer_tx(&tx, &impostor).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "name"),
            "expected Validation on name for create {name:?}, got {err:?}"
        );
        drop(tx);
    }
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0, "no control-bearing name may plant a row");

    conn.execute(
        "INSERT INTO customers (id, name, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
         VALUES ('cust-stored-control-name', ?1, 900, 12345, 'IDR', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        rusqlite::params!["Sari\u{1b}pDewi"],
    )
    .unwrap();
    let err = repo.get_customer("cust-stored-control-name").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "name"),
        "expected Validation on name for stored control name, got {err:?}"
    );

    let legit = make_customer("cust-legit-name", "Sari Déwi O'Neil");
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &legit).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-legit-name").unwrap().unwrap().name,
        "Sari Déwi O'Neil"
    );
}

/// Affinity is the twin of the collation loosening pinned above: a
/// rebuilt/restored table declaring `id` with NUMERIC affinity stores
/// '001234' as the integer 1234 and applies that affinity to the
/// presented text, so numeric-variant spellings ('1234', '+1234',
/// '1234.0') compare equal to the row. No spelling may resolve the
/// balance: the stored id is not text, so every matching spelling —
/// the planted one included — refuses as stored corruption naming
/// `id`, the classification every other non-text stored field gets,
/// rather than projecting points under a spelling that was never
/// established as text. The create door keeps the same affinity
/// match in its erased-id check on purpose: a numeric variant of an
/// erased id refuses as erased instead of planting a second row the
/// column cannot tell from the tombstone, and a variant of a live id
/// meets the primary-key conflict, so neither plants a duplicate. A
/// text id on the same rebuilt schema still resolves exactly, so the
/// refusal is the affinity, not the schema.
#[test]
fn numeric_affinity_id_never_resolves_or_plants_a_balance() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id NUMERIC PRIMARY KEY, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency, created_at, updated_at)
         VALUES
             ('001234', 'Numeric', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
             ('cust-text', 'Text', 700, 54321, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let stored_type: String = conn
        .query_row(
            "SELECT typeof(id) FROM customers WHERE name = 'Numeric'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_type, "integer", "fixture must really store a number");
    let repo = CrmRepository::new(&conn);

    for spelling in ["001234", "1234", "+1234", "1234.0"] {
        let err = repo.get_customer(spelling).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "numeric spelling {spelling:?} must refuse on id, never resolve \
             the balance, got {err:?}"
        );
    }
    let exact = repo.get_customer("cust-text").unwrap().unwrap();
    assert_eq!(exact.loyalty_points, 700);
    assert_eq!(exact.total_spent_minor, 54321);

    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("1234", "Variant"))
        .unwrap_err();
    assert!(
        matches!(&err, CrmError::Namespace(inner) if format!("{inner:?}").contains("UNIQUE")),
        "numeric variant of a live id meets the storage conflict, got {err:?}"
    );
    drop(tx);

    conn.execute(
        "UPDATE customers SET erased_at = '2025-06-01T00:00:00.000Z' WHERE name = 'Numeric'",
        [],
    )
    .unwrap();
    for spelling in ["001234", "1234"] {
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo
            .create_customer_tx(&tx, &make_customer(spelling, "Reuse"))
            .unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "numeric spelling {spelling:?} of an erased id must refuse as \
             erased, got {err:?}"
        );
        drop(tx);
    }
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 2, "no numeric variant may plant a row");
}

/// Creating over a live row must not plant a duplicate identity when
/// the rebuilt/restored table lost its primary key: the erased-id
/// check passes a live row, so the insert used to succeed and plant a
/// second balance-bearing row under one id — after which the read
/// door refuses the identity as ambiguous, so the caller was told
/// the create succeeded for a customer no door can then resolve, and
/// whichever balance a first-row reader picks may be the impostor's.
/// The primary key is the usual reporter of a live duplicate, so the
/// refusal keeps that storage-conflict classification; a fresh id on
/// the same rebuilt schema still plants.
#[test]
fn create_over_live_row_never_plants_duplicate_identity() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id TEXT, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              created_at, updated_at, erased_at)
         VALUES
             ('cust-live', 'Sari', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-dup', 'Bima', 500, 777, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-dup', 'Bima', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    for (id, expected_rows) in [("cust-live", 1), ("cust-dup", 2)] {
        let mut impostor = make_customer(id, "Impostor");
        impostor.loyalty_points = 999_999;
        impostor.total_spent_minor = 999_999;
        let tx = conn.unchecked_transaction().unwrap();
        let err = repo.create_customer_tx(&tx, &impostor).unwrap_err();
        assert!(
            matches!(
                &err,
                CrmError::Namespace(kasirmu_core::db::namespaced::NamespaceError::Db(message))
                    if message.contains("UNIQUE")
            ),
            "{id}: a live duplicate must refuse as a storage conflict, got {err:?}"
        );
        drop(tx);
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM customers WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, expected_rows, "{id}: refused create plants no row");
    }
    let original = repo.get_customer("cust-live").unwrap().unwrap();
    assert_eq!(original.name, "Sari");
    assert_eq!(original.loyalty_points, 900);
    assert_eq!(original.total_spent_minor, 12345);

    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-new", "Dewi"))
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(repo.get_customer("cust-new").unwrap().unwrap().name, "Dewi");
}

/// The multiplicity verdict must not depend on scan order beyond the
/// first two matching rows: `get_customer` read at most two rows, so
/// two erased rows scanned ahead of a live third read absent — while
/// the same live-plus-erased identity in any other order refuses, and
/// the create door refuses the id as erased. A caller distinguishing
/// absent (plantable) from erased (retired permanently) was told the
/// wrong one by row order alone. Any erased row beside a live one
/// retires the identity however many tombstones precede it; erased
/// rows alone still read absent, and a single live row on the same
/// rebuilt schema still resolves.
#[test]
fn get_customer_refuses_live_row_behind_two_erased_twins() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id TEXT, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              created_at, updated_at, erased_at)
         VALUES
             ('cust-two-erased-first', 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-01T00:00:00.000Z'),
             ('cust-two-erased-first', 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-02T00:00:00.000Z'),
             ('cust-two-erased-first', 'Sari', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-erased-only', 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-01T00:00:00.000Z'),
             ('cust-erased-only', 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-02T00:00:00.000Z'),
             ('cust-erased-only', 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-03T00:00:00.000Z'),
             ('cust-single-live', 'Dewi', 700, 54321, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    let err = repo.get_customer("cust-two-erased-first").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "a live row behind two erased twins must refuse as erased, got {err:?}"
    );
    assert!(
        repo.get_customer("cust-erased-only").unwrap().is_none(),
        "erased rows alone still read absent"
    );
    let single = repo.get_customer("cust-single-live").unwrap().unwrap();
    assert_eq!(single.loyalty_points, 700);
}

/// A stored id carrying the same spelling in a non-text SQLite type
/// is the same identity wearing a type variant: a BLOB id sits in
/// the production TEXT primary key untouched by affinity (affinity
/// never converts a BLOB), and an INTEGER id survives in a rebuilt
/// table whose id column lost its type name. Neither compares equal
/// to the text spelling, so the exact-match doors read the row as
/// absent and the create door plants a second balance-bearing row
/// under one rendered id — or reuses an erased id whose tombstone
/// wears the variant. The numeric-affinity pin refuses the variant
/// affinity happens to match; a variant affinity cannot match must
/// not be looser. A live variant refuses the read by field name
/// and meets the storage conflict on create, an erased variant
/// retires the id on both doors, and an unrelated variant row
/// blocks nothing.
#[test]
fn type_variant_customer_id_never_resolves_or_plants_a_balance() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              notes, created_at, updated_at, erased_at)
         VALUES
             (CAST('cust-blob-live' AS BLOB), 'Blob', 900, 12345, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (CAST('cust-blob-erased' AS BLOB), 'Erased customer', 0, 12345,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', '2025-06-01T00:00:00.000Z'),
             (CAST('cust-blob-other' AS BLOB), 'Other', 700, 54321, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    let err = repo.get_customer("cust-blob-live").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "a live blob-id row must refuse on id, never read absent, got {err:?}"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-blob-live", "Variant"))
        .unwrap_err();
    assert!(
        matches!(&err, CrmError::Namespace(inner) if format!("{inner:?}").contains("UNIQUE")),
        "creating over a live blob-id twin meets the storage conflict, got {err:?}"
    );
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop rolls back before the next transaction

    assert!(
        repo.get_customer("cust-blob-erased").unwrap().is_none(),
        "an erased blob-id row alone still reads absent"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-blob-erased", "Reuse"))
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "an erased blob-id tombstone retires the id, got {err:?}"
    );
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop rolls back before the next transaction

    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-fresh", "Dewi"))
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-fresh").unwrap().unwrap().name,
        "Dewi"
    );
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 4, "no variant spelling may plant a duplicate row");

    // The integer twin in a rebuilt table whose id column lost its
    // type name (no affinity to rescue the match), beside an exact
    // live row and an exact erased row wearing blob twins.
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              created_at, updated_at, erased_at)
         VALUES
             (1234, 'Numeric', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-exact-live', 'Sari', 700, 54321, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (CAST('cust-exact-live' AS BLOB), 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-01T00:00:00.000Z');",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    let err = repo.get_customer("1234").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "a live integer-id row must refuse on id, never read absent, got {err:?}"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("1234", "Variant"))
        .unwrap_err();
    assert!(
        matches!(&err, CrmError::Namespace(inner) if format!("{inner:?}").contains("UNIQUE")),
        "creating over a live integer-id twin meets the storage conflict, got {err:?}"
    );
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop rolls back before the next transaction

    let err = repo.get_customer("cust-exact-live").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "an exact live row beside an erased blob twin must refuse, got {err:?}"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-exact-live", "Reuse"))
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "an erased blob twin retires the exact id on create, got {err:?}"
    );
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop rolls back before the next transaction
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 3, "no variant spelling may plant a duplicate row");
}

/// An integral REAL id is the integer identity wearing a float
/// spelling: in a rebuilt table whose id column lost its type name
/// (no affinity to rescue the match), `1234.0` stores as REAL and
/// `CAST(id AS TEXT)` renders it `1234.0`, so the type-variant
/// predicate judged it a different identity from the canonical
/// `1234` every caller presents. The read door read the
/// balance-bearing row as absent, the create door planted a second
/// row under the same numeric identity, an erased REAL tombstone
/// freed its id for reuse, and an exact live row beside an erased
/// REAL twin presented its balance for a retired identity. A
/// fractional REAL (`9999.5`) is a genuinely different identity and
/// must block nothing, and a large integral REAL must match by its
/// exact integer value, not by its float rendering.
#[test]
fn integral_real_customer_id_never_resolves_or_plants_a_balance() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (
             id, name TEXT NOT NULL,
             email TEXT, phone TEXT,
             loyalty_points INTEGER NOT NULL DEFAULT 0,
             total_spent_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'USD',
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             erased_at TEXT
         );
         INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              created_at, updated_at, erased_at)
         VALUES
             (1234.0, 'Real', 900, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (5678.0, 'Erased customer', 0, 12345, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-01T00:00:00.000Z'),
             (7777.0, 'Erased customer', 0, 0, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
              '2025-06-01T00:00:00.000Z'),
             ('7777', 'Sari', 700, 54321, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (9999.5, 'Fractional', 500, 111, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (9007199254740992.0, 'Large', 300, 222, 'IDR',
              '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);",
    )
    .unwrap();
    let stored_type: String = conn
        .query_row(
            "SELECT typeof(id) FROM customers WHERE name = 'Real'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_type, "real", "fixture must really store a float");
    let repo = CrmRepository::new(&conn);

    for id in ["1234", "9007199254740992"] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "a live integral-real id {id} must refuse on id, never read              absent, got {err:?}"
        );
    }
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("1234", "Variant"))
        .unwrap_err();
    assert!(
        matches!(&err, CrmError::Namespace(inner) if format!("{inner:?}").contains("UNIQUE")),
        "creating over a live integral-real twin meets the storage          conflict, got {err:?}"
    );
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop rolls back before the next transaction

    assert!(
        repo.get_customer("5678").unwrap().is_none(),
        "an erased integral-real row alone still reads absent"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("5678", "Reuse"))
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "an erased integral-real tombstone retires the id, got {err:?}"
    );
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop rolls back before the next transaction

    let err = repo.get_customer("7777").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "an exact live row beside an erased integral-real twin must          refuse, never present the balance, got {err:?}"
    );

    // A fractional REAL is a different identity: it blocks neither
    // the read nor the create of its integer neighbour.
    assert!(repo.get_customer("9999").unwrap().is_none());
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("9999", "Dewi"))
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(repo.get_customer("9999").unwrap().unwrap().name, "Dewi");
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 7, "no real spelling may plant a duplicate row");
}

/// A stored id padded with whitespace is the same rendered identity
/// wearing a non-canonical spelling, the text twin of the type-variant
/// rows above: the create door refuses a padded id, so such a row is
/// legacy/mirrored material, yet it carries loyalty points and lifetime
/// spend under a spelling no canonical lookup names. Judging only the
/// exact spelling read the balance-bearing padded row as absent and
/// invited a duplicate create under one rendered id, an erased padded
/// tombstone freed its retired id for reuse, and an exact live row
/// beside a padded twin presented its balance while a second row
/// claimed the same rendered identity. A padded row naming a different
/// customer blocks nothing, and a padded caller spelling still reads
/// absent (exact-id lookup).
#[test]
fn padded_customer_id_twin_never_resolves_or_plants_a_balance() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              notes, created_at, updated_at, erased_at)
         VALUES
             (' cust-pad-live ', 'Padded', 900, 12345, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (char(9) || 'cust-pad-erased' || char(10), 'Erased customer', 0, 12345,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', '2025-06-01T00:00:00.000Z'),
             (char(160) || 'cust-pad-beside-erased', 'Erased customer', 0, 0,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', '2025-06-01T00:00:00.000Z'),
             ('cust-pad-beside-erased', 'Sari', 700, 54321, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (' cust-pad-beside-live', 'Padded', 900, 12345, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-pad-beside-live', 'Dewi', 100, 222, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (' cust-other ', 'Other', 700, 54321, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    let err = repo.get_customer("cust-pad-live").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "a live padded-id row must refuse on id, never read absent, got {err:?}"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-pad-live", "Twin"))
        .unwrap_err();
    assert!(
        matches!(&err, CrmError::Namespace(inner) if format!("{inner:?}").contains("UNIQUE")),
        "creating over a live padded-id twin meets the storage conflict, got {err:?}"
    );
    drop(tx);

    assert!(
        repo.get_customer("cust-pad-erased").unwrap().is_none(),
        "an erased padded-id row alone still reads absent"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-pad-erased", "Reuse"))
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "an erased padded-id tombstone retires the id, got {err:?}"
    );
    drop(tx);

    for id in ["cust-pad-beside-erased", "cust-pad-beside-live"] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "an exact live row beside a padded twin must refuse on id, \
             never present the balance, got {err:?} for {id}"
        );
    }
    assert!(
        repo.get_customer("  cust-pad-live").unwrap().is_none(),
        "a padded caller spelling still reads absent, never fuzzy-matches"
    );

    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-fresh-pad", "Dewi"))
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-fresh-pad").unwrap().unwrap().name,
        "Dewi"
    );
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 8, "no padded spelling may plant a duplicate row");
}

/// A stored id edged with control characters is the same bearing
/// identity as the exact spelling in a non-canonical form, exactly
/// like the whitespace-padded twin: the create door refuses any
/// control-bearing id, so the row is legacy/mirrored material, yet
/// it carries balances under a spelling no canonical lookup names.
/// Judging only whitespace padding read the live row as absent and
/// let create plant a second balance-bearing row under one bearing
/// identity, and let an erased control-edged tombstone's id be
/// reused — resurrecting an erased identity. An interior control
/// stays part of the spelling and bears on nothing.
#[test]
fn control_edged_customer_id_twin_never_resolves_or_plants_a_balance() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              notes, created_at, updated_at, erased_at)
         VALUES
             ('cust-ctl-live' || char(27), 'Control', 900, 12345, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (char(27) || 'cust-ctl-erased', 'Erased customer', 0, 12345,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', '2025-06-01T00:00:00.000Z'),
             (char(155) || 'cust-ctl-beside-erased', 'Erased customer', 0, 0,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', '2025-06-01T00:00:00.000Z'),
             ('cust-ctl-beside-erased', 'Sari', 700, 54321, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (' cust-ctl-beside-live' || char(7), 'Control', 900, 12345, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-ctl-beside-live', 'Dewi', 100, 222, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust' || char(27) || '-ctl-interior', 'Interior', 700, 54321,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', NULL);",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    let err = repo.get_customer("cust-ctl-live").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "a live control-edged-id row must refuse on id, never read absent, got {err:?}"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-ctl-live", "Twin"))
        .unwrap_err();
    assert!(
        matches!(&err, CrmError::Namespace(inner) if format!("{inner:?}").contains("UNIQUE")),
        "creating over a live control-edged-id twin meets the storage conflict, got {err:?}"
    );
    drop(tx);

    assert!(
        repo.get_customer("cust-ctl-erased").unwrap().is_none(),
        "an erased control-edged-id row alone still reads absent"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-ctl-erased", "Reuse"))
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "an erased control-edged-id tombstone retires the id, got {err:?}"
    );
    drop(tx);

    for id in ["cust-ctl-beside-erased", "cust-ctl-beside-live"] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "an exact live row beside a control-edged twin must refuse on id, \
             never present the balance, got {err:?} for {id}"
        );
    }

    // An interior control is part of the spelling: it bears on no
    // exact identity, so the exact id still reads absent and plants.
    assert!(
        repo.get_customer("cust-ctl-interior").unwrap().is_none(),
        "an interior-control id must not bear on the exact spelling"
    );
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-ctl-interior", "Dewi"))
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-ctl-interior")
            .unwrap()
            .unwrap()
            .name,
        "Dewi"
    );
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        count, 8,
        "no control-edged spelling may plant a duplicate row"
    );
}

/// A stored id edged with NUL is the same bearing identity as the
/// exact spelling in a non-canonical form, exactly like the
/// whitespace- and control-edged twins: the create door refuses any
/// control-bearing id, so the row is legacy/mirrored material, yet
/// it carries balances under a spelling no canonical lookup names.
/// SQLite `TRIM` is NUL-blind (its trim set and subject stop at the
/// first NUL byte), so the SQL twin predicate alone read the live
/// row as absent and let create plant a second balance-bearing row
/// under one bearing identity, and let an erased NUL-edged
/// tombstone's id be reused — resurrecting an erased identity,
/// including when NUL mixes with other edge characters. An
/// interior NUL stays part of the spelling and bears on nothing.
#[test]
fn nul_edged_customer_id_twin_never_resolves_or_plants_a_balance() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO customers
             (id, name, loyalty_points, total_spent_minor, currency,
              notes, created_at, updated_at, erased_at)
         VALUES
             ('cust-nul-live' || char(0), 'Nul', 900, 12345, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             (char(0) || 'cust-nul-erased', 'Erased customer', 0, 12345,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', '2025-06-01T00:00:00.000Z'),
             (char(0) || ' cust-nul-beside-erased', 'Erased customer', 0, 0,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', '2025-06-01T00:00:00.000Z'),
             ('cust-nul-beside-erased', 'Sari', 700, 54321, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust-nul-beside-live' || char(0) || ' ', 'Nul', 900, 12345,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', NULL),
             ('cust-nul-beside-live', 'Dewi', 100, 222, 'IDR',
              '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL),
             ('cust' || char(0) || '-nul-interior', 'Interior', 700, 54321,
              'IDR', '', '2025-01-01T00:00:00.000Z',
              '2025-01-01T00:00:00.000Z', NULL);",
    )
    .unwrap();
    let repo = CrmRepository::new(&conn);

    let err = repo.get_customer("cust-nul-live").unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "a live NUL-edged-id row must refuse on id, never read absent, got {err:?}"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-nul-live", "Twin"))
        .unwrap_err();
    assert!(
        matches!(&err, CrmError::Namespace(inner) if format!("{inner:?}").contains("UNIQUE")),
        "creating over a live NUL-edged-id twin meets the storage conflict, got {err:?}"
    );
    drop(tx);

    assert!(
        repo.get_customer("cust-nul-erased").unwrap().is_none(),
        "an erased NUL-edged-id row alone still reads absent"
    );
    let tx = conn.unchecked_transaction().unwrap();
    let err = repo
        .create_customer_tx(&tx, &make_customer("cust-nul-erased", "Reuse"))
        .unwrap_err();
    assert!(
        matches!(err, CrmError::Validation { field, .. } if field == "id"),
        "an erased NUL-edged-id tombstone retires the id, got {err:?}"
    );
    drop(tx);

    for id in ["cust-nul-beside-erased", "cust-nul-beside-live"] {
        let err = repo.get_customer(id).unwrap_err();
        assert!(
            matches!(err, CrmError::Validation { field, .. } if field == "id"),
            "an exact live row beside a NUL-edged twin must refuse on id, \
             never present the balance, got {err:?} for {id}"
        );
    }

    // An interior NUL is part of the spelling: it bears on no exact
    // identity, so the exact id still reads absent and plants.
    assert!(
        repo.get_customer("cust-nul-interior").unwrap().is_none(),
        "an interior-NUL id must not bear on the exact spelling"
    );
    let tx = conn.unchecked_transaction().unwrap();
    repo.create_customer_tx(&tx, &make_customer("cust-nul-interior", "Dewi"))
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        repo.get_customer("cust-nul-interior")
            .unwrap()
            .unwrap()
            .name,
        "Dewi"
    );
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM customers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 8, "no NUL-edged spelling may plant a duplicate row");
}
