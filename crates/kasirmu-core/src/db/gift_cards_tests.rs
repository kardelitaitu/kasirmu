use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_user(conn: &Connection, id: &str) {
    // The actual users schema (from 021_shifts.sql et al) uses
    // `username, pin_hash, display_name, role_id` rather than the
    // `name, pin, role` columns a casual reader might guess from
    // the crate's domain types. Seed the FK target role first.
    conn.execute(
        "INSERT OR IGNORE INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-owner', 'Owner', 'Owner role', '[\"*\"]',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id,
                            created_at, updated_at)
         VALUES (?1, ?2, 'hash', ?3, 'role-owner',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id, id, id],
    )
    .unwrap();
}

fn balance_of(conn: &Connection, card_number: &str) -> i64 {
    conn.query_row(
        "SELECT current_balance_minor FROM gift_cards WHERE card_number = ?1",
        params![card_number],
        |r| r.get(0),
    )
    .unwrap()
}

fn redeem_rows(conn: &Connection, sale_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM gift_card_transactions
         WHERE sale_id = ?1 AND txn_type = 'redeem'",
        params![sale_id],
        |r| r.get(0),
    )
    .unwrap()
}

fn payment_rows(conn: &Connection, sale_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM payments WHERE sale_id = ?1",
        params![sale_id],
        |r| r.get(0),
    )
    .unwrap()
}

/// Seed an OPEN sale (ADR-82 D2/D3): `pending`, with parts that reconcile with
/// its total and no line rows, so the amount due is the stored total.
fn seed_open_sale(conn: &Connection, id: &str, total_minor: i64, currency: &str) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at,
                            updated_at, subtotal_minor, tax_total_minor)
         VALUES (?1, ?2, ?3, 0, 'pending', '2025-01-01T00:00:00.000Z',
                 '2025-01-01T00:00:00.000Z', ?2, 0)",
        params![id, total_minor, currency],
    )
    .unwrap();
}

/// Run the in-transaction engine on its own transaction and settle it, so a test
/// reads like the old one-line redeem. Committing here is the test's stand-in for
/// the settlement door's commit; the engine itself never commits (ADR-82 D1).
fn redeem_in_tx(
    conn: &Connection,
    card_number_or_id: &str,
    amount_minor: i64,
    sale_id: &str,
) -> Result<RedeemGiftCardResult, CoreError> {
    redeem_in_tx_as(
        conn,
        card_number_or_id,
        amount_minor,
        sale_id,
        None,
        "staff-1",
    )
}

fn redeem_in_tx_as(
    conn: &Connection,
    card_number_or_id: &str,
    amount_minor: i64,
    sale_id: &str,
    currency: Option<&str>,
    actor: &str,
) -> Result<RedeemGiftCardResult, CoreError> {
    let tx = conn.unchecked_transaction().unwrap();
    match Store::redeem_gift_card_in_tx(
        &tx,
        card_number_or_id,
        amount_minor,
        sale_id,
        currency,
        None,
        actor,
    ) {
        Ok(result) => {
            tx.commit().unwrap();
            Ok(result)
        }
        Err(err) => {
            tx.rollback().unwrap();
            Err(err)
        }
    }
}

#[test]
fn issue_gift_card_creates_card_and_transaction() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    let result = store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-1001".into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: Some("Alice".into()),
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    assert_eq!(result.card.card_number, "GC-1001");
    assert_eq!(result.card.current_balance_minor, 50000);
    assert_eq!(result.card.status, "active");
    assert_eq!(result.transactions.len(), 1);
    assert_eq!(result.transactions[0].txn_type, "issue");
}

#[test]
fn top_up_on_an_expired_card_is_refused() {
    // GIFT-CARD-TOPUP-IGNORES-EXPIRY-01: `redeem_gift_card` refuses a card past its
    // expiry, but top-up did not look at `expiry_date` at all — so a top-up took the
    // customer's money onto a card whose own redemption path would never release it.
    let conn = fresh();
    seed_user(&conn, "staff-1");
    let s = store(&conn);
    s.issue_gift_card(IssueGiftCardInput {
        card_number: "GC-EXPIRED".into(),
        initial_amount_minor: 5000,
        currency: "IDR".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: Some("2099-01-01T00:00:00.000Z".into()),
    })
    .unwrap();
    // The issue door refuses a past expiry, so backdate it directly.
    conn.execute(
        "UPDATE gift_cards SET expiry_date = '2020-01-01T00:00:00.000Z' WHERE card_number = 'GC-EXPIRED'",
        [],
    )
    .unwrap();

    let err = s.top_up_gift_card("GC-EXPIRED", 1000, None).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "expiry_date",
                ..
            }
        ),
        "expected a validation refusal, got {err:?}"
    );
    // Nothing was credited.
    let card = s.get_gift_card("GC-EXPIRED").unwrap().unwrap();
    assert_eq!(card.current_balance_minor, 5000);
}

#[test]
fn top_up_on_a_card_that_expires_later_still_works() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    let s = store(&conn);
    s.issue_gift_card(IssueGiftCardInput {
        card_number: "GC-LATER".into(),
        initial_amount_minor: 5000,
        currency: "IDR".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: Some("2099-01-01T00:00:00.000Z".into()),
    })
    .unwrap();

    let topped = s.top_up_gift_card("GC-LATER", 1000, None).unwrap();
    assert_eq!(topped.card.current_balance_minor, 6000);
}

#[test]
fn issue_gift_card_with_zero_amount_fails() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    let err = store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-1002".into(),
            initial_amount_minor: 0,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "initial_amount_minor",
            ..
        }
    ));
}

#[test]
fn get_gift_card_by_card_number() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-2001".into(),
            initial_amount_minor: 100000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    let card = store(&conn).get_gift_card("GC-2001").unwrap().unwrap();
    assert_eq!(card.current_balance_minor, 100000);
}

#[test]
fn get_gift_card_returns_none_for_unknown() {
    let conn = fresh();
    let card = store(&conn).get_gift_card("NONEXISTENT").unwrap();
    assert!(card.is_none());
}

#[test]
fn get_gift_card_balance_returns_tuple() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-3001".into(),
            initial_amount_minor: 75000,
            currency: "IDR".into(),
            issued_to: Some("Bob".into()),
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    let (balance, currency, status) = store(&conn)
        .get_gift_card_balance("GC-3001")
        .unwrap()
        .unwrap();
    assert_eq!(balance, 75000);
    assert_eq!(currency, "IDR");
    assert_eq!(status, "active");
}

#[test]
fn redeem_gift_card_deducts_balance() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-4001".into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    // Seed a sale for FK reference.
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-1', 25000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 25000, 0)",
        [],
    ).unwrap();

    let result = redeem_in_tx(&conn, "GC-4001", 25000, "sale-1").unwrap();
    assert_eq!(result.card.current_balance_minor, 25000);
    assert_eq!(result.transaction.amount_minor, -25000);
    assert_eq!(result.transaction.txn_type, "redeem");
}

#[test]
fn redeem_gift_card_is_idempotent() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-4002".into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-2', 10000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 10000, 0)",
        [],
    ).unwrap();

    let r1 = redeem_in_tx(&conn, "GC-4002", 10000, "sale-2").unwrap();
    let r2 = redeem_in_tx(&conn, "GC-4002", 10000, "sale-2").unwrap();
    assert_eq!(r1.card.current_balance_minor, r2.card.current_balance_minor);
    assert_eq!(r1.transaction.id, r2.transaction.id);
}

#[test]
fn redeem_insufficient_balance_fails() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-5001".into(),
            initial_amount_minor: 5000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-3', 50000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 50000, 0)",
        [],
    ).unwrap();

    let err = redeem_in_tx(&conn, "GC-5001", 10000, "sale-3").unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "current_balance_minor",
            ..
        }
    ));
}

// PA-01: redemption balance must be decremented atomically by the DB and
// the ledger row's `balance_after_minor` must reflect the true
// post-deduction value. Two redeems on different sales must both deduct —
// a stale pre-txn read must never overwrite the balance.
#[test]
fn redeem_atomic_decrement_keeps_ledger_in_sync() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-5002".into(),
            initial_amount_minor: 30000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    for (sale_id, amount, expected_after) in
        [("sale-a1", 10000, 20000i64), ("sale-a2", 15000, 5000i64)]
    {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
             VALUES (?1, 30000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 30000, 0)",
            [sale_id],
        )
        .unwrap();
        let r = redeem_in_tx(&conn, "GC-5002", amount, sale_id).unwrap();
        assert_eq!(
            r.card.current_balance_minor, expected_after,
            "card balance after {sale_id}"
        );
        assert_eq!(
            r.transaction.balance_after_minor, expected_after,
            "ledger balance_after must equal card balance after {sale_id}"
        );
    }

    // Both deductions applied — a lost update would leave 15000 (only one
    // deduction) instead of 5000.
    let balance = store(&conn)
        .get_gift_card_balance("GC-5002")
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(balance, 5000, "both redemptions must have been applied");
}

#[test]
fn top_up_increases_balance() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-6001".into(),
            initial_amount_minor: 10000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    // SQLite's `gift_card_transactions.created_at` is stored at
    // millisecond precision (RFC-3339 ms via `chrono::SecondsFormat::Millis`).
    // When `issue` and `topup` land in the same millisecond, the
    // `ORDER BY created_at DESC` in `get_transactions_for_card` has
    // no deterministic tie-breaker — SQLite picks an arbitrary order
    // for tied rows, which makes the `transactions[0].txn_type ==
    // "topup"` assertion below flake. Sleeping 5ms guarantees a
    // distinct timestamp; the duration matches the existing pattern
    // in `crate::tests::shift_integration`.
    std::thread::sleep(std::time::Duration::from_millis(5));

    let result = store(&conn)
        .top_up_gift_card("GC-6001", 20000, None)
        .unwrap();
    assert_eq!(result.card.current_balance_minor, 30000);
    assert_eq!(result.transactions[0].txn_type, "topup");
}

