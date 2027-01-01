use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed_customer(conn: &Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT INTO customers (id, name) VALUES (?1, ?2)",
        rusqlite::params![id, name],
    )
    .unwrap();
}

#[test]
fn get_account_delegates_to_repository() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points) VALUES ('a-1', 'cust-1', 300, 1500)",
        [],
    )
    .unwrap();
    let acct = LoyaltyService::get_account_by_customer(&conn, "cust-1")
        .unwrap()
        .unwrap();
    assert_eq!(acct.points, 300);
}

#[test]
fn get_account_missing_returns_none() {
    let conn = fresh();
    assert!(
        LoyaltyService::get_account_by_customer(&conn, "nobody")
            .unwrap()
            .is_none()
    );
}

#[test]
fn get_gift_card_delegates_to_repository() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-1', '1111', 25000, 25000, 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();
    let card = LoyaltyService::get_gift_card(&conn, "1111")
        .unwrap()
        .unwrap();
    assert_eq!(card.card_number, "1111");
}

#[test]
fn get_gift_card_missing_returns_none() {
    let conn = fresh();
    assert!(
        LoyaltyService::get_gift_card(&conn, "0000")
            .unwrap()
            .is_none()
    );
}

// ── Mutation pins: the facade must not widen or swallow ──
//
// A mutation sweep found survivors in this facade: trimming the
// presented identity before delegating, and swallowing a repository
// error into Ok(None), both passed every existing test. The first
// would resolve a bearer card number the issuer never issued; the
// second would present a real (but unreadable) balance as absent.

#[test]
fn service_lookup_is_by_exact_identity() {
    let conn = fresh();
    seed_customer(&conn, "cust-svc", "Service");
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points) VALUES ('a-svc', 'cust-svc', 300, 1500)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-svc', 'GC-SVC', 25000, 25000, 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();
    assert!(
        LoyaltyService::get_account_by_customer(&conn, " cust-svc ")
            .unwrap()
            .is_none()
    );
    assert!(
        LoyaltyService::get_gift_card(&conn, " GC-SVC ")
            .unwrap()
            .is_none()
    );
    // Case is part of the identity at this facade too: a facade that
    // folded case before delegating (lowercasing the customer id or
    // uppercasing the card number) would resolve these never-issued
    // variants to the stored rows' balances, while every padded probe
    // above stayed unresolved. The repository pins case-exactness at
    // its own door; the facade must not widen it.
    assert!(
        LoyaltyService::get_account_by_customer(&conn, "CUST-SVC")
            .unwrap()
            .is_none(),
        "case-variant customer id must not resolve through the facade"
    );
    assert!(
        LoyaltyService::get_gift_card(&conn, "gc-svc")
            .unwrap()
            .is_none(),
        "case-variant card number must not resolve through the facade"
    );
}

#[test]
fn service_propagates_repository_errors() {
    let conn = fresh();
    seed_customer(&conn, "cust-svc-corrupt", "Corrupt");
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points) VALUES ('a-svc-corrupt', 'cust-svc-corrupt', 'not-a-number', 10)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-svc-corrupt', 'GC-SVC-CORRUPT', 1000, 'not-a-number', 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();
    assert!(matches!(
        LoyaltyService::get_account_by_customer(&conn, "cust-svc-corrupt"),
        Err(crate::error::LoyaltyError::Db(_))
    ));
    assert!(matches!(
        LoyaltyService::get_gift_card(&conn, "GC-SVC-CORRUPT"),
        Err(crate::error::LoyaltyError::Db(_))
    ));
}
