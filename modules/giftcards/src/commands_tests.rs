//! Unit tests for the gift-card command bodies.
//!
//! The bodies moved from `kasirmu_bridge::gift_cards` (PR 189
//! bridge-size repair); the bridge keeps the door tests (session and
//! permission pins). These pin the module half over a fully migrated
//! store DB: issue/balance/list/get, top-up, freeze/unfreeze, and
//! the standalone redeem refusal (ADR-82) as a core failure.

use super::*;
use kasirmu_core::migrations;

fn temp_conn() -> rusqlite::Connection {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    // Issuance records `created_by` against the users table (FK).
    conn.execute_batch(
        "INSERT OR IGNORE INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-owner', 'Owner', 'Owner role', '[\"*\"]',
         '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT OR IGNORE INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at)
         VALUES ('staff-1', 'staff-1', 'hash', 'staff-1', 'role-owner',
         '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .expect("seed issuer user");
    conn
}

fn issue(conn: &Connection) -> GiftCardWithTransactions {
    run_issue_gift_card(
        conn,
        IssueGiftCardInput {
            card_number: "GC-MODULE-1".into(),
            initial_amount_minor: 5000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        },
    )
    .unwrap()
}

#[test]
fn issue_balance_list_and_get_round_trip() {
    let conn = temp_conn();
    assert!(
        run_list_gift_cards(&conn, GiftCardFilter::default())
            .unwrap()
            .is_empty()
    );
    assert!(run_get_gift_card(&conn, "ghost").unwrap().is_none());
    assert!(run_get_gift_card_balance(&conn, "ghost").unwrap().is_none());

    let card = issue(&conn);
    let balance = run_get_gift_card_balance(&conn, "GC-MODULE-1")
        .unwrap()
        .unwrap();
    assert_eq!(balance.balance_minor, 5000);
    assert_eq!(balance.currency, "IDR");
    assert_eq!(balance.status, "active");
    assert_eq!(
        run_list_gift_cards(&conn, GiftCardFilter::default())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        run_get_gift_card(&conn, &card.card.id)
            .unwrap()
            .unwrap()
            .card
            .card_number,
        "GC-MODULE-1"
    );
}

#[test]
fn top_up_freeze_and_unfreeze() {
    let conn = temp_conn();
    issue(&conn);
    let topped = run_top_up_gift_card(&conn, "GC-MODULE-1", 1000, "IDR").unwrap();
    assert_eq!(topped.card.current_balance_minor, 6000);

    let frozen = run_freeze_gift_card(&conn, "GC-MODULE-1").unwrap();
    assert_eq!(frozen.status, "frozen");
    let unfrozen = run_unfreeze_gift_card(&conn, "GC-MODULE-1").unwrap();
    assert_eq!(unfrozen.status, "active");
}

#[test]
fn standalone_redeem_refuses_as_typed_core_failure() {
    let conn = temp_conn();
    issue(&conn);
    // ADR-82: the standalone lane refuses unconditionally today; the
    // refusal must stay a core failure for the bridge rebuild.
    let err =
        run_redeem_gift_card(&conn, "GC-MODULE-1", 1000, "IDR", "sale-1", "staff-1").unwrap_err();
    assert!(!err.to_string().is_empty(), "{err:?}");
    // And the balance is untouched by the refused redeem.
    assert_eq!(
        run_get_gift_card_balance(&conn, "GC-MODULE-1")
            .unwrap()
            .unwrap()
            .balance_minor,
        5000
    );
}