#[test]
fn freeze_and_unfreeze() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-7001".into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    let frozen = store(&conn).freeze_gift_card("GC-7001").unwrap();
    assert_eq!(frozen.status, "frozen");

    let unfrozen = store(&conn).unfreeze_gift_card("GC-7001").unwrap();
    assert_eq!(unfrozen.status, "active");
}

#[test]
fn list_gift_cards_with_filters() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-L1".into(),
            initial_amount_minor: 10000,
            currency: "IDR".into(),
            issued_to: Some("Alice".into()),
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-L2".into(),
            initial_amount_minor: 20000,
            currency: "IDR".into(),
            issued_to: Some("Bob".into()),
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    let results = store(&conn)
        .list_gift_cards(GiftCardFilter {
            search: Some("Alice".into()),
            ..GiftCardFilter::default()
        })
        .unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].card.card_number, "GC-L1");

    let all = store(&conn)
        .list_gift_cards(GiftCardFilter::default())
        .unwrap();
    assert_eq!(all.len(), 2);
}

#[test]
fn redeem_on_frozen_card_fails() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-8001".into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
    store(&conn).freeze_gift_card("GC-8001").unwrap();

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-8', 10000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 10000, 0)",
        [],
    ).unwrap();

    let err = redeem_in_tx(&conn, "GC-8001", 10000, "sale-8").unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "status",
            ..
        }
    ));
}

// ── Additional edge cases ─────────────────────────────────────

#[test]
fn issue_gift_card_with_empty_card_number_fails() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    let err = store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "  ".into(),
            initial_amount_minor: 10000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "card_number",
            ..
        }
    ));
}

#[test]
fn redeem_gift_card_zero_amount_fails() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-9001".into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-9', 0, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 0, 0)",
        [],
    ).unwrap();

    let err = redeem_in_tx(&conn, "GC-9001", 0, "sale-9").unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "amount_minor",
            ..
        }
    ));
}

#[test]
fn top_up_nonexistent_card_fails() {
    let conn = fresh();
    let err = store(&conn)
        .top_up_gift_card("NONEXISTENT", 10000, None)
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "gift_card",
            ..
        }
    ));
}

#[test]
fn freeze_nonexistent_card_fails() {
    let conn = fresh();
    let err = store(&conn).freeze_gift_card("NO-SUCH-CARD").unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "gift_card",
            ..
        }
    ));
}

#[test]
fn unfreeze_card_not_frozen_fails() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-10001".into(),
            initial_amount_minor: 10000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
    let err = store(&conn).unfreeze_gift_card("GC-10001").unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "status",
            ..
        }
    ));
}

#[test]
fn redeem_exhausts_balance_auto_redeemed() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-11001".into(),
            initial_amount_minor: 5000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-11', 5000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 5000, 0)",
        [],
    ).unwrap();

    let result = redeem_in_tx(&conn, "GC-11001", 5000, "sale-11").unwrap();
    assert_eq!(result.card.current_balance_minor, 0);
    assert_eq!(result.card.status, "redeemed");
}

#[test]
fn notes_format_major_units_via_card_currency() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    // USD (exp 2): raw minor units must render as a decimal, not a raw int.
    let issued = store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-12001".into(),
            initial_amount_minor: 50000,
            currency: "USD".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
    // The bearer card number must not be copied into the new note,
    // in the returned transaction or the stored row.
    assert_eq!(issued.transactions[0].notes, "Issued gift card with 500.00");
    assert!(!issued.transactions[0].notes.contains("GC-12001"));

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-12', 25000, 'USD', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 25000, 0)",
        [],
    ).unwrap();

    let result = redeem_in_tx(&conn, "GC-12001", 25000, "sale-12").unwrap();
    assert_eq!(result.transaction.notes, "Redeemed 250.00 on sale sale-12");

    // The DB-stored row (written inside the transaction) formats the same way.
    let detail = store(&conn)
        .get_gift_card_detail("GC-12001")
        .unwrap()
        .unwrap();
    let redeem = detail
        .transactions
        .iter()
        .find(|t| t.txn_type == "redeem")
        .unwrap();
    assert_eq!(redeem.notes, "Redeemed 250.00 on sale sale-12");

    let topped = store(&conn)
        .top_up_gift_card("GC-12001", 10000, None)
        .unwrap();
    let topup = topped
        .transactions
        .iter()
        .find(|t| t.txn_type == "topup")
        .unwrap();
    assert_eq!(topup.notes, "Top-up of 100.00");
}

#[test]
fn notes_keep_raw_minor_for_idr() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    // IDR (exp 0): the minor unit IS the Rupiah, so the note stays raw.
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-12002".into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-13', 25000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 25000, 0)",
        [],
    ).unwrap();

    let result = redeem_in_tx(&conn, "GC-12002", 25000, "sale-13").unwrap();
    assert_eq!(result.transaction.notes, "Redeemed 25000 on sale sale-13");
}

#[test]
fn notes_render_kwd_three_decimals() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    // KWD (exp 3): 12 fils → 0.012 — the case a naive /100 would get wrong.
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-12003".into(),
            initial_amount_minor: 500,
            currency: "KWD".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-14', 12, 'KWD', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 12, 0)",
        [],
    ).unwrap();

    let result = redeem_in_tx(&conn, "GC-12003", 12, "sale-14").unwrap();
    assert_eq!(result.transaction.notes, "Redeemed 0.012 on sale sale-14");
}

// ── C18 (slice P1.4): freeze/unfreeze are compare-and-sets ──────────────

/// A migrated on-disk database in `dir` — the shape a forced-interleaving
/// race test needs, since a second connection cannot be opened on the
/// `:memory:` database `fresh()` returns.
fn fresh_file(dir: &std::path::Path) -> Connection {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("kasir.db");
    let mut file_conn = Connection::open(&path).unwrap();
    {
        let template = migrations::fresh_db();
        let backup = rusqlite::backup::Backup::new(&template, &mut file_conn).unwrap();
        backup
            .run_to_completion(10, std::time::Duration::from_millis(0), None)
            .unwrap();
    }
    file_conn
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    file_conn
        .pragma_update(None, "busy_timeout", "5000")
        .unwrap();
    file_conn
}

fn seed_card(conn: &Connection, card_number: &str) {
    seed_user(conn, "staff-1");
    store(conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: card_number.into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
}

fn status_and_updated_at(conn: &Connection, card_number: &str) -> (String, String) {
    conn.query_row(
        "SELECT status, updated_at FROM gift_cards WHERE card_number = ?1",
        params![card_number],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

/// The pre-check already refuses a card that is not `active`; this pins the
/// OUTCOME (refused, row untouched) rather than only the error variant, so a
/// future rewrite of the guard cannot regress it into a silent write.
#[test]
fn freeze_gift_card_refuses_an_already_frozen_card() {
    let conn = fresh();
    seed_card(&conn, "GC-C18-01");
    let frozen = store(&conn).freeze_gift_card("GC-C18-01").unwrap();
    assert_eq!(frozen.status, "frozen");
    let before = status_and_updated_at(&conn, "GC-C18-01");

    let err = store(&conn)
        .freeze_gift_card("GC-C18-01")
        .expect_err("freezing an already-frozen card must be refused");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "expected a status Validation, got: {err}"
    );
    assert_eq!(
        status_and_updated_at(&conn, "GC-C18-01"),
        before,
        "a refused freeze must leave the row exactly as it was"
    );
}

#[test]
fn unfreeze_gift_card_refuses_an_active_card() {
    let conn = fresh();
    seed_card(&conn, "GC-C18-02");
    let before = status_and_updated_at(&conn, "GC-C18-02");
    assert_eq!(before.0, "active");

    let err = store(&conn)
        .unfreeze_gift_card("GC-C18-02")
        .expect_err("unfreezing an active card must be refused");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "expected a status Validation, got: {err}"
    );
    assert_eq!(
        status_and_updated_at(&conn, "GC-C18-02"),
        before,
        "a refused unfreeze must leave the row exactly as it was"
    );
}

/// C18 (slice P1.4): the freeze is a compare-and-set, forced rather than
/// hoped for.
///
/// Connection B stages a rival write that moves the card off `active` — an
/// uncommitted `gift_cards` update held under a write lock until B's own
/// timer releases it. A (the freeze, run on the main thread the instant B
/// announces its lock) reads the card while B's write is still invisible, so
/// it starts from `active`; A's write lands only after B commits.
///
/// Without the status predicate, A's unconditional `UPDATE ... WHERE id = ?`
/// overwrites B's `redeemed` with `frozen` and reports success — a lost
/// update on the column that gates redemption of a stored-value row. With the
/// predicate, A's UPDATE matches zero rows, the freeze is refused, and B's
/// status and timestamp survive exactly as B wrote them.
#[test]
fn freeze_gift_card_race_cannot_overwrite_a_competing_transition() {
    // The guard owns the directory and deletes it on drop, so the fixture
    // cannot be left behind by a failed assertion.
    let scratch = kasirmu_test_support::ScratchDir::new("gift-card-freeze-race");
    let dir = scratch.path();
    let db_path = dir.join("kasir.db");
    {
        let conn = fresh_file(dir);
        seed_card(&conn, "GC-C18-R1");
    }

    // B holds the write lock until A's busy handler reports it is BLOCKED on
    // it — no timer (O-T15).
    //
    // The 300 ms sleep this replaces was a bet on wall-clock behaviour: on a
    // stalled host A's read could land after B's commit (which is why this test
    // had no restage loop and simply failed), and the sleep was paid in full
    // whether or not the window had been used. The property is unchanged and
    // still the whole point: A must READ `active` while B's uncommitted
    // `redeemed` is invisible, then lose its compare-and-set once B commits.
    //
    // A cannot signal mid-call, so A's busy handler signals for it: it runs on
    // A's own thread, inside `freeze_gift_card`, after the status read and
    // before the UPDATE. That is the proof A is inside the window, and it
    // replaces the sleep with a fact. The wait is bounded (5 s) so a bug that
    // makes A never block FAILS here rather than hanging.
    static A_IS_WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    A_IS_WAITING.store(false, std::sync::atomic::Ordering::SeqCst);
    // Reported through a `static` mailbox because rusqlite's `busy_handler`
    // takes a function POINTER: a capturing closure cannot be passed.
    static A_WAITING_TX: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>> =
        std::sync::Mutex::new(None);
    fn note_a_is_waiting(_attempts: i32) -> bool {
        if !A_IS_WAITING.swap(true, std::sync::atomic::Ordering::SeqCst)
            && let Some(tx) = A_WAITING_TX.lock().unwrap().as_ref()
        {
            let _ = tx.send(());
        }
        true
    }

    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let (a_waiting_tx, a_waiting_rx) = std::sync::mpsc::channel();
    let rival = {
        let db_path = db_path.clone();
        std::thread::spawn(move || {
            let conn_b = Connection::open(&db_path).unwrap();
            conn_b.pragma_update(None, "busy_timeout", "5000").unwrap();
            let tx = conn_b.unchecked_transaction().unwrap();
            let rows = tx
                .execute(
                    "UPDATE gift_cards SET status='redeemed', updated_at=?1 WHERE card_number=?2",
                    params!["2020-01-01T00:00:00.000Z", "GC-C18-R1"],
                )
                .unwrap();
            assert_eq!(rows, 1, "the rival transition must touch the staged card");
            locked_tx.send(()).unwrap();
            // Commit either when A is demonstrably waiting on the lock, or (the
            // timeout arm) when A has already finished — in which case its
            // outcome is classified below instead of the test hanging.
            let _ = a_waiting_rx.recv_timeout(std::time::Duration::from_secs(5));
            tx.commit().unwrap();
        })
    };
    locked_rx.recv().unwrap();

    let mut conn_a: Connection = Connection::open(&db_path).unwrap();
    conn_a.pragma_update(None, "busy_timeout", "5000").unwrap();
    A_WAITING_TX.lock().unwrap().replace(a_waiting_tx);
    conn_a.busy_handler(Some(note_a_is_waiting)).unwrap();
    let outcome = store(&conn_a).freeze_gift_card("GC-C18-R1");
    rival.join().unwrap();

    assert!(
        A_IS_WAITING.load(std::sync::atomic::Ordering::SeqCst),
        "the losing freeze must have BLOCKED on B's write lock first; \
         it never entered the race window"
    );
    let err = outcome.expect_err("a freeze that lost the race must be refused");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "expected a status Validation for the losing freeze, got: {err}"
    );

    let (status, updated_at) = status_and_updated_at(&conn_a, "GC-C18-R1");
    assert_eq!(status, "redeemed", "the winner's status must survive");
    assert_eq!(
        updated_at, "2020-01-01T00:00:00.000Z",
        "the refused freeze must leave the row untouched"
    );
}

