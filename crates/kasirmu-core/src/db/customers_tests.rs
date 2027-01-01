use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_customers(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO customers (id, name, email, phone, notes, created_at, updated_at) VALUES
            ('cust-1', 'Alice',  'alice@example.com',  '+1-555-0101', 'Regular',   '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('cust-2', 'Bob',    NULL,                 '+1-555-0102', '',          '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('cust-3', 'Carol',  'carol@example.com',  NULL,          'VIP',       '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    ).unwrap();
}

// ── MSL-44: an invalid email/phone must not be STORED ───────────

/// The store wrote the raw string to the column while every API surface
/// reported `None`, so the bad value persisted invisibly.
///
/// `create_customer` and `update_customer` both bind `email`/`phone` straight
/// into the INSERT/UPDATE, and only apply `Email::new(..).ok()` when building
/// the returned struct — so an invalid address is written to disk and then
/// reported as absent:
///
/// ```text
/// PROBE returned email      = None
/// PROBE stored   email      = Some("not-an-email")
/// PROBE read-back           = None
/// PROBE after-update stored = Some("also-bad")
/// ```
///
/// Every current caller validates first (the bridge's and tablet's
/// `validate_customer_fields`, and the CLI), so this is a latent trap rather
/// than a live wrong answer — but it is the worst kind: the type system says
/// the field is `None` in every direction while the column holds garbage, and
/// any future reader of the raw column (a report, an export, a sync push)
/// silently picks it up. The store already validates `name` itself, so it is
/// the right layer for these two as well.
#[test]
fn an_invalid_email_is_stored_as_null_not_verbatim() {
    let conn = fresh();
    let s = store(&conn);

    let c = s
        .create_customer("X", Some("not-an-email"), None, None)
        .unwrap();
    assert!(c.email.is_none(), "the API reports no email");

    // The COLUMN must agree with the API. Before the fix it held the raw string,
    // so a reader of the raw column saw a value every caller believed absent.
    let raw: Option<String> = conn
        .query_row(
            "SELECT email FROM customers WHERE id = ?1",
            rusqlite::params![c.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        raw, None,
        "an unparseable email must be stored as NULL, not as the caller's raw string"
    );
    assert!(
        s.get_customer(&c.id).unwrap().unwrap().email.is_none(),
        "and the read path agrees"
    );
}

#[test]
fn an_invalid_phone_is_stored_as_null_not_verbatim() {
    let conn = fresh();
    let s = store(&conn);
    let c = s
        .create_customer("Bob", None, Some("+1-555-0102"), None)
        .unwrap();

    s.update_customer(&c.id, "Bob", None, Some("call me"), None)
        .unwrap();

    let raw: Option<String> = conn
        .query_row(
            "SELECT phone FROM customers WHERE id = ?1",
            rusqlite::params![c.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        raw, None,
        "an unparseable phone must be stored as NULL, not as the caller's raw string"
    );
}

/// A valid value still round-trips verbatim, trimmed — the property the fix must
/// not break.
#[test]
fn a_valid_email_and_phone_are_stored_verbatim() {
    let conn = fresh();
    let s = store(&conn);
    let c = s
        .create_customer("Zoe", Some(" zoe@example.com "), Some("+1-555-0199"), None)
        .unwrap();

    assert_eq!(
        c.email.as_ref().map(ToString::to_string).as_deref(),
        Some("zoe@example.com")
    );
    assert_eq!(
        c.phone.as_ref().map(ToString::to_string).as_deref(),
        Some("+1-555-0199")
    );
    let (raw_e, raw_p): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT email, phone FROM customers WHERE id = ?1",
            rusqlite::params![c.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        raw_e.as_deref(),
        Some("zoe@example.com"),
        "trimmed, not raw"
    );
    assert_eq!(raw_p.as_deref(), Some("+1-555-0199"));
}

// ── List ────────────────────────────────────────────────────────

#[test]
fn list_customers_empty_db() {
    let conn = fresh();
    let customers = store(&conn).list_customers().unwrap();
    assert_eq!(customers, []);
}

#[test]
fn list_customers_returns_all() {
    let conn = fresh();
    seed_customers(&conn);
    let customers = store(&conn).list_customers().unwrap();
    assert_eq!(customers.len(), 3);
    assert_eq!(customers[0].name, "Alice");
    assert_eq!(customers[1].name, "Bob");
    assert_eq!(customers[2].name, "Carol");
}

// ── Get ─────────────────────────────────────────────────────────

#[test]
fn get_customer_found() {
    let conn = fresh();
    seed_customers(&conn);
    let c = store(&conn).get_customer("cust-1").unwrap().unwrap();
    assert_eq!(c.name, "Alice");
    assert_eq!(
        c.email.as_ref().map(foundation::Email::as_str),
        Some("alice@example.com")
    );
    assert_eq!(
        c.phone.as_ref().map(foundation::Phone::as_str),
        Some("+1-555-0101")
    );
    assert_eq!(c.notes, "Regular");
}

#[test]
fn get_customer_not_found() {
    let conn = fresh();
    let c = store(&conn).get_customer("nope").unwrap();
    assert!(c.is_none());
}

#[test]
fn get_customer_nullable_fields() {
    let conn = fresh();
    seed_customers(&conn);
    let c = store(&conn).get_customer("cust-2").unwrap().unwrap();
    assert_eq!(c.name, "Bob");
    assert!(c.email.is_none());
    assert_eq!(
        c.phone.as_ref().map(foundation::Phone::as_str),
        Some("+1-555-0102")
    );
}

// ── Create ──────────────────────────────────────────────────────

#[test]
fn create_customer_minimal() {
    let conn = fresh();
    let c = store(&conn)
        .create_customer("Diana", None, None, None)
        .unwrap();
    assert_eq!(c.name, "Diana");
    assert!(c.email.is_none());
    assert!(c.phone.is_none());
    assert_eq!(c.notes, "");
    assert_ne!(c.id, "");
}

#[test]
fn create_customer_with_all_fields() {
    let conn = fresh();
    let c = store(&conn)
        .create_customer(
            "Diana",
            Some("diana@test.com"),
            Some("555-0100"), // Phone needs digits; dashes alone won't parse
            Some("Preferred"),
        )
        .unwrap();
    assert_eq!(c.name, "Diana");
    assert_eq!(
        c.email.as_ref().map(foundation::Email::as_str),
        Some("diana@test.com")
    );
    assert_eq!(
        c.phone.as_ref().map(foundation::Phone::as_str),
        Some("555-0100")
    );
    assert_eq!(c.notes, "Preferred");
    assert_eq!(c.loyalty_points, 0);
    assert_eq!(c.total_spent_minor, 0);
}

#[test]
fn create_customer_empty_name() {
    let conn = fresh();
    let err = store(&conn)
        .create_customer("   ", None, None, None)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

// ── Update ──────────────────────────────────────────────────────

#[test]
fn update_customer_basic() {
    let conn = fresh();
    seed_customers(&conn);
    let updated = store(&conn)
        .update_customer(
            "cust-1",
            "Alice Updated",
            Some("alice@new.com"),
            None,
            Some("Changed"),
        )
        .unwrap();
    assert_eq!(updated.name, "Alice Updated");
    assert_eq!(
        updated.email.as_ref().map(foundation::Email::as_str),
        Some("alice@new.com")
    );
    assert_eq!(updated.notes, "Changed");
    assert!(updated.updated_at.as_str() > "2025-01-01");
}

#[test]
fn update_customer_not_found() {
    let conn = fresh();
    let err = store(&conn)
        .update_customer("nope", "X", None, None, None)
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn update_customer_empty_name() {
    let conn = fresh();
    seed_customers(&conn);
    let err = store(&conn)
        .update_customer("cust-1", "", None, None, None)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

// ── Delete ──────────────────────────────────────────────────────

#[test]
fn delete_customer_removes_row() {
    let conn = fresh();
    seed_customers(&conn);
    store(&conn).delete_customer("cust-1").unwrap();
    let c = store(&conn).get_customer("cust-1").unwrap();
    assert!(c.is_none());
}

#[test]
fn delete_customer_not_found() {
    let conn = fresh();
    let err = store(&conn).delete_customer("nope").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}
/// Wave 3 erasure: a transacted customer cannot be hard-deleted (the FK
/// guard CUST-11/COR-23 pinned), so the delete door anonymises the row in
/// place instead of refusing — PII scrubbed, id and ledger preserved.
#[test]
fn delete_customer_with_sales_erases_in_place_and_preserves_the_ledger() {
    let conn = fresh();
    seed_customers(&conn);
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id,
                          created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('s-1', 2500, 'USD', 1, 'completed', 'cust-1',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 2500, 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE customers SET total_spent_minor = 2500, credit_limit_minor = 9000
         WHERE id = 'cust-1'",
        [],
    )
    .unwrap();

    let outcome = store(&conn).delete_customer("cust-1").unwrap();
    assert_eq!(outcome, CustomerDeletion::Erased);

    // The tombstone still resolves by id (sales history keeps its row),
    // but every identity field is gone from the COLUMN, not just the API.
    let tombstone = store(&conn).get_customer("cust-1").unwrap().unwrap();
    assert_eq!(tombstone.name, "Erased customer");
    assert!(tombstone.email.is_none() && tombstone.phone.is_none());
    assert_eq!(tombstone.notes, "");
    assert_eq!(tombstone.total_spent_minor, 2500, "money is preserved");
    let (erased_at, credit_limit): (Option<String>, Option<i64>) = conn
        .query_row(
            "SELECT erased_at, credit_limit_minor FROM customers WHERE id = 'cust-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(erased_at.is_some(), "the tombstone stamp is written");
    assert!(
        credit_limit.is_none(),
        "the credit line does not survive erasure"
    );

    // The sale is untouched: same total, same customer link.
    let (total, customer_id): (i64, Option<String>) = conn
        .query_row(
            "SELECT total_minor, customer_id FROM sales WHERE id = 's-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(total, 2500);
    assert_eq!(customer_id.as_deref(), Some("cust-1"));

    // Erased rows leave the live surfaces: list and search no longer
    // offer the person, by the old name or the tombstone label.
    let listed = store(&conn).list_customers().unwrap();
    assert!(listed.iter().all(|c| c.id != "cust-1"));
    let (found, _) = store(&conn).search_customers("Alice", 10, 0).unwrap();
    assert_eq!(found, Vec::new());
    let (found, _) = store(&conn).search_customers("Erased", 10, 0).unwrap();
    assert_eq!(found, Vec::new());

    // Idempotent: deleting again is a no-op success, not an error.
    let again = store(&conn).delete_customer("cust-1").unwrap();
    assert_eq!(again, CustomerDeletion::AlreadyErased);
}

/// The loyalty referrer takes the same erasure path, and the points
/// balance is forfeited (owner ruling 2026-12-26): points are personal
/// data tied to the identity, so they do not survive on a nameless row.
/// Lifetime points and total spent — aggregate accounting — stay.
#[test]
fn delete_customer_with_a_loyalty_account_erases_and_forfeits_points() {
    let conn = fresh();
    seed_customers(&conn);
    let account = store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();
    conn.execute(
        "UPDATE loyalty_accounts SET points = 40, lifetime_points = 90 WHERE id = ?1",
        [&account.id],
    )
    .unwrap();
    conn.execute(
        "UPDATE customers SET loyalty_points = 40, total_spent_minor = 12345 WHERE id = 'cust-1'",
        [],
    )
    .unwrap();

    let outcome = store(&conn).delete_customer("cust-1").unwrap();
    assert_eq!(outcome, CustomerDeletion::Erased);
    let (points, lifetime): (i64, i64) = conn
        .query_row(
            "SELECT points, lifetime_points FROM loyalty_accounts WHERE customer_id = 'cust-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(points, 0, "points balance is forfeited on erasure");
    assert_eq!(lifetime, 90, "lifetime aggregate is accounting, kept");
    let tombstone = store(&conn).get_customer("cust-1").unwrap().unwrap();
    assert_eq!(tombstone.loyalty_points, 0, "projection zeroed too");
    assert_eq!(tombstone.total_spent_minor, 12345, "total spent kept");
}

/// Erasure scrubs the held-cart name copy in the same transaction:
/// `held_carts.customer_name` is free text with no customer FK, so the
/// scrub matches the name being erased. Other customers' carts and
/// the cart money are untouched.
#[test]
fn erase_customer_scrubs_held_cart_customer_name() {
    let conn = fresh();
    seed_customers(&conn);
    conn.execute_batch(
        "INSERT INTO held_carts (id, label, cart_data, item_count, total_minor, currency, bill_type, customer_name)
         VALUES ('h-1', 'Table 4', '{}', 1, 500, 'USD', 'open_bill', 'Alice'),
                ('h-2', 'Table 5', '{}', 1, 700, 'USD', 'open_bill', 'Bob');",
    )
    .unwrap();

    store(&conn).erase_customer("cust-1").unwrap();

    let scrubbed: Option<String> = conn
        .query_row(
            "SELECT customer_name FROM held_carts WHERE id = 'h-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(scrubbed, None, "erased name leaves held carts");
    let (kept, total): (Option<String>, i64) = conn
        .query_row(
            "SELECT customer_name, total_minor FROM held_carts WHERE id = 'h-2'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kept.as_deref(), Some("Bob"));
    assert_eq!(total, 700);
}

/// Owner ruling 2026-12-26: an erased tombstone whose ledger
/// references have vanished is hard-deletable through the same door;
/// while references remain the repeat stays an idempotent no-op.
#[test]
fn erased_tombstone_hard_deletes_once_references_vanish() {
    let conn = fresh();
    seed_customers(&conn);
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id,
                          created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('s-1', 2500, 'USD', 1, 'completed', 'cust-1',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 2500, 0)",
        [],
    )
    .unwrap();
    assert_eq!(
        store(&conn).delete_customer("cust-1").unwrap(),
        CustomerDeletion::Erased
    );
    assert!(
        store(&conn).customer_erasure_required("cust-1").unwrap(),
        "referenced tombstone still requires the owner erasure door"
    );
    assert_eq!(
        store(&conn).delete_customer("cust-1").unwrap(),
        CustomerDeletion::AlreadyErased
    );

    conn.execute("DELETE FROM sales WHERE id = 's-1'", [])
        .unwrap();
    assert!(
        !store(&conn).customer_erasure_required("cust-1").unwrap(),
        "no references: plain delete, no owner gate"
    );
    assert_eq!(
        store(&conn).delete_customer("cust-1").unwrap(),
        CustomerDeletion::Deleted
    );
    assert!(store(&conn).get_customer("cust-1").unwrap().is_none());
}

/// Direct erasure scrubs the receivable free-text notes (the one PII
/// copy outside the customer row) while preserving every money field,
/// and enqueues exactly one `customer.erased` tombstone for sync —
/// carrying the id, never the identity it just scrubbed.
#[test]
fn erase_customer_scrubs_receivable_notes_and_enqueues_one_tombstone() {
    let conn = fresh();
    seed_customers(&conn);
    conn.execute_batch(
        "INSERT INTO receivables (id, tenant_id, customer_id, amount_minor, paid_minor,
                                  currency, status, note, created_at, updated_at)
         VALUES ('r-1', 'default', 'cust-1', 5000, 1000, 'USD', 'partial',
                 'Alice pays Fridays, call +1-555-0101',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor,
                                          currency, paid_at, note)
         VALUES ('rp-1', 'default', 'r-1', 1000, 'USD',
                 '2025-01-02T00:00:00.000Z', 'cash from Alice');",
    )
    .unwrap();

    let outcome = store(&conn).erase_customer("cust-1").unwrap();
    assert_eq!(outcome, CustomerErasure::Erased);
    // Idempotent, and the second call enqueues nothing new.
    let again = store(&conn).erase_customer("cust-1").unwrap();
    assert_eq!(again, CustomerErasure::AlreadyErased);

    let (note, amount, paid): (String, i64, i64) = conn
        .query_row(
            "SELECT note, amount_minor, paid_minor FROM receivables WHERE id = 'r-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(note, "");
    assert_eq!(
        (amount, paid),
        (5000, 1000),
        "receivable money is preserved"
    );
    let payment_note: String = conn
        .query_row(
            "SELECT note FROM receivable_payments WHERE id = 'rp-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(payment_note, "");

    let payloads: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT payload FROM offline_queue WHERE action = 'customer.erased'")
            .unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    assert_eq!(payloads.len(), 1, "exactly one tombstone is enqueued");
    assert!(payloads[0].contains("cust-1"));
    assert!(
        !payloads[0].contains("Alice") && !payloads[0].contains("alice@example.com"),
        "the tombstone must not carry the identity it erases: {}",
        payloads[0]
    );
}

#[test]
fn erase_customer_not_found() {
    let conn = fresh();
    let err = store(&conn).erase_customer("nope").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

/// An erased tombstone must not be editable back into a person.
#[test]
fn update_customer_refuses_an_erased_row() {
    let conn = fresh();
    seed_customers(&conn);
    store(&conn).erase_customer("cust-1").unwrap();
    let err = store(&conn)
        .update_customer(
            "cust-1",
            "Alice Again",
            Some("alice@example.com"),
            None,
            None,
        )
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "customer_id"),
        "editing an erased customer is a typed refusal: {err:?}"
    );
    let tombstone = store(&conn).get_customer("cust-1").unwrap().unwrap();
    assert_eq!(tombstone.name, "Erased customer");
}

// ── Additional edge cases ─────────────────────────────────────

#[test]
fn list_customers_ordered_by_name() {
    let conn = fresh();
    // Seed out of alphabetical order.
    conn.execute_batch(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES
            ('c-z', 'Zara',  '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('c-a', 'Alpha', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('c-m', 'Mike',  '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let customers = store(&conn).list_customers().unwrap();
    assert_eq!(customers.len(), 3);
    assert_eq!(customers[0].name, "Alpha");
    assert_eq!(customers[1].name, "Mike");
    assert_eq!(customers[2].name, "Zara");
}

#[test]
fn update_customer_clear_email_and_phone() {
    let conn = fresh();
    seed_customers(&conn);
    // cust-1 had email and phone; update to clear them.
    let updated = store(&conn)
        .update_customer("cust-1", "Alice", None, None, Some("Cleared fields"))
        .unwrap();
    assert_eq!(updated.name, "Alice");
    assert!(updated.email.is_none(), "email should be cleared");
    assert!(updated.phone.is_none(), "phone should be cleared");
    assert_eq!(updated.notes, "Cleared fields");
}

#[test]
fn create_customer_invalid_email_saved_as_none() {
    let conn = fresh();
    let c = store(&conn)
        .create_customer("Test", Some("not-an-email"), None, None)
        .unwrap();
    // Email::new("not-an-email") returns Err, so and_then returns None.
    assert!(c.email.is_none());
    assert_eq!(c.name, "Test");
}

// ── Search (CUST-06) ───────────────────────────────────────────

#[test]
fn search_customers_matches_name_email_and_phone() {
    let conn = fresh();
    seed_customers(&conn);

    let (by_name, total) = store(&conn).search_customers("Alice", 100, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(by_name[0].id, "cust-1");

    let (by_email, _) = store(&conn)
        .search_customers("carol@example.com", 100, 0)
        .unwrap();
    assert_eq!(by_email.len(), 1);
    assert_eq!(by_email[0].id, "cust-3");

    let (by_phone, _) = store(&conn).search_customers("555-0102", 100, 0).unwrap();
    assert_eq!(by_phone.len(), 1);
    assert_eq!(by_phone[0].id, "cust-2");
}

#[test]
fn search_customers_is_bounded_and_paginated() {
    let conn = fresh();
    for i in 0..5 {
        conn.execute(
            "INSERT INTO customers (id, name, created_at, updated_at)
             VALUES (?1, ?2, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![format!("c-{i}"), format!("Person {i}")],
        )
        .unwrap();
    }

    let (page1, total) = store(&conn).search_customers("Person", 2, 0).unwrap();
    assert_eq!(total, 5);
    assert_eq!(page1.len(), 2);

    let (page3, _) = store(&conn).search_customers("Person", 2, 4).unwrap();
    assert_eq!(page3.len(), 1);

    let (oversized, _) = store(&conn).search_customers("Person", 10_000, 0).unwrap();
    assert!(oversized.len() <= 100, "limit must be clamped to 100");
}

#[test]
fn search_customers_literal_wildcards_are_escaped() {
    let conn = fresh();
    seed_customers(&conn);
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at)
         VALUES ('c-pct', '100%', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    // Escaped: a bare % matches only rows with a literal %, never all.
    let (items, total) = store(&conn).search_customers("%", 100, 0).unwrap();
    assert_eq!(total, 1, "a bare % must not broaden to every row");
    assert_eq!(items[0].id, "c-pct");

    // Same for the single-char wildcard _: no customer name contains a
    // literal underscore, so an escaped _ matches nothing (it must not
    // broaden to match every row).
    let (items, total) = store(&conn).search_customers("_", 100, 0).unwrap();
    assert_eq!(total, 0, "a bare _ must not broaden to every row");
    assert_eq!(items, []);

    let (items, _) = store(&conn).search_customers("100%", 100, 0).unwrap();
    assert_eq!(items.len(), 1);
}

#[test]
fn search_customers_empty_query_returns_all_bounded() {
    let conn = fresh();
    seed_customers(&conn);
    let (items, total) = store(&conn).search_customers("", 100, 0).unwrap();
    assert_eq!(total, 3);
    assert_eq!(items.len(), 3);
}

#[test]
fn search_customers_no_match_returns_empty() {
    let conn = fresh();
    seed_customers(&conn);
    let (items, total) = store(&conn)
        .search_customers("zzz-no-such", 100, 0)
        .unwrap();
    assert_eq!(items, []);
    assert_eq!(total, 0);
}

// ── Phase 5 P5.3: the crm-surface seam ───────────────────────────────

/// The seam is the single writer of `total_spent_minor`: an accrual adds to
/// the column (it does not overwrite), so two sales accumulate.
#[test]
fn accrue_lifetime_spend_accumulates_not_overwrites() {
    let conn = fresh();
    seed_customers(&conn);
    Store::accrue_lifetime_spend_in_tx(&conn, "cust-1", 1500).unwrap();
    Store::accrue_lifetime_spend_in_tx(&conn, "cust-1", 250).unwrap();
    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spent, 1750);
}

/// A missing customer touches zero rows (the caller logs it non-fatal); it
/// does not error, so the completion door never rolls back on it.
#[test]
fn accrue_lifetime_spend_missing_customer_is_zero_rows() {
    let conn = fresh();
    let rows = Store::accrue_lifetime_spend_in_tx(&conn, "nobody", 100).unwrap();
    assert_eq!(rows, 0);
}

/// The reversal mirrors the accrual and clamps at zero: refunding more than
/// was ever spent cannot drive lifetime spend negative.
#[test]
fn reverse_lifetime_spend_clamps_at_zero() {
    let conn = fresh();
    seed_customers(&conn);
    Store::accrue_lifetime_spend_in_tx(&conn, "cust-1", 1000).unwrap();
    Store::reverse_lifetime_spend_in_tx(&conn, "cust-1", 4000, "2025-02-01T00:00:00.000Z").unwrap();
    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spent, 0, "refund must clamp, never go negative");
}

/// The loyalty-points projection copies the ledger balance onto the customer
/// row, keyed by customer id.
#[test]
fn project_loyalty_points_copies_the_ledger_balance() {
    let conn = fresh();
    seed_customers(&conn);
    conn.execute_batch(
        "INSERT INTO loyalty_accounts (id, customer_id, tier_id, points, lifetime_points, created_at, updated_at)
         VALUES ('acct-1', 'cust-1', 'tier-bronze', 42, 42, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    )
    .unwrap();
    Store::project_loyalty_points_in_tx(&conn, "cust-1").unwrap();
    let points: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(points, 42);
}

/// The account-keyed projection shape resolves the customer through the
/// account row (the refund-reversal path has only the account id).
#[test]
fn project_loyalty_points_for_account_resolves_customer() {
    let conn = fresh();
    seed_customers(&conn);
    conn.execute_batch(
        "INSERT INTO loyalty_accounts (id, customer_id, tier_id, points, lifetime_points, created_at, updated_at)
         VALUES ('acct-2', 'cust-2', 'tier-bronze', 7, 7, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    )
    .unwrap();
    Store::project_loyalty_points_for_account_in_tx(&conn, "acct-2").unwrap();
    let points: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(points, 7);
}

// ── Phase 5 P5.3: the seam is governed ───────────────────────────────

/// The seam functions are core's only writers of `customers`, and `customers`
/// is owned by the `crm` module. If the ownership map ever re-homes the table,
/// this fails and names it, rather than letting the seam write a table no
/// module claims.
#[test]
fn the_customer_seam_writes_a_table_crm_owns() {
    assert_eq!(
        crate::db::ownership::owner_of("customers"),
        Some("crm"),
        "the P5.3 seam writes `customers`; its owner is the crm module"
    );
}

/// The four read doors (`get_customer`, `list_customers`, `list_customers_for_store`,
/// `search_customers`) now share one row mapper and one column list. This pins that the
/// SAME row comes back through all four: the dedupe must not have dropped a column, and a
/// column added to only one door would show up here as a disagreement.
#[test]
fn every_customer_read_door_projects_the_same_fields() {
    let conn = crate::migrations::fresh_db();
    let s = crate::db::Store::new(&conn);
    let created = s
        .create_customer(
            "Dewi Lestari",
            Some("dewi@example.com"),
            Some("+62 812 3456 7890"),
            Some("prefers WhatsApp"),
        )
        .unwrap();

    let by_id = s.get_customer(&created.id).unwrap().expect("row exists");
    let listed = s
        .list_customers()
        .unwrap()
        .into_iter()
        .find(|c| c.id == created.id)
        .expect("row in the full list");
    let scoped = s
        .list_customers_for_store("store-1")
        .unwrap()
        .into_iter()
        .find(|c| c.id == created.id)
        .expect("row visible to the store");
    let (hits, total) = s.search_customers("Dewi", 10, 0).unwrap();
    let searched = hits
        .into_iter()
        .find(|c| c.id == created.id)
        .expect("row in the search page");

    assert_eq!(total, 1);
    for (door, got) in [
        ("get_customer", by_id),
        ("list_customers", listed),
        ("list_customers_for_store", scoped),
        ("search_customers", searched),
    ] {
        assert_eq!(got.id, created.id, "{door}: id");
        assert_eq!(got.name, "Dewi Lestari", "{door}: name");
        assert_eq!(
            got.email.as_ref().map(Email::as_str),
            Some("dewi@example.com"),
            "{door}: email"
        );
        assert_eq!(
            got.phone.as_ref().map(Phone::as_str),
            Some("+62 812 3456 7890"),
            "{door}: phone"
        );
        assert_eq!(got.notes, "prefers WhatsApp", "{door}: notes");
        assert_eq!(got.currency, created.currency, "{door}: currency");
        assert_eq!(got.created_at, created.created_at, "{door}: created_at");
    }
}

// ── CLI-CUSTOMER-CURRENCY-DEFAULT-01 ──────────────────────────────

/// A customer's `currency` labels `total_spent_minor`, and the store's
/// base currency is `currency.default`. `create_customer` hardcoded `"USD"`
/// in both the INSERT omission and the returned struct, so in an IDR store
/// (or any store that changed its default) every new customer's lifetime
/// spend was labelled USD: `customer get` printed `Spent: 12345 IDR`-style
/// value as `USD`, and a KWD store showed a 1000x-wrong exponent.
#[test]
fn create_customer_uses_the_store_default_currency_not_a_hardcoded_usd() {
    let conn = fresh();
    crate::Settings::set_default_currency(&conn, "IDR").unwrap();
    let s = store(&conn);
    let c = s.create_customer("Dewi", None, None, None).unwrap();
    assert_eq!(
        c.currency, "IDR",
        "the returned customer must carry the store's default currency"
    );
    let stored: String = conn
        .query_row(
            "SELECT currency FROM customers WHERE id = ?1",
            [&c.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored, "IDR",
        "the stored column must agree with the returned struct"
    );
}

#[test]
fn create_customer_falls_back_to_usd_when_no_default_currency_is_configured() {
    let conn = fresh();
    let s = store(&conn);
    let c = s.create_customer("Dewi", None, None, None).unwrap();
    assert_eq!(c.currency, "USD");
}

#[test]
fn list_customers_bounded_skips_and_limits() {
    let conn = fresh();
    seed_customers(&conn);
    let page = store(&conn).list_customers_bounded(2, 1).unwrap();
    assert_eq!(
        page.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["Bob", "Carol"]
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
    let s = store(&conn);
    // Corrupt stored value (every writer floors at zero) must project as
    // zero spendable/displayed on every read door, never negative.
    let got = s.get_customer("cust-neg").unwrap().unwrap();
    assert_eq!(got.loyalty_points, 0);
    assert_eq!(got.total_spent_minor, 0);
    let listed = s.list_customers().unwrap();
    assert!(
        listed
            .iter()
            .all(|c| c.loyalty_points >= 0 && c.total_spent_minor >= 0)
    );
    // The projection writer must not copy a corrupt negative account
    // balance into the CRM counter either.
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, tier_id)
         VALUES ('acct-neg', 'cust-neg', -500, -500, NULL)",
        [],
    )
    .unwrap();
    Store::project_loyalty_points_in_tx(&conn, "cust-neg").unwrap();
    let projected: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-neg'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(projected, 0);
    Store::project_loyalty_points_for_account_in_tx(&conn, "acct-neg").unwrap();
    let projected: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-neg'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(projected, 0);
}

// ── Mutation sweep pins (Coding Agent #3, 2026-12-29) ────────────────
// Manual mutants of db/customers.rs that survived the suite above; each
// test kills the named survivor(s) with a behaviour assertion.

/// Tenant isolation: a store sees the global base plus its own tagged
/// rows, never another store's. Kills dropping/weakening the
/// `store_id IS NULL OR store_id = ?1` scope in either direction.
#[test]
fn list_customers_for_store_never_leaks_another_stores_rows() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('store-a', 'A'), ('store-b', 'B');
         INSERT INTO customers (id, name, store_id, created_at, updated_at) VALUES
            ('c-global', 'Global', NULL, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('c-own', 'Own', 'store-a', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('c-other', 'Other', 'store-b', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let visible: Vec<String> = store(&conn)
        .list_customers_for_store("store-a")
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(visible, ["c-global", "c-own"]);
}

/// A receivable alone (no sale, no loyalty account) still forces the
/// erasure door; an unreferenced row does not, and a missing row is a
/// typed NotFound. Kills dropping the receivables EXISTS arm.
#[test]
fn customer_erasure_required_counts_a_receivable_only_reference() {
    let conn = fresh();
    seed_customers(&conn);
    assert!(!store(&conn).customer_erasure_required("cust-2").unwrap());
    conn.execute(
        "INSERT INTO receivables (id, tenant_id, customer_id, amount_minor, paid_minor,
                                  currency, status, note, created_at, updated_at)
         VALUES ('r-9', 'default', 'cust-2', 100, 0, 'USD', 'open', '',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    assert!(
        store(&conn).customer_erasure_required("cust-2").unwrap(),
        "a receivable reference alone requires erasure, not hard delete"
    );
    let err = store(&conn).customer_erasure_required("nope").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

/// Erasure scrub is scoped to the erased customer: another customer's
/// receivable note, payment note, and loyalty balance survive intact.
/// Kills dropping the `customer_id = ?1` scope from any of the three
/// scrub statements.
#[test]
fn erase_customer_leaves_other_customers_ledger_copies_intact() {
    let conn = fresh();
    seed_customers(&conn);
    conn.execute_batch(
        "INSERT INTO receivables (id, tenant_id, customer_id, amount_minor, paid_minor,
                                  currency, status, note, created_at, updated_at)
         VALUES ('r-a', 'default', 'cust-1', 100, 0, 'USD', 'open', 'Alice note',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('r-b', 'default', 'cust-2', 200, 0, 'USD', 'open', 'Bob note',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor,
                                          currency, paid_at, note)
         VALUES ('rp-b', 'default', 'r-b', 50, 'USD',
                 '2025-01-02T00:00:00.000Z', 'cash from Bob');
         INSERT INTO loyalty_accounts (id, customer_id, tier_id, points, lifetime_points, created_at, updated_at)
         VALUES ('acct-b', 'cust-2', 'tier-bronze', 33, 33,
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();

    store(&conn).erase_customer("cust-1").unwrap();

    let bob_note: String = conn
        .query_row("SELECT note FROM receivables WHERE id = 'r-b'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        bob_note, "Bob note",
        "other customer's receivable untouched"
    );
    let bob_payment: String = conn
        .query_row(
            "SELECT note FROM receivable_payments WHERE id = 'rp-b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bob_payment, "cash from Bob");
    let bob_points: i64 = conn
        .query_row(
            "SELECT points FROM loyalty_accounts WHERE id = 'acct-b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bob_points, 33, "other customer's points are not forfeited");
}

/// The first erasure stamp is the tombstone's stamp forever (peers
/// agree on it), and the sync tombstone is enqueued by the FIRST
/// erasure, not a repeat. Kills `erased_at = ?1` overwriting the
/// COALESCE, and inverting the enqueue condition (which still totals
/// one payload after two calls, just enqueued by the wrong one).
#[test]
fn repeat_erasure_keeps_the_original_stamp_and_enqueues_only_once_first() {
    let conn = fresh();
    seed_customers(&conn);
    let outcome = Store::erase_customer_in_tx(&conn, "cust-1", "2026-01-01T00:00:00.000Z").unwrap();
    assert_eq!(outcome, CustomerErasure::Erased);
    let outcome = Store::erase_customer_in_tx(&conn, "cust-1", "2026-06-01T00:00:00.000Z").unwrap();
    assert_eq!(outcome, CustomerErasure::AlreadyErased);
    let stamp: Option<String> = conn
        .query_row(
            "SELECT erased_at FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stamp.as_deref(), Some("2026-01-01T00:00:00.000Z"));

    let conn = fresh();
    seed_customers(&conn);
    store(&conn).erase_customer("cust-1").unwrap();
    let queued = |conn: &Connection| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE action = 'customer.erased'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(queued(&conn), 1, "first erasure enqueues the tombstone");
    store(&conn).erase_customer("cust-1").unwrap();
    assert_eq!(queued(&conn), 1, "repeat erasure enqueues nothing new");
}

/// Search page bounds are exact: limit 0 still returns one row (clamp
/// floor 1), and an oversized limit returns at most 100 rows while the
/// total reports every match. Kills widening either clamp bound.
#[test]
fn search_customers_clamp_bounds_are_exact() {
    let conn = fresh();
    for i in 0..105 {
        conn.execute(
            "INSERT INTO customers (id, name, created_at, updated_at)
             VALUES (?1, ?2, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![format!("c-{i:03}"), format!("Person {i:03}")],
        )
        .unwrap();
    }
    let (page, total) = store(&conn).search_customers("Person", 0, 0).unwrap();
    assert_eq!(total, 105);
    assert_eq!(page.len(), 1, "limit 0 clamps up to 1, never an empty page");
    let (page, total) = store(&conn).search_customers("Person", 10_000, 0).unwrap();
    assert_eq!(total, 105);
    assert_eq!(page.len(), 100, "limit clamps down to exactly 100");
}

/// The 255-character name bound is exact on both write doors: 255 is
/// accepted, 256 refused. Kills `> 255` drifting to `> 256`.
#[test]
fn customer_name_length_bound_is_exactly_255_on_create_and_update() {
    let conn = fresh();
    let ok_name = "a".repeat(255);
    let created = store(&conn)
        .create_customer(&ok_name, None, None, None)
        .unwrap();
    let too_long = "a".repeat(256);
    let err = store(&conn)
        .create_customer(&too_long, None, None, None)
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "name"),
        "256-char create refused: {err:?}"
    );
    store(&conn)
        .update_customer(&created.id, &ok_name, None, None, None)
        .unwrap();
    let err = store(&conn)
        .update_customer(&created.id, &too_long, None, None, None)
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "name"),
        "256-char update refused: {err:?}"
    );
}

/// A partial reversal subtracts exactly the refunded amount (the clamp
/// test alone cannot see an off-by-one), and stamps the caller's time.
#[test]
fn reverse_lifetime_spend_subtracts_exactly_the_refunded_amount() {
    let conn = fresh();
    seed_customers(&conn);
    Store::accrue_lifetime_spend_in_tx(&conn, "cust-1", 1000).unwrap();
    let rows =
        Store::reverse_lifetime_spend_in_tx(&conn, "cust-1", 375, "2025-02-01T00:00:00.000Z")
            .unwrap();
    assert_eq!(rows, 1);
    let (spent, updated): (i64, String) = conn
        .query_row(
            "SELECT total_spent_minor, updated_at FROM customers WHERE id = 'cust-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(spent, 625);
    assert_eq!(updated, "2025-02-01T00:00:00.000Z");
}

/// A garbage stored default currency falls back to USD rather than
/// labelling the customer's lifetime spend with an unparseable code.
/// Kills changing the parse-failure fallback.
#[test]
fn create_customer_falls_back_to_usd_when_stored_default_currency_is_garbage() {
    let conn = fresh();
    // Seed the garbage row directly: the typed setter now refuses
    // malformed codes, so only a legacy/hand-edited row can hold one.
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('currency.default', 'not-a-currency') \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )
    .unwrap();
    let c = store(&conn)
        .create_customer("Dewi", None, None, None)
        .unwrap();
    assert_eq!(c.currency, "USD");
}

/// The points projection must never write a balance onto an erased
/// tombstone, even if the ledger account somehow holds points again
/// (a raw writer, a sync replay): erasure forfeited the balance, and the
/// projection is the read surface that would resurrect it. Both
/// projection shapes skip the tombstone and report zero rows.
#[test]
fn project_loyalty_points_skips_an_erased_customer() {
    let conn = fresh();
    seed_customers(&conn);
    conn.execute_batch(
        "INSERT INTO loyalty_accounts (id, customer_id, tier_id, points, lifetime_points, created_at, updated_at)
         VALUES ('acct-1', 'cust-1', 'tier-bronze', 42, 42, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    store(&conn).erase_customer("cust-1").unwrap();
    // Simulate a writer outside the erasure door refilling the account.
    conn.execute(
        "UPDATE loyalty_accounts SET points = 42 WHERE customer_id = 'cust-1'",
        [],
    )
    .unwrap();

    assert_eq!(
        Store::project_loyalty_points_in_tx(&conn, "cust-1").unwrap(),
        0,
        "customer-keyed projection touched the tombstone"
    );
    assert_eq!(
        Store::project_loyalty_points_for_account_in_tx(&conn, "acct-1").unwrap(),
        0,
        "account-keyed projection touched the tombstone"
    );
    let points: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(points, 0, "tombstone projection resurrected the balance");
}

/// Lifetime spend is ledger, kept through erasure (owner ruling
/// 2026-12-26): a sale finalized after erasure still accrues and a
/// refund of a pre-erasure sale still reverses, so `total_spent_minor`
/// keeps reconciling with the sales rows that reference the tombstone.
/// Only the person and the points balance are gone.
#[test]
fn lifetime_spend_still_accrues_and_reverses_for_an_erased_customer() {
    let conn = fresh();
    seed_customers(&conn);
    Store::accrue_lifetime_spend_in_tx(&conn, "cust-1", 1000).unwrap();
    store(&conn).erase_customer("cust-1").unwrap();

    assert_eq!(
        Store::accrue_lifetime_spend_in_tx(&conn, "cust-1", 500).unwrap(),
        1,
        "late-finalized sale no longer accrues to the ledger row"
    );
    assert_eq!(
        Store::reverse_lifetime_spend_in_tx(&conn, "cust-1", 300, "2025-02-01T00:00:00.000Z")
            .unwrap(),
        1,
        "refund no longer reverses against the ledger row"
    );
    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spent, 1200);
}