/// C18 (slice P1.4): the same compare-and-set in the other direction.
///
/// B stages an unfreeze-by-another-terminal (`frozen` -> `active`, sentinel
/// timestamp) under its write lock. A reads `frozen` while that write is
/// invisible, then writes after B commits. Without the predicate A's
/// unconditional update reports success and clobbers B's `updated_at`; with
/// it A's UPDATE matches zero rows and the unfreeze is refused.
#[test]
fn unfreeze_gift_card_race_cannot_overwrite_a_competing_transition() {
    // The guard owns the directory and deletes it on drop, so the fixture
    // cannot be left behind by a failed assertion.
    let scratch = kasirmu_test_support::ScratchDir::new("gift-card-unfreeze-race");
    let dir = scratch.path();
    let db_path = dir.join("kasir.db");
    {
        let conn = fresh_file(dir);
        seed_card(&conn, "GC-C18-R2");
        store(&conn).freeze_gift_card("GC-C18-R2").unwrap();
    }

    // Same channel-driven release as the freeze test above (O-T15): B holds the
    // write lock until A's busy handler reports A is BLOCKED on it. The
    // property is unchanged: A reads `frozen`, B's uncommitted `active` is
    // invisible to it, and A's compare-and-set fails once B commits.
    static A_IS_WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    A_IS_WAITING.store(false, std::sync::atomic::Ordering::SeqCst);
    // Reported through a `static` mailbox because rusqlite's `busy_handler`
    // takes a function POINTER: a capturing closure cannot be passed.
    static A_WAITING_TX: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>> =
        std::sync::Mutex::new(None);
    fn note_a_is_waiting(_attempts: i32) -> bool {
        if !A_IS_WAITING.swap(true, std::sync::atomic::Ordering::SeqCst)
            && let Some(tx) = A_WAITING_TX.lock().unwrap().as_ref()
        {
            let _ = tx.send(());
        }
        true
    }

    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let (a_waiting_tx, a_waiting_rx) = std::sync::mpsc::channel();
    let rival = {
        let db_path = db_path.clone();
        std::thread::spawn(move || {
            let conn_b = Connection::open(&db_path).unwrap();
            conn_b.pragma_update(None, "busy_timeout", "5000").unwrap();
            let tx = conn_b.unchecked_transaction().unwrap();
            let rows = tx
                .execute(
                    "UPDATE gift_cards SET status='active', updated_at=?1 WHERE card_number=?2",
                    params!["2020-01-01T00:00:00.000Z", "GC-C18-R2"],
                )
                .unwrap();
            assert_eq!(rows, 1, "the rival transition must touch the staged card");
            locked_tx.send(()).unwrap();
            let _ = a_waiting_rx.recv_timeout(std::time::Duration::from_secs(5));
            tx.commit().unwrap();
        })
    };
    locked_rx.recv().unwrap();

    let mut conn_a: Connection = Connection::open(&db_path).unwrap();
    conn_a.pragma_update(None, "busy_timeout", "5000").unwrap();
    A_WAITING_TX.lock().unwrap().replace(a_waiting_tx);
    conn_a.busy_handler(Some(note_a_is_waiting)).unwrap();
    let outcome = store(&conn_a).unfreeze_gift_card("GC-C18-R2");
    rival.join().unwrap();

    assert!(
        A_IS_WAITING.load(std::sync::atomic::Ordering::SeqCst),
        "the losing unfreeze must have BLOCKED on B's write lock first; \
         it never entered the race window"
    );
    let err = outcome.expect_err("an unfreeze that lost the race must be refused");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "expected a status Validation for the losing unfreeze, got: {err}"
    );

    let (status, updated_at) = status_and_updated_at(&conn_a, "GC-C18-R2");
    assert_eq!(status, "active", "the winner's status must survive");
    assert_eq!(
        updated_at, "2020-01-01T00:00:00.000Z",
        "the refused unfreeze must leave the row untouched"
    );
}

/// The idempotency read must tell "no prior redemption" apart from a read that
/// FAILED. `redeem_gift_card` used `if let Ok(txn) = existing`, so an
/// undecodable prior row was read as "no prior redemption" and the function
/// redeemed a SECOND time — a fail-open on the money path. Every loyalty
/// idempotency lookup (`db/loyalty.rs` `fetch_earn_txn` and its siblings)
/// matches `QueryReturnedNoRows` and propagates every other error; this was
/// the one that disagreed.
///
/// The partial unique index `uq_gift_card_redeem_sale` (migration
/// 20260901) normally catches the second INSERT and rolls the transaction
/// back — which is why the defect is invisible today. This test drops that
/// index so the APPLICATION-layer guard is the only thing standing: with the
/// guard broken, the card is debited twice and a second ledger row is
/// written. It pins that the application guard, not the index added later,
/// is what makes a redemption replay safe.
#[test]
fn redeem_refuses_when_the_idempotency_read_errors_instead_of_double_redeeming() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-ERR-1".into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-err-1', 10000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 10000, 0)",
        [],
    )
    .unwrap();

    // A prior redemption exists for this card and sale, but its `amount_minor`
    // cannot decode as an integer, so the idempotency mapper errors.
    let card_id: String = conn
        .query_row(
            "SELECT id FROM gift_cards WHERE card_number = 'GC-ERR-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "INSERT INTO gift_card_transactions
             (id, gift_card_id, sale_id, txn_type, amount_minor, balance_after_minor, created_at)
         VALUES ('red-corrupt', ?1, 'sale-err-1', 'redeem', x'deadbeef', 40000, '2025-01-01T00:00:00.000Z')",
        params![card_id],
    )
    .unwrap();

    // Remove the DB-level backstop so the application guard is the only
    // protection against a second debit.
    conn.execute_batch("DROP INDEX IF EXISTS uq_gift_card_redeem_sale;")
        .unwrap();

    // RED: the failed read was taken for "no prior redemption", so the redemption ran a second
    // time. GREEN: the read failure propagates — the `if let` leaves the block untouched on
    // `Err`, which is the whole assertion.
    if let Ok(r) = redeem_in_tx(&conn, "GC-ERR-1", 10000, "sale-err-1") {
        panic!(
            "unreadable idempotency row was read as absence and re-redeemed: {}",
            r.transaction.id
        );
    }

    let balance: i64 = conn
        .query_row(
            "SELECT current_balance_minor FROM gift_cards WHERE card_number = 'GC-ERR-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        balance, 50000,
        "a failed idempotency read must not debit the card"
    );

    let redeems: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM gift_card_transactions
             WHERE sale_id = 'sale-err-1' AND txn_type = 'redeem'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(redeems, 1, "no second redemption row may be written");
}

/// The documented absence path survives the fix: a genuinely absent prior
/// redemption is not an error, so the first redemption still succeeds and
/// debits exactly once.
#[test]
fn redeem_still_proceeds_when_no_prior_redemption_exists() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-OK-1".into(),
            initial_amount_minor: 50000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-ok-1', 10000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 10000, 0)",
        [],
    )
    .unwrap();

    let result = redeem_in_tx(&conn, "GC-OK-1", 10000, "sale-ok-1")
        .expect("a genuinely absent prior redemption must not be an error");
    assert_eq!(result.card.current_balance_minor, 40000);
    assert_eq!(result.transaction.txn_type, "redeem");
}

/// The redeem path's PA-01 guard, proven by a FORCED race that can fail.
///
/// Why this test exists. `redeem_atomic_decrement_keeps_ledger_in_sync` reads as
/// proof of the atomic guard, but both of its redeems run sequentially on ONE
/// connection with no rival writer — so it passes on the pre-PA-01 code too.
/// Measured 2026-10-26 (round 244) by deleting the `AND current_balance_minor >= ?1`
/// predicate from `gift_cards.rs` and re-running it: **it still passed**, 1 passed,
/// 0 failed. A guard with no test that reddens when it is removed is a comment.
///
/// The shape is the freeze race's, moved onto the settlement lane: B redeems
/// through `redeem_gift_card_in_tx` under its own `BEGIN IMMEDIATE` and holds
/// that write lock; A settles a second sale on the same card with the same
/// `BEGIN IMMEDIATE` the checkout door takes, so A BLOCKS until B commits and
/// only then reads the card. Exactly one redemption may land — with the balance
/// guard A is refused, without it both deductions apply and the card is short.
/// (The guarded UPDATE's zero-row branch is pinned separately, by
/// `a_changed_balance_is_refused_by_the_guarded_update`.)
#[test]
fn redeem_gift_card_race_cannot_double_spend_the_same_balance() {
    let scratch = kasirmu_test_support::ScratchDir::new("gift-card-redeem-race");
    let dir = scratch.path();
    let db_path = dir.join("kasir.db");
    {
        let conn = fresh_file(dir);
        seed_card(&conn, "GC-RD-R1");
        seed_open_sale(&conn, "sale-rd-a", 30000, "IDR");
        seed_open_sale(&conn, "sale-rd-b", 30000, "IDR");
    }

    // B holds the write lock until A's busy handler reports it is BLOCKED on it
    // (O-T15, no timer). B deducts 30000 of the card's 50000, leaving 20000.
    static A_IS_WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    A_IS_WAITING.store(false, std::sync::atomic::Ordering::SeqCst);
    static A_WAITING_TX: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>> =
        std::sync::Mutex::new(None);
    fn note_a_is_waiting(_attempts: i32) -> bool {
        if !A_IS_WAITING.swap(true, std::sync::atomic::Ordering::SeqCst)
            && let Some(tx) = A_WAITING_TX.lock().unwrap().as_ref()
        {
            let _ = tx.send(());
        }
        true
    }

    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let (a_waiting_tx, a_waiting_rx) = std::sync::mpsc::channel();
    let rival = {
        let db_path = db_path.clone();
        std::thread::spawn(move || {
            let mut conn_b = Connection::open(&db_path).unwrap();
            conn_b.pragma_update(None, "busy_timeout", "5000").unwrap();
            // The same BEGIN IMMEDIATE the checkout door takes, so the debit runs
            // inside a settlement transaction exactly as production does.
            let tx = conn_b
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .unwrap();
            let outcome = Store::redeem_gift_card_in_tx(
                &tx,
                "GC-RD-R1",
                30000,
                "sale-rd-b",
                None,
                None,
                "staff-b",
            )
            .expect("the rival holds the write lock first, so its redemption must succeed");
            locked_tx.send(()).unwrap();
            let _ = a_waiting_rx.recv_timeout(std::time::Duration::from_secs(5));
            tx.commit().unwrap();
            outcome
        })
    };
    locked_rx.recv().unwrap();

    // A settles a second sale on the same card for 30000 while B's 30000 is still
    // uncommitted. A takes the settlement lock itself, so it BLOCKS on B's write
    // lock and only reads the card after B commits (20000 left) — too little for
    // 30000, so the redemption must be refused rather than overdraw.
    let mut conn_a: Connection = Connection::open(&db_path).unwrap();
    conn_a.pragma_update(None, "busy_timeout", "5000").unwrap();
    A_WAITING_TX.lock().unwrap().replace(a_waiting_tx);
    conn_a.busy_handler(Some(note_a_is_waiting)).unwrap();
    let outcome = {
        // BEGIN IMMEDIATE, not a deferred read: a deferred transaction that read
        // first cannot upgrade after a WAL writer commits (SQLITE_BUSY_SNAPSHOT,
        // busy handler not invoked), which would surface a Db error instead of the
        // settlement refusal this test pins.
        let tx = conn_a
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        let outcome = Store::redeem_gift_card_in_tx(
            &tx,
            "GC-RD-R1",
            30000,
            "sale-rd-a",
            None,
            None,
            "staff-a",
        );
        if outcome.is_ok() {
            tx.commit().unwrap();
        } else {
            tx.rollback().unwrap();
        }
        outcome
    };
    rival.join().unwrap();

    assert!(
        A_IS_WAITING.load(std::sync::atomic::Ordering::SeqCst),
        "the losing redemption must have BLOCKED on B's write lock first; \
         it never entered the race window"
    );
    let err = outcome.expect_err(
        "a redemption that lost the race must be refused, not silently overdraw the card",
    );
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "current_balance_minor",
                ..
            }
        ),
        "expected the balance Validation for the losing redemption, got: {err}"
    );

    // The money fact that matters: B's deduction is the ONLY one that landed.
    let balance = store(&conn_a)
        .get_gift_card_balance("GC-RD-R1")
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(
        balance, 20000,
        "only the rival's deduction may be applied; a double-spend leaves the card short"
    );

    // And no ledger row was written for the refused redemption.
    let rows: i64 = conn_a
        .query_row(
            "SELECT COUNT(*) FROM gift_card_transactions WHERE sale_id = 'sale-rd-a'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0, "a refused redemption must not write a ledger row");

    // And exactly ONE redemption landed, on the rival's sale.
    let winners: i64 = conn_a
        .query_row(
            "SELECT COUNT(*) FROM gift_card_transactions
             WHERE txn_type = 'redeem' AND amount_minor = -30000",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        winners, 1,
        "two settlements of the same balance must not both land"
    );
}

/// The CORE currency guard, which the UI guard cannot substitute for.
///
/// Both redeem and top-up used to take a bare amount_minor: i64 with no currency
/// argument and no comparison against the card's stored currency -- the only money
/// writer in the crate that did not check. `receivables.rs`, `payables.rs` and
/// `refunds.rs` each refuse a mismatch in their payment/refund doors server-side;
/// this pins the same rule here. (Named by file, not by line: the lines moved
/// twice in the 2026-12-24 refactor and a stale number is worse than no number.)
///
/// Both directions are asserted, because a guard that refuses EVERYTHING would also
/// pass a refusal-only test.
#[test]
fn redeem_and_top_up_refuse_a_mismatched_currency() {
    let conn = fresh();
    seed_card(&conn, "GC-CUR-1");
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-cur-1', 30000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 30000, 0)",
        [],
    )
    .unwrap();

    // seed_card issues in IDR; re-denominate the row in KWD, a 3-decimal currency, so a
    // 0-decimal caller's integer would be debited as-is (10000 IDR -> 10000 KWD minor).
    conn.execute(
        "UPDATE gift_cards SET currency = 'KWD' WHERE card_number = 'GC-CUR-1'",
        [],
    )
    .unwrap();

    let err = redeem_in_tx_as(
        &conn,
        "GC-CUR-1",
        10000,
        "sale-cur-1",
        Some("IDR"),
        "staff-1",
    )
    .expect_err("a redeem in a different currency than the card must be refused");
    assert!(
        matches!(err, CoreError::CurrencyMismatch(..)),
        "expected CurrencyMismatch, got: {err}"
    );

    let err = store(&conn)
        .top_up_gift_card("GC-CUR-1", 10000, Some("IDR"))
        .expect_err("a top-up in a different currency than the card must be refused");
    assert!(
        matches!(err, CoreError::CurrencyMismatch(..)),
        "expected CurrencyMismatch, got: {err}"
    );

    // Neither refusal may have moved the balance.
    let balance = store(&conn)
        .get_gift_card_balance("GC-CUR-1")
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(
        balance, 50000,
        "a refused operation must not touch the balance"
    );

    // The SAME currency is accepted -- proving the guard compares rather than refuses all.
    let ok = store(&conn)
        .top_up_gift_card("GC-CUR-1", 10000, Some("KWD"))
        .expect("a matching currency must be accepted");
    assert_eq!(ok.card.current_balance_minor, 60000);
}

#[test]
fn second_redemption_of_a_different_amount_on_the_same_sale_is_refused() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    let card = store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-AMT-1".into(),
            initial_amount_minor: 1000,
            currency: "USD".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
    assert_eq!(card.card.current_balance_minor, 1000);

    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor) \
         VALUES ('sale-amt-1', 500, 'USD', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 500, 0)",
        [],
    )
    .unwrap();

    let first =
        redeem_in_tx_as(&conn, "GC-AMT-1", 200, "sale-amt-1", Some("USD"), "staff-1").unwrap();
    assert_eq!(first.transaction.amount_minor, -200);
    assert_eq!(first.card.current_balance_minor, 800);

    // GIFT-CARD-REDEEM-AMOUNT-REPLAY-01: (card, sale) is single-use; a different
    // amount must be REFUSED, not answered with the earlier transaction while the
    // caller books a tender for money the card never gave up.
    let err =
        redeem_in_tx_as(&conn, "GC-AMT-1", 300, "sale-amt-1", Some("USD"), "staff-1").unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "amount_minor", "wrong field: {field}");
            assert!(
                message.contains("already redeemed") && message.contains("3.00"),
                "message must name the conflict: {message}"
            );
        }
        other => panic!("expected a Validation, got {other:?}"),
    }

    // Balance untouched by the refused call, and exactly one ledger row exists.
    let balance = store(&conn).get_gift_card_balance("GC-AMT-1").unwrap();
    assert_eq!(
        balance.map(|b| b.0),
        Some(800),
        "a refused replay must not debit"
    );
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM gift_card_transactions WHERE gift_card_id = (SELECT id FROM gift_cards WHERE card_number = 'GC-AMT-1') AND txn_type = 'redeem'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1, "a refused replay writes no ledger row");

    // An exact replay (same amount) stays idempotent.
    let replay =
        redeem_in_tx_as(&conn, "GC-AMT-1", 200, "sale-amt-1", Some("USD"), "staff-1").unwrap();
    assert_eq!(replay.transaction.id, first.transaction.id);
    assert_eq!(replay.card.current_balance_minor, 800);
}

/// `gift_card_transactions` has no actor column, so a burned balance had no
/// attribution anywhere. The redemption is the fraud-sensitive event, and the
/// actor now lands in `audit_log` inside the same transaction as the deduction.
#[test]
fn redeem_records_the_actor_in_the_audit_chain() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-4002".into(),
            initial_amount_minor: 50_000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-2', 25000, 'IDR', 0, 'pending', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 25000, 0)",
        [],
    ).unwrap();

    redeem_in_tx_as(&conn, "GC-4002", 25_000, "sale-2", None, "staff-9").unwrap();

    let card_id: String = conn
        .query_row(
            "SELECT id FROM gift_cards WHERE card_number = 'GC-4002'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let (details, hash, actor): (String, String, String) = conn
        .query_row(
            "SELECT details, hash, user_id FROM audit_log
             WHERE action = 'gift_card.redeem' AND target_id = ?1",
            params![card_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("a redemption must leave an audit row naming who spent the value");
    assert_eq!(actor, "staff-9");
    assert!(!hash.is_empty(), "the row must be chained");
    assert!(
        details.contains("\"balance_after_minor\":25000"),
        "got {details}"
    );
    assert!(details.contains("\"sale_id\":\"sale-2\""), "got {details}");
}

// ── ADR-82: redemption is settlement, not a standalone debit ──────────────

/// The legacy non-settlement lane must REFUSE rather than bypass the settlement
/// checks (ADR-82 D6): its only remaining job is to say where the money may
/// leave from. No balance, ledger or tender row may move on a refusal.
#[test]
fn redeem_refuses_outside_the_sales_settlement_transaction() {
    let conn = fresh();
    seed_card(&conn, "GC-LEG-1");
    seed_open_sale(&conn, "sale-leg-1", 10_000, "IDR");

    let err = store(&conn)
        .redeem_gift_card("GC-LEG-1", 10_000, "sale-leg-1", None)
        .expect_err("the legacy lane must not redeem outside settlement");
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "sale_id", "wrong field: {field}");
            assert!(
                message.contains("settlement"),
                "the refusal must name settlement: {message}"
            );
        }
        other => panic!("expected a Validation, got {other:?}"),
    }

    let err = store(&conn)
        .redeem_gift_card_with_actor("GC-LEG-1", 10_000, "sale-leg-1", None, "staff-9")
        .expect_err("the actor lane must refuse too");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "sale_id",
                ..
            }
        ),
        "expected the settlement refusal, got: {err}"
    );

    assert_eq!(
        balance_of(&conn, "GC-LEG-1"),
        50_000,
        "a refused lane must not debit the card"
    );
    assert_eq!(
        redeem_rows(&conn, "sale-leg-1"),
        0,
        "no ledger row may be written"
    );
    assert_eq!(
        payment_rows(&conn, "sale-leg-1"),
        0,
        "no tender row may be written"
    );
}

/// D2: the cap is the sale's RE-DERIVED amount due (total minus the tenders
/// already recorded), never a caller-supplied total. The rejection leaves the
/// card, the ledger and the tender ledger exactly as they were.
#[test]
fn redemption_above_the_re_derived_amount_due_is_refused() {
    let conn = fresh();
    seed_card(&conn, "GC-DUE-1");
    seed_open_sale(&conn, "sale-due-1", 10_000, "IDR");
    // 6000 of the bill is already tendered, so only 4000 remains due.
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-due-1', 'sale-due-1', 'cash', 6000, 'IDR', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let err = redeem_in_tx(&conn, "GC-DUE-1", 5_000, "sale-due-1")
        .expect_err("5000 exceeds the 4000 still due");
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "amount_minor", "wrong field: {field}");
            assert!(
                message.contains("amount due"),
                "the refusal must name the due: {message}"
            );
        }
        other => panic!("expected a Validation, got {other:?}"),
    }
    assert_eq!(
        balance_of(&conn, "GC-DUE-1"),
        50_000,
        "an over-cap redemption must not debit"
    );
    assert_eq!(
        redeem_rows(&conn, "sale-due-1"),
        0,
        "no ledger row may be written"
    );
    assert_eq!(
        payment_rows(&conn, "sale-due-1"),
        1,
        "only the seeded tender may exist"
    );

    // The amount that IS due is accepted (the settlement writes its tender row).
    let ok = redeem_in_tx(&conn, "GC-DUE-1", 4_000, "sale-due-1").unwrap();
    assert_eq!(ok.card.current_balance_minor, 46_000);
    assert_eq!(redeem_rows(&conn, "sale-due-1"), 1);
}

/// D3: a missing sale row is an error, not a default.
#[test]
fn redemption_of_an_unknown_sale_is_refused() {
    let conn = fresh();
    seed_card(&conn, "GC-UNK-1");

    let err = redeem_in_tx(&conn, "GC-UNK-1", 1_000, "sale-does-not-exist").unwrap_err();
    match err {
        CoreError::NotFound { entity, id } => {
            assert_eq!(entity, "sale", "wrong entity: {entity}");
            assert_eq!(id, "sale-does-not-exist");
        }
        other => panic!("expected NotFound(sale), got {other:?}"),
    }
    assert_eq!(balance_of(&conn, "GC-UNK-1"), 50_000);
}

/// D2/D3: only a sale that is still open may take a tender.
#[test]
fn redemption_of_a_closed_sale_is_refused() {
    for status in ["completed", "voided"] {
        let conn = fresh();
        seed_card(&conn, "GC-CLOSED-1");
        seed_open_sale(&conn, "sale-closed-1", 10_000, "IDR");
        conn.execute(
            "UPDATE sales SET status = ?1 WHERE id = 'sale-closed-1'",
            params![status],
        )
        .unwrap();

        let err = redeem_in_tx(&conn, "GC-CLOSED-1", 1_000, "sale-closed-1").unwrap_err();
        match err {
            CoreError::Validation { field, message } => {
                assert_eq!(field, "sale_id", "wrong field for {status}: {field}");
                assert!(message.contains("not open"), "got {message}");
            }
            other => panic!("expected a Validation for {status}, got {other:?}"),
        }
        assert_eq!(
            balance_of(&conn, "GC-CLOSED-1"),
            50_000,
            "a {status} sale must not debit"
        );
        assert_eq!(redeem_rows(&conn, "sale-closed-1"), 0);
    }
}

/// D3: a sale of another tenant may not take this store's stored value.
#[test]
fn redemption_of_another_tenants_sale_is_refused() {
    let conn = fresh();
    seed_card(&conn, "GC-TEN-1");
    seed_open_sale(&conn, "sale-ten-1", 10_000, "IDR");
    conn.execute(
        "UPDATE sales SET tenant_id = 'other-tenant' WHERE id = 'sale-ten-1'",
        [],
    )
    .unwrap();

    let err = redeem_in_tx(&conn, "GC-TEN-1", 1_000, "sale-ten-1").unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "tenant_id", "wrong field: {field}");
            assert!(message.contains("other-tenant"), "got {message}");
        }
        other => panic!("expected a Validation, got {other:?}"),
    }
    assert_eq!(balance_of(&conn, "GC-TEN-1"), 50_000);
}

/// D3: a sale stamped with another store is refused, not redeemed against.
#[test]
fn redemption_of_another_stores_sale_is_refused() {
    let conn = fresh();
    seed_card(&conn, "GC-STO-1");
    seed_open_sale(&conn, "sale-sto-1", 10_000, "IDR");
    for (id, primary) in [("store-main", 1), ("store-other", 0)] {
        // The site unit is `locations` since migration 20260906 renamed it.
        conn.execute(
            "INSERT INTO locations (id, name, currency, is_primary)
             VALUES (?1, ?1, 'IDR', ?2)",
            params![id, primary],
        )
        .unwrap();
    }
    conn.execute(
        "UPDATE sales SET store_id = 'store-other' WHERE id = 'sale-sto-1'",
        [],
    )
    .unwrap();

    let err = redeem_in_tx(&conn, "GC-STO-1", 1_000, "sale-sto-1").unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "store_id", "wrong field: {field}");
            assert!(message.contains("store-other"), "got {message}");
        }
        other => panic!("expected a Validation, got {other:?}"),
    }
    assert_eq!(balance_of(&conn, "GC-STO-1"), 50_000);
}

/// D1: the debit lives in the caller's transaction. Rolling that transaction
/// back must restore the card and erase the ledger row with it.
#[test]
fn a_rolled_back_settlement_leaves_the_card_and_ledger_untouched() {
    let conn = fresh();
    seed_card(&conn, "GC-RB-1");
    seed_open_sale(&conn, "sale-rb-1", 10_000, "IDR");

    let tx = conn.unchecked_transaction().unwrap();
    let result =
        Store::redeem_gift_card_in_tx(&tx, "GC-RB-1", 10_000, "sale-rb-1", None, None, "staff-1")
            .expect("the debit must succeed inside the settlement transaction");
    assert_eq!(
        result.card.current_balance_minor, 40_000,
        "the debit must be visible inside the transaction"
    );
    tx.rollback().unwrap();

    assert_eq!(
        balance_of(&conn, "GC-RB-1"),
        50_000,
        "a rolled-back settlement must not spend the card"
    );
    assert_eq!(
        redeem_rows(&conn, "sale-rb-1"),
        0,
        "the ledger row rolls back with the debit"
    );
}

/// D4's `rows_affected` branch. A real two-connection desync cannot happen under
/// SQLite's single-writer lock (the race test above proves the lock), so the
/// window is recreated deterministically: a trigger moves the balance between
/// the pre-check and the guarded UPDATE, which must then match zero rows.
#[test]
fn a_changed_balance_is_refused_by_the_guarded_update() {
    let conn = fresh();
    seed_card(&conn, "GC-GUARD-1");
    seed_open_sale(&conn, "sale-guard-1", 10_000, "IDR");
    conn.execute_batch(
        "CREATE TRIGGER spend_before_debit AFTER UPDATE ON sales BEGIN
             UPDATE gift_cards SET current_balance_minor = current_balance_minor - 45000
             WHERE card_number = 'GC-GUARD-1';
         END;",
    )
    .unwrap();

    let err = redeem_in_tx(&conn, "GC-GUARD-1", 10_000, "sale-guard-1")
        .expect_err("the guarded UPDATE must match zero rows after the balance moved");
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "current_balance_minor", "wrong field: {field}");
            assert!(
                message.contains("changed during redemption"),
                "got {message}"
            );
        }
        other => panic!("expected the guarded-update Validation, got {other:?}"),
    }
    // The helper rolled the transaction back, so the trigger's theft is undone too.
    assert_eq!(balance_of(&conn, "GC-GUARD-1"), 50_000);
    assert_eq!(redeem_rows(&conn, "sale-guard-1"), 0);
}

/// D5: the replay is looked up BEFORE the open-sale checks, so a retry of a
/// redemption that already committed keeps answering with its original outcome
/// instead of "sale is closed" — and never debits twice.
#[test]
fn a_replay_after_the_sale_closed_returns_the_original_redemption() {
    let conn = fresh();
    seed_card(&conn, "GC-REP-1");
    seed_open_sale(&conn, "sale-rep-1", 10_000, "IDR");
    let first = redeem_in_tx(&conn, "GC-REP-1", 4_000, "sale-rep-1").unwrap();
    conn.execute(
        "UPDATE sales SET status = 'completed' WHERE id = 'sale-rep-1'",
        [],
    )
    .unwrap();

    let replay = redeem_in_tx(&conn, "GC-REP-1", 4_000, "sale-rep-1")
        .expect("a replay must return the original outcome");
    assert_eq!(replay.transaction.id, first.transaction.id);
    assert_eq!(
        balance_of(&conn, "GC-REP-1"),
        46_000,
        "a replay must not debit twice"
    );
    assert_eq!(redeem_rows(&conn, "sale-rep-1"), 1);
}

// ── Wave-2 money-cluster refusals: state, currency, overflow, rollback ──

fn issue_card(conn: &Connection, card_number: &str, amount_minor: i64, issued_to: Option<&str>) {
    let staff: i64 = conn
        .query_row("SELECT COUNT(*) FROM users WHERE id = 'staff-1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    if staff == 0 {
        seed_user(conn, "staff-1");
    }
    store(conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: card_number.into(),
            initial_amount_minor: amount_minor,
            currency: "IDR".into(),
            issued_to: issued_to.map(str::to_owned),
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
}

#[test]
fn list_gift_cards_issued_to_filter_escapes_like_wildcards() {
    let conn = fresh();
    issue_card(&conn, "GC-LIKE-1", 5_000, Some("A_%"));
    issue_card(&conn, "GC-LIKE-2", 5_000, Some("AXYZ"));
    let cards = store(&conn)
        .list_gift_cards(GiftCardFilter {
            search: None,
            status: None,
            issued_to: Some("A_%".into()),
            min_balance: None,
        })
        .unwrap();
    assert_eq!(
        cards.len(),
        1,
        "wildcards in the filter must match literally"
    );
    assert_eq!(cards[0].card.card_number, "GC-LIKE-1");
}

#[test]
fn get_gift_card_detail_returns_none_for_unknown_card() {
    let conn = fresh();
    assert!(
        store(&conn)
            .get_gift_card_detail("GC-NOPE")
            .unwrap()
            .is_none()
    );
}

#[test]
fn redeem_with_explicit_store_id_matching_the_sale_stamp_succeeds() {
    let conn = fresh();
    seed_card(&conn, "GC-EXP-1");
    seed_open_sale(&conn, "sale-exp-1", 10_000, "IDR");
    conn.execute_batch(
        "INSERT INTO locations (id, name, currency, is_primary)
         VALUES ('store-other', 'Other', 'IDR', 0);
         UPDATE sales SET store_id = 'store-other' WHERE id = 'sale-exp-1';",
    )
    .unwrap();
    // The explicit store wins over the database's primary location.
    let tx = conn.unchecked_transaction().unwrap();
    let result = Store::redeem_gift_card_in_tx(
        &tx,
        "GC-EXP-1",
        1_000,
        "sale-exp-1",
        None,
        Some("store-other"),
        "staff-1",
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(result.card.current_balance_minor, 49_000);
    assert_eq!(balance_of(&conn, "GC-EXP-1"), 49_000);
}

#[test]
fn redeem_of_a_store_stamped_sale_without_a_primary_store_is_refused() {
    let conn = fresh();
    seed_card(&conn, "GC-NOPRIM-1");
    seed_open_sale(&conn, "sale-noprim-1", 10_000, "IDR");
    conn.execute_batch(
        "INSERT INTO locations (id, name, currency, is_primary)
         VALUES ('store-other', 'Other', 'IDR', 0);
         UPDATE sales SET store_id = 'store-other' WHERE id = 'sale-noprim-1';
         UPDATE locations SET is_primary = 0 WHERE is_primary = 1;",
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-NOPRIM-1", 1_000, "sale-noprim-1").unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "store_id",
                ..
            }
        ),
        "expected Validation[store_id], got {err:?}"
    );
    assert_eq!(balance_of(&conn, "GC-NOPRIM-1"), 50_000);
    assert_eq!(redeem_rows(&conn, "sale-noprim-1"), 0);
}

#[test]
fn redeem_refuses_when_the_sale_currency_differs_from_the_card() {
    let conn = fresh();
    seed_card(&conn, "GC-CUR-1"); // IDR card
    seed_open_sale(&conn, "sale-cur-1", 10_000, "USD");
    let err = redeem_in_tx(&conn, "GC-CUR-1", 1_000, "sale-cur-1").unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::CurrencyMismatch(ref card, ref sale) if card == "IDR" && sale == "USD"
        ),
        "expected CurrencyMismatch(IDR, USD), got {err:?}"
    );
    assert_eq!(balance_of(&conn, "GC-CUR-1"), 50_000);
    assert_eq!(redeem_rows(&conn, "sale-cur-1"), 0);
}

#[test]
fn redeem_refuses_when_the_sale_line_parts_overflow() {
    let conn = fresh();
    seed_card(&conn, "GC-OVF-1");
    seed_open_sale(&conn, "sale-ovf-1", 10_000, "IDR");
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, tax_minor, currency, line_position)
         VALUES ('sl-ovf', 'sale-ovf-1', 'X', 1, ?1, ?1, 1, 'IDR', 1)",
        params![i64::MAX],
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-OVF-1", 1_000, "sale-ovf-1").unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::MoneyOverflow {
                left,
                right: 1,
                ref currency
            } if left == i64::MAX && currency == "IDR"
        ),
        "expected MoneyOverflow, got {err:?}"
    );
    assert_eq!(balance_of(&conn, "GC-OVF-1"), 50_000);
}

#[test]
fn redeem_refuses_when_nothing_is_due_on_the_sale() {
    let conn = fresh();
    seed_card(&conn, "GC-DUE-1");
    seed_open_sale(&conn, "sale-due-1", 10_000, "IDR");
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-due', 'sale-due-1', 'cash', 10000, 'IDR', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-DUE-1", 1_000, "sale-due-1").unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "sale_id",
                ..
            }
        ),
        "expected Validation[sale_id], got {err:?}"
    );
    assert_eq!(balance_of(&conn, "GC-DUE-1"), 50_000);
    assert_eq!(redeem_rows(&conn, "sale-due-1"), 0);
}

#[test]
fn top_up_refuses_non_positive_amounts() {
    let conn = fresh();
    seed_card(&conn, "GC-TOP0-1");
    for amount in [0, -500] {
        let err = store(&conn)
            .top_up_gift_card("GC-TOP0-1", amount, None)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "amount_minor",
                    ..
                }
            ),
            "amount {amount}: expected Validation[amount_minor], got {err:?}"
        );
    }
    assert_eq!(balance_of(&conn, "GC-TOP0-1"), 50_000);
}

#[test]
fn top_up_refuses_a_redeemed_card() {
    let conn = fresh();
    seed_card(&conn, "GC-TOPR-1");
    conn.execute(
        "UPDATE gift_cards SET status = 'redeemed', current_balance_minor = 0
         WHERE card_number = 'GC-TOPR-1'",
        [],
    )
    .unwrap();
    let err = store(&conn)
        .top_up_gift_card("GC-TOPR-1", 1_000, None)
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "expected Validation[status], got {err:?}"
    );
    assert_eq!(balance_of(&conn, "GC-TOPR-1"), 0);
}

#[test]
fn top_up_refuses_when_the_balance_would_overflow() {
    let conn = fresh();
    // MONEY-BOUNDS: the issue door now refuses amounts above the ceiling,
    // so the poisoned balance is seeded directly — the shape a crafted
    // sync/import row would take.
    issue_card(&conn, "GC-TOPMAX-1", 100, None);
    conn.execute(
        "UPDATE gift_cards SET initial_balance_minor = ?1, current_balance_minor = ?1
         WHERE card_number = 'GC-TOPMAX-1'",
        params![i64::MAX],
    )
    .unwrap();
    let err = store(&conn)
        .top_up_gift_card("GC-TOPMAX-1", 1, None)
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "current_balance_minor",
                ..
            }
        ),
        "expected Validation[current_balance_minor], got {err:?}"
    );
    assert_eq!(balance_of(&conn, "GC-TOPMAX-1"), i64::MAX);
}

#[test]
fn unfreeze_unknown_card_is_not_found() {
    let conn = fresh();
    let err = store(&conn).unfreeze_gift_card("GC-NOPE").unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::NotFound {
                entity: "gift_card",
                ..
            }
        ),
        "expected NotFound gift_card, got {err:?}"
    );
}

#[test]
fn issue_duplicate_card_number_rolls_back() {
    let conn = fresh();
    issue_card(&conn, "GC-DUP-1", 5_000, None);
    seed_user(&conn, "staff-2");
    let err = store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-DUP-1".into(),
            initial_amount_minor: 7_000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-2".into(),
            expiry_date: None,
        })
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-DUP-1"), 5_000);
    let txns: i64 = conn
        .query_row("SELECT COUNT(*) FROM gift_card_transactions", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(txns, 1, "only the original issue transaction may exist");
}

#[test]
fn issue_ledger_write_failure_rolls_the_card_back() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    conn.execute_batch(
        "CREATE TRIGGER fail_issue_txn BEFORE INSERT ON gift_card_transactions
         WHEN NEW.txn_type = 'issue'
         BEGIN SELECT RAISE(ABORT, 'ledger unavailable'); END;",
    )
    .unwrap();
    let err = store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-FAIL-1".into(),
            initial_amount_minor: 5_000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert!(
        store(&conn).get_gift_card("GC-FAIL-1").unwrap().is_none(),
        "the card row must roll back with its ledger row"
    );
}

#[test]
fn issue_card_vanishing_before_readback_is_not_found() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    // Simulate a concurrent deletion between commit and the read-back.
    conn.execute_batch(
        "CREATE TRIGGER vanish_issued_card AFTER INSERT ON gift_card_transactions
         WHEN NEW.txn_type = 'issue'
         BEGIN
           DELETE FROM gift_card_transactions WHERE id = NEW.id;
           DELETE FROM gift_cards WHERE id = NEW.gift_card_id;
         END;",
    )
    .unwrap();
    let err = store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-VAN-1".into(),
            initial_amount_minor: 5_000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::NotFound {
                entity: "gift_card",
                ..
            }
        ),
        "expected NotFound gift_card, got {err:?}"
    );
}

#[test]
fn get_gift_card_surfaces_a_corrupt_balance_as_db_error() {
    let conn = fresh();
    seed_card(&conn, "GC-COR-1");
    conn.execute(
        "UPDATE gift_cards SET current_balance_minor = x'deadbeef'
         WHERE card_number = 'GC-COR-1'",
        [],
    )
    .unwrap();
    let err = store(&conn).get_gift_card("GC-COR-1").unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "a corrupt row is a Db error, not None, got {err:?}"
    );
}

#[test]
fn get_gift_card_surfaces_a_missing_table_as_db_error() {
    let conn = fresh();
    conn.execute_batch("DROP TABLE gift_cards").unwrap();
    let err = store(&conn).get_gift_card("GC-X").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
}

#[test]
fn redeem_surfaces_a_corrupt_card_row_as_db_error() {
    let conn = fresh();
    seed_card(&conn, "GC-COR-2");
    seed_open_sale(&conn, "sale-cor-2", 10_000, "IDR");
    conn.execute(
        "UPDATE gift_cards SET current_balance_minor = x'deadbeef'
         WHERE card_number = 'GC-COR-2'",
        [],
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-COR-2", 1_000, "sale-cor-2").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(redeem_rows(&conn, "sale-cor-2"), 0);
}

#[test]
fn redeem_surfaces_a_corrupt_primary_store_as_db_error() {
    let conn = fresh();
    seed_card(&conn, "GC-COR-3");
    seed_open_sale(&conn, "sale-cor-3", 10_000, "IDR");
    conn.execute_batch(
        "INSERT INTO locations (id, name, currency, is_primary)
         VALUES ('store-other', 'Other', 'IDR', 0);
         UPDATE sales SET store_id = 'store-other' WHERE id = 'sale-cor-3';
         UPDATE locations SET is_primary = 0 WHERE is_primary = 1;
         INSERT INTO locations (id, name, currency, is_primary)
         VALUES (x'deadbeef', 'Corrupt', 'IDR', 1);",
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-COR-3", 1_000, "sale-cor-3").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-COR-3"), 50_000);
}

#[test]
fn list_gift_cards_surfaces_a_missing_ledger_table_as_db_error() {
    let conn = fresh();
    seed_card(&conn, "GC-LIST-1");
    conn.execute_batch("DROP TABLE gift_card_transactions")
        .unwrap();
    let err = store(&conn)
        .list_gift_cards(GiftCardFilter {
            search: None,
            status: None,
            issued_to: None,
            min_balance: None,
        })
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
}

#[test]
fn redeem_sale_touch_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-TCH-1");
    seed_open_sale(&conn, "sale-tch-1", 10_000, "IDR");
    conn.execute_batch(
        "CREATE TRIGGER fail_sale_touch BEFORE UPDATE ON sales
         BEGIN SELECT RAISE(ABORT, 'sales unavailable'); END;",
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-TCH-1", 1_000, "sale-tch-1").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-TCH-1"), 50_000);
    assert_eq!(redeem_rows(&conn, "sale-tch-1"), 0);
}

#[test]
fn redeem_surfaces_a_corrupt_sale_total_as_db_error() {
    let conn = fresh();
    seed_card(&conn, "GC-COR-4");
    seed_open_sale(&conn, "sale-cor-4", 10_000, "IDR");
    conn.execute(
        "UPDATE sales SET total_minor = x'deadbeef' WHERE id = 'sale-cor-4'",
        [],
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-COR-4", 1_000, "sale-cor-4").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-COR-4"), 50_000);
}

#[test]
fn redeem_surfaces_a_corrupt_sale_line_sum_as_db_error() {
    let conn = fresh();
    seed_card(&conn, "GC-COR-5");
    seed_open_sale(&conn, "sale-cor-5", 10_000, "IDR");
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sl-cor', 'sale-cor-5', 'X', 1, 100, x'deadbeef', 'IDR', 1)",
        [],
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-COR-5", 1_000, "sale-cor-5").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-COR-5"), 50_000);
}

#[test]
fn redeem_surfaces_a_corrupt_tendered_sum_as_db_error() {
    let conn = fresh();
    seed_card(&conn, "GC-COR-6");
    seed_open_sale(&conn, "sale-cor-6", 10_000, "IDR");
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-cor', 'sale-cor-6', 'cash', x'deadbeef', 'IDR', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-COR-6", 1_000, "sale-cor-6").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-COR-6"), 50_000);
}

#[test]
fn redeem_debit_write_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-DEB-1");
    seed_open_sale(&conn, "sale-deb-1", 10_000, "IDR");
    conn.execute_batch(
        "CREATE TRIGGER fail_debit BEFORE UPDATE ON gift_cards
         WHEN NEW.current_balance_minor < OLD.current_balance_minor
         BEGIN SELECT RAISE(ABORT, 'cards unavailable'); END;",
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-DEB-1", 1_000, "sale-deb-1").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-DEB-1"), 50_000);
    assert_eq!(redeem_rows(&conn, "sale-deb-1"), 0);
}

#[test]
fn redeem_balance_readback_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-RB2-1");
    seed_open_sale(&conn, "sale-rb2-1", 10_000, "IDR");
    conn.execute_batch(
        "CREATE TRIGGER corrupt_after_debit AFTER UPDATE ON gift_cards
         WHEN NEW.current_balance_minor < OLD.current_balance_minor
         BEGIN
           UPDATE gift_cards SET current_balance_minor = x'deadbeef' WHERE id = NEW.id;
         END;",
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-RB2-1", 1_000, "sale-rb2-1").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(
        balance_of(&conn, "GC-RB2-1"),
        50_000,
        "the debit must roll back with the failed read-back"
    );
    assert_eq!(redeem_rows(&conn, "sale-rb2-1"), 0);
}

#[test]
fn redeem_ledger_write_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-LED-1");
    seed_open_sale(&conn, "sale-led-1", 10_000, "IDR");
    conn.execute_batch(
        "CREATE TRIGGER fail_redeem_txn BEFORE INSERT ON gift_card_transactions
         WHEN NEW.txn_type = 'redeem'
         BEGIN SELECT RAISE(ABORT, 'ledger unavailable'); END;",
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-LED-1", 1_000, "sale-led-1").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-LED-1"), 50_000);
}

#[test]
fn redeem_status_write_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-STW-1"); // 50_000
    seed_open_sale(&conn, "sale-stw-1", 50_000, "IDR");
    conn.execute_batch(
        "CREATE TRIGGER fail_redeemed_status BEFORE UPDATE ON gift_cards
         WHEN NEW.status = 'redeemed'
         BEGIN SELECT RAISE(ABORT, 'cards unavailable'); END;",
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-STW-1", 50_000, "sale-stw-1").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-STW-1"), 50_000);
    assert_eq!(redeem_rows(&conn, "sale-stw-1"), 0);
}

#[test]
fn redeem_card_vanishing_before_readback_is_not_found() {
    let conn = fresh();
    seed_card(&conn, "GC-VAN-2");
    seed_open_sale(&conn, "sale-van-2", 10_000, "IDR");
    conn.execute_batch(
        "CREATE TRIGGER vanish_redeemed_card AFTER INSERT ON gift_card_transactions
         WHEN NEW.txn_type = 'redeem'
         BEGIN
           DELETE FROM gift_card_transactions WHERE gift_card_id = NEW.gift_card_id;
           DELETE FROM gift_cards WHERE id = NEW.gift_card_id;
         END;",
    )
    .unwrap();
    let err = redeem_in_tx(&conn, "GC-VAN-2", 1_000, "sale-van-2").unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::NotFound {
                entity: "gift_card",
                ..
            }
        ),
        "expected NotFound gift_card, got {err:?}"
    );
}

#[test]
fn top_up_frozen_reactivation_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-FRZ-1");
    store(&conn).freeze_gift_card("GC-FRZ-1").unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_reactivate BEFORE UPDATE ON gift_cards
         WHEN OLD.status = 'frozen' AND NEW.status = 'active'
         BEGIN SELECT RAISE(ABORT, 'cards unavailable'); END;",
    )
    .unwrap();
    let err = store(&conn)
        .top_up_gift_card("GC-FRZ-1", 1_000, None)
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-FRZ-1"), 50_000);
    let (status, _) = status_and_updated_at(&conn, "GC-FRZ-1");
    assert_eq!(status, "frozen");
}

#[test]
fn top_up_balance_readback_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-RB3-1");
    conn.execute_batch(
        "CREATE TRIGGER corrupt_after_topup AFTER UPDATE ON gift_cards
         WHEN NEW.current_balance_minor > OLD.current_balance_minor
         BEGIN
           UPDATE gift_cards SET current_balance_minor = x'deadbeef' WHERE id = NEW.id;
         END;",
    )
    .unwrap();
    let err = store(&conn)
        .top_up_gift_card("GC-RB3-1", 1_000, None)
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-RB3-1"), 50_000);
}

#[test]
fn top_up_ledger_write_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-LED-2");
    conn.execute_batch(
        "CREATE TRIGGER fail_topup_txn BEFORE INSERT ON gift_card_transactions
         WHEN NEW.txn_type = 'topup'
         BEGIN SELECT RAISE(ABORT, 'ledger unavailable'); END;",
    )
    .unwrap();
    let err = store(&conn)
        .top_up_gift_card("GC-LED-2", 1_000, None)
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(balance_of(&conn, "GC-LED-2"), 50_000);
}

#[test]
fn freeze_write_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-FRZ-2");
    conn.execute_batch(
        "CREATE TRIGGER fail_freeze BEFORE UPDATE ON gift_cards
         WHEN NEW.status = 'frozen'
         BEGIN SELECT RAISE(ABORT, 'cards unavailable'); END;",
    )
    .unwrap();
    let err = store(&conn).freeze_gift_card("GC-FRZ-2").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    let (status, _) = status_and_updated_at(&conn, "GC-FRZ-2");
    assert_eq!(status, "active");
}

#[test]
fn freeze_card_vanishing_before_readback_is_not_found() {
    let conn = fresh();
    seed_card(&conn, "GC-VAN-3");
    conn.execute_batch(
        "CREATE TRIGGER vanish_frozen_card AFTER UPDATE ON gift_cards
         WHEN NEW.status = 'frozen'
         BEGIN
           DELETE FROM gift_card_transactions WHERE gift_card_id = NEW.id;
           DELETE FROM gift_cards WHERE id = NEW.id;
         END;",
    )
    .unwrap();
    let err = store(&conn).freeze_gift_card("GC-VAN-3").unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::NotFound {
                entity: "gift_card",
                ..
            }
        ),
        "expected NotFound gift_card, got {err:?}"
    );
}

#[test]
fn unfreeze_write_failure_rolls_back() {
    let conn = fresh();
    seed_card(&conn, "GC-UFR-1");
    store(&conn).freeze_gift_card("GC-UFR-1").unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_unfreeze BEFORE UPDATE ON gift_cards
         WHEN OLD.status = 'frozen' AND NEW.status = 'active'
         BEGIN SELECT RAISE(ABORT, 'cards unavailable'); END;",
    )
    .unwrap();
    let err = store(&conn).unfreeze_gift_card("GC-UFR-1").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    let (status, _) = status_and_updated_at(&conn, "GC-UFR-1");
    assert_eq!(status, "frozen");
}

#[test]
fn unfreeze_card_vanishing_before_readback_is_not_found() {
    let conn = fresh();
    seed_card(&conn, "GC-VAN-4");
    store(&conn).freeze_gift_card("GC-VAN-4").unwrap();
    conn.execute_batch(
        "CREATE TRIGGER vanish_unfrozen_card AFTER UPDATE ON gift_cards
         WHEN OLD.status = 'frozen' AND NEW.status = 'active'
         BEGIN
           DELETE FROM gift_card_transactions WHERE gift_card_id = NEW.id;
           DELETE FROM gift_cards WHERE id = NEW.id;
         END;",
    )
    .unwrap();
    let err = store(&conn).unfreeze_gift_card("GC-VAN-4").unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::NotFound {
                entity: "gift_card",
                ..
            }
        ),
        "expected NotFound gift_card, got {err:?}"
    );
}

#[test]
fn money_ceiling_gift_card_issue_above_ceiling_refused_boundary_accepted() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    let s = store(&conn);
    let err = s
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-HUGE".into(),
            initial_amount_minor: 1_000_000_000_001,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "initial_amount_minor"),
        "over-ceiling issue must be a field-named Validation, got {err:?}"
    );
    let issued = s
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-MAXOK".into(),
            initial_amount_minor: 1_000_000_000_000,
            currency: "IDR".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
    assert_eq!(issued.card.current_balance_minor, 1_000_000_000_000);
}

#[test]
fn money_ceiling_gift_card_top_up_above_ceiling_refused() {
    let conn = fresh();
    seed_card(&conn, "GC-TOPHUGE");
    let err = store(&conn)
        .top_up_gift_card("GC-TOPHUGE", 1_000_000_000_001, None)
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "amount_minor"),
        "over-ceiling top-up must be a field-named Validation, got {err:?}"
    );
    assert_eq!(balance_of(&conn, "GC-TOPHUGE"), 50000);
}

/// The denomination is assigned at issue and every later money door
/// string-compares against it (`refuse_currency_mismatch`), so issue is
/// the one place a garbled code can be stopped. Before this pin the raw
/// input was stored verbatim: "" / "ID" / "I1R" minted a card whose note
/// silently formatted as USD, and "idr" minted a card no IDR redeem or
/// top-up could ever match.
#[test]
fn issue_refuses_a_garbled_currency_and_normalises_a_valid_one() {
    let conn = fresh();
    seed_user(&conn, "staff-1");
    for (card_number, currency) in [
        ("GC-CUR-EMPTY", ""),
        ("GC-CUR-BLANK", "   "),
        ("GC-CUR-SHORT", "ID"),
        ("GC-CUR-LONG", "IDRX"),
        ("GC-CUR-DIGIT", "I1R"),
    ] {
        let err = store(&conn)
            .issue_gift_card(IssueGiftCardInput {
                card_number: card_number.into(),
                initial_amount_minor: 50000,
                currency: currency.into(),
                issued_to: None,
                created_by: "staff-1".into(),
                expiry_date: None,
            })
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "currency"),
            "currency {currency:?} must be a field-named Validation, got {err:?}"
        );
        let rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM gift_cards WHERE card_number = ?1",
                params![card_number],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rows, 0, "a refused issue must leave no card behind");
    }

    // A valid code in non-canonical dress is stored canonical, so the
    // string-comparing money doors can match it afterwards.
    let issued = store(&conn)
        .issue_gift_card(IssueGiftCardInput {
            card_number: "GC-CUR-LOWER".into(),
            initial_amount_minor: 50000,
            currency: " idr ".into(),
            issued_to: None,
            created_by: "staff-1".into(),
            expiry_date: None,
        })
        .unwrap();
    assert_eq!(issued.card.currency, "IDR");
    store(&conn)
        .top_up_gift_card("GC-CUR-LOWER", 1000, Some("IDR"))
        .expect("a top-up in the canonical currency must match the issued card");
    assert_eq!(balance_of(&conn, "GC-CUR-LOWER"), 51000);
}

#[test]
fn blank_card_identity_never_resolves_stored_blank_keyed_card() {
    let conn = fresh();
    for (id, number, balance) in [
        ("gc-blank", "", 50_000),
        ("gc-space", "   ", 60_000),
        ("", "GC-NOID", 70_000),
        ("gc-real", "GC-REAL", 80_000),
    ] {
        conn.execute(
            "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor,
                                     currency, status, issued_to, issue_date, updated_at)
             VALUES (?1, ?2, ?3, ?3, 'USD', 'active', '',
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![id, number, balance],
        )
        .unwrap();
    }
    let s = store(&conn);
    assert!(
        s.get_gift_card("").unwrap().is_none(),
        "blank identity resolved a stored card"
    );
    assert!(
        s.get_gift_card("   ").unwrap().is_none(),
        "whitespace identity resolved a stored card"
    );
    assert!(s.get_gift_card_balance("").unwrap().is_none());
    assert!(s.get_gift_card_detail("   ").unwrap().is_none());
    seed_open_sale(&conn, "sale-blank-card", 10_000, "USD");
    assert!(matches!(
        redeem_in_tx(&conn, "", 10_000, "sale-blank-card"),
        Err(CoreError::NotFound { entity, .. }) if entity == "gift_card"
    ));
    assert_eq!(balance_of(&conn, ""), 50_000, "blank redeem must not debit");
    assert_eq!(balance_of(&conn, "   "), 60_000);
    assert_eq!(
        s.get_gift_card("GC-REAL")
            .unwrap()
            .unwrap()
            .current_balance_minor,
        80_000
    );
    assert_eq!(
        s.get_gift_card("GC-NOID")
            .unwrap()
            .unwrap()
            .current_balance_minor,
        70_000
    );
    assert!(
        s.get_gift_card(" GC-REAL ").unwrap().is_none(),
        "lookup must stay exact-match"
    );
}

#[test]
fn stored_negative_balance_never_projects_or_swallows_a_top_up() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor,
                                 currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-neg', 'GC-NEG', -5000, -5000, 'USD', 'active', '',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let s = store(&conn);
    // A stored negative is corrupt stored value: it projects as zero
    // spendable, never as a negative balance a caller could act on.
    assert_eq!(
        s.get_gift_card("GC-NEG")
            .unwrap()
            .unwrap()
            .current_balance_minor,
        0
    );
    assert_eq!(s.get_gift_card_balance("GC-NEG").unwrap().unwrap().0, 0);
    // Spending from it stays refused and leaves the stored row alone.
    seed_open_sale(&conn, "sale-neg-card", 10_000, "USD");
    assert!(matches!(
        redeem_in_tx(&conn, "GC-NEG", 100, "sale-neg-card"),
        Err(CoreError::Validation { field, .. }) if field == "current_balance_minor"
    ));
    assert_eq!(balance_of(&conn, "GC-NEG"), -5000);
    // A top-up is real money in: it must credit in full from the zero
    // floor, not be swallowed offsetting the corrupt negative.
    let topped = s.top_up_gift_card("GC-NEG", 3000, Some("USD")).unwrap();
    assert_eq!(topped.card.current_balance_minor, 3000);
    assert_eq!(balance_of(&conn, "GC-NEG"), 3000);
    assert_eq!(topped.transactions[0].balance_after_minor, 3000);
}
