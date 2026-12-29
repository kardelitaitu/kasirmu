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

fn seed_product(conn: &Connection, sku: &str, name: &str) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES (?1, ?2, ?3, 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![uuid::Uuid::now_v7().to_string(), sku, name],
    )
    .unwrap();
}

fn seed_inventory(conn: &Connection, sku: &str, qty: i64) {
    let pid: String = conn
        .query_row(
            "SELECT id FROM products WHERE sku = ?1",
            params![sku],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "INSERT INTO inventory (product_id, qty, updated_at) VALUES (?1, ?2, '2025-01-01T00:00:00.000Z')",
        params![pid, qty],
    )
    .unwrap();
}

/// The two doors to one quantity disagree on WHERE the sign is refused.
/// `send_transfer` validates `qty > 0` in Rust and answers
/// `Validation { field: "qty" }`; `add_transfer_line` validates nothing and the
/// schema's `CHECK (qty > 0)` is what stops it, so the caller receives
/// `Db(SqliteFailure { ConstraintViolation, 275, "CHECK constraint failed: qty > 0" })`.
/// The row is safe — the schema did its job — but a keypad slip reaches the operator
/// as an internal database error instead of a field error, and the message names the
/// SQL constraint rather than the quantity. Measured before the fix: qty 0 and −3 both
/// produced that Db error. Validation at entry is the house rule
/// (`sales_checkout.rs`: "sale line quantity must be positive",
/// `product_bundles.rs`: "bundle item quantity must be positive").
#[test]
fn add_transfer_line_refuses_a_non_positive_quantity() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 100);
    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();

    for bad in [0, -3] {
        let err = store(&conn)
            .add_transfer_line(&t.id, "SKU-001", "Widget", bad)
            .unwrap_err();
        match err {
            CoreError::Validation { field, .. } => assert_eq!(field, "qty", "qty {bad}"),
            other => panic!("qty {bad}: expected Validation{{field: qty}}, got {other:?}"),
        }
    }

    // Nothing was stored: the draft still holds exactly the line it was created with.
    let stored = store(&conn).get_transfer_lines(&t.id).unwrap();
    assert_eq!(stored.len(), 1, "a refused line must not be persisted");
    assert_eq!(stored[0].qty, 10);
}

fn make_line(sku: &str, product_name: &str, qty: i64) -> StockTransferLine {
    StockTransferLine {
        id: String::default(),
        transfer_id: String::default(),
        sku: sku.to_owned(),
        product_name: product_name.to_owned(),
        qty,
        received_qty: 0,
    }
}

/// A read FAILURE on the transfer status must surface as `Db`, not `NotFound`.
///
/// Four sites in `stock_transfers.rs` mapped with `.map_err(|_|
/// CoreError::NotFound { .. })`, folding a broken query into "no such transfer".
/// This file already contained the correct shape FIVE times over (the
/// `QueryReturnedNoRows => NotFound, other => Db(other)` matches at
/// `stock_transfers.rs:438,607,765,798` and the `Ok(None)` arm at `:150`), so the
/// four blind ones were a minority of one shape against a majority of the other —
/// the same neighbour-divergence tell that located the `inventory_seam` defect.
///
/// The distinction is not cosmetic here: each caller acts on the `status` it reads
/// next (draft-only for `add_transfer_line`, draft/pending for `send_transfer`), so
/// a misreported failure sends the operator to look for a transfer that exists.
///
/// Dropping the table is the discriminating input: the read fails while the
/// surrounding statement stays valid.
#[test]
fn a_failed_transfer_status_read_refuses_instead_of_reporting_not_found() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 100);
    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();

    // Make the status read fail rather than answer. `add_transfer_line` reads the
    // transfer's status FIRST, so this is the statement under test.
    conn.execute_batch("DROP TABLE stock_transfers;").unwrap();

    let err = store(&conn)
        .add_transfer_line(&t.id, "SKU-001", "Widget", 1)
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "a failed status read must not be reported as a missing transfer, got {err:?}"
    );
}

#[test]
fn create_and_get_transfer() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 100);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "test notes", "user-1", &lines)
        .unwrap();
    assert_eq!(t.status, "draft");
    assert!(t.transfer_number.starts_with("TRF-"));

    let fetched = store(&conn).get_transfer(&t.id).unwrap().unwrap();
    assert_eq!(fetched.id, t.id);
    assert_eq!(fetched.status, "draft");
}

#[test]
fn list_transfers_orders_by_created_at() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 100);

    let lines = vec![make_line("SKU-001", "Widget", 5)];
    let _t1 = store(&conn)
        .create_transfer(None, None, None, None, "first", "user-1", &lines)
        .unwrap();

    std::thread::sleep(std::time::Duration::from_millis(10));

    let _t2 = store(&conn)
        .create_transfer(None, None, None, None, "second", "user-1", &lines)
        .unwrap();

    let all = store(&conn).list_transfers().unwrap();
    assert_eq!(all.len(), 2);
    assert!(all[0].created_at >= all[1].created_at);
}

#[test]
fn send_transfer_decrements_inventory() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();

    let sent = store(&conn).send_transfer(&t.id).unwrap();
    assert_eq!(sent.status, "in_transit");
    assert!(sent.sent_at.is_some());
}

#[test]
fn send_transfer_insufficient_stock_fails() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 5);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();

    let err = store(&conn).send_transfer(&t.id).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "qty"));
}

#[test]
fn receive_transfer_increments_inventory() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_user(&conn, "user-2");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    let sent = store(&conn).send_transfer(&t.id).unwrap();
    assert_eq!(sent.status, "in_transit");

    let transfer_lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    let received = store(&conn)
        .receive_transfer(
            &t.id,
            "user-2",
            &[ReceivedLine {
                line_id: transfer_lines[0].id.clone(),
                received_qty: 10,
            }],
        )
        .unwrap();
    assert_eq!(received.status, "received");
    assert!(received.received_at.is_some());
    assert_eq!(received.received_by.unwrap(), "user-2");
}

#[test]
fn cancel_draft_transfer() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();

    let cancelled = store(&conn).cancel_transfer(&t.id).unwrap();
    assert_eq!(cancelled.status, "cancelled");
}

#[test]
fn add_and_remove_transfer_line() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 100);

    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &[])
        .unwrap();

    let line = store(&conn)
        .add_transfer_line(&t.id, "SKU-001", "Widget", 5)
        .unwrap();
    assert_eq!(line.qty, 5);

    let lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    assert_eq!(lines.len(), 1);

    store(&conn).remove_transfer_line(&line.id).unwrap();
    let lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    assert_eq!(lines.len(), 0);
}

#[test]
fn partial_receive_writes_received_partial_status() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_user(&conn, "user-2");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();

    let transfer_lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    let result = store(&conn)
        .receive_transfer(
            &t.id,
            "user-2",
            &[ReceivedLine {
                line_id: transfer_lines[0].id.clone(),
                received_qty: 4,
            }],
        )
        .unwrap();
    // Status becomes received_partial because 4 < 10 (ADR §13 finding 34).
    assert_eq!(result.status, "received_partial");

    // Verify the line's received_qty was recorded.
    let lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    assert_eq!(lines[0].received_qty, 4);

    // A partial transfer remains receivable. Only the delta is credited,
    // so completing it must add six rather than re-adding the first four.
    let completed = store(&conn)
        .receive_transfer(
            &t.id,
            "user-2",
            &[ReceivedLine {
                line_id: lines[0].id.clone(),
                received_qty: 10,
            }],
        )
        .unwrap();
    assert_eq!(completed.status, "received");
    let final_lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    assert_eq!(final_lines[0].received_qty, 10);
    let pid: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'SKU-001'", [], |row| {
            row.get(0)
        })
        .unwrap();
    let destination_qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = ?1",
            params![pid],
            |row| row.get(0),
        )
        .unwrap();
    // The source and destination are represented by the shared legacy
    // inventory table in this core test fixture. The net quantity is
    // unchanged after dispatch (50 - 10) and receipt (+4 + 6).
    assert_eq!(destination_qty, 50);
}

#[test]
fn receive_zero_qty_keeps_in_transit() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_user(&conn, "user-2");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 30);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();

    let transfer_lines = store(&conn).get_transfer_lines(&t.id).unwrap();

    // Receive 0 — no inventory increment, status stays in_transit
    let result = store(&conn)
        .receive_transfer(
            &t.id,
            "user-2",
            &[ReceivedLine {
                line_id: transfer_lines[0].id.clone(),
                received_qty: 0,
            }],
        )
        .unwrap();
    assert_eq!(result.status, "in_transit");

    // Verify received_qty was recorded as 0
    let lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    assert_eq!(lines[0].received_qty, 0);
}

#[test]
fn get_transfer_not_found_returns_none() {
    let conn = fresh();
    let result = store(&conn).get_transfer("nonexistent").unwrap();
    assert!(result.is_none());
}

#[test]
fn cancel_received_transfer_rejected() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_user(&conn, "user-2");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();

    let transfer_lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    store(&conn)
        .receive_transfer(
            &t.id,
            "user-2",
            &[ReceivedLine {
                line_id: transfer_lines[0].id.clone(),
                received_qty: 10,
            }],
        )
        .unwrap();

    let err = store(&conn).cancel_transfer(&t.id).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn send_already_in_transit_rejected() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();

    let err = store(&conn).send_transfer(&t.id).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn add_line_to_non_draft_transfer_rejected() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 100);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();

    let err = store(&conn)
        .add_transfer_line(&t.id, "SKU-001", "Widget", 5)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn transfer_full_lifecycle() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_user(&conn, "user-2");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 100);

    // Step 1: Create draft
    let lines = vec![make_line("SKU-001", "Widget", 20)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "lifecycle test", "user-1", &lines)
        .unwrap();
    assert_eq!(t.status, "draft");
    assert!(t.transfer_number.starts_with("TRF-"));

    // Step 2: Send → in_transit
    let sent = store(&conn).send_transfer(&t.id).unwrap();
    assert_eq!(sent.status, "in_transit");
    assert!(sent.sent_at.is_some());

    // Step 3: Receive full → received
    let transfer_lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    assert_eq!(transfer_lines[0].qty, 20);

    let received = store(&conn)
        .receive_transfer(
            &t.id,
            "user-2",
            &[ReceivedLine {
                line_id: transfer_lines[0].id.clone(),
                received_qty: 20,
            }],
        )
        .unwrap();
    assert_eq!(received.status, "received");
    assert!(received.received_at.is_some());
    assert_eq!(received.received_by.unwrap(), "user-2");

    // Verify received_qty persisted on the line
    let final_lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    assert_eq!(final_lines[0].received_qty, 20);
}

#[test]
fn cancel_in_transit_transfer() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();

    // Send first
    let sent = store(&conn).send_transfer(&t.id).unwrap();
    assert_eq!(sent.status, "in_transit");

    // Cancel while in_transit
    let cancelled = store(&conn).cancel_transfer(&t.id).unwrap();
    assert_eq!(cancelled.status, "cancelled");

    // Cancelling an in-transit transfer is a true reversal: the source
    // inventory returns to the pre-dispatch quantity exactly once.
    let pid: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'SKU-001'", [], |row| {
            row.get(0)
        })
        .unwrap();
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = ?1",
            params![pid],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(qty, 50);

    let second = store(&conn).cancel_transfer(&t.id).unwrap_err();
    assert!(matches!(second, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn receive_excess_stock_errors() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_user(&conn, "user-2");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();

    let transfer_lines = store(&conn).get_transfer_lines(&t.id).unwrap();

    // Try to receive 15 when only 10 were ordered
    let err = store(&conn)
        .receive_transfer(
            &t.id,
            "user-2",
            &[ReceivedLine {
                line_id: transfer_lines[0].id.clone(),
                received_qty: 15,
            }],
        )
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, message } if *field == "received_qty" && message.contains("15"))
    );

    // Transfer should still be in_transit (receive was rolled back)
    let after = store(&conn).get_transfer(&t.id).unwrap().unwrap();
    assert_eq!(after.status, "in_transit");
}

#[test]
fn cancel_nonexistent_transfer_errors() {
    let conn = fresh();
    let err = store(&conn).cancel_transfer("i-do-not-exist").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "stock_transfer"));
}

#[test]
fn receive_draft_transfer_rejected() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_user(&conn, "user-2");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 30);

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();

    // Transfer is still 'draft' — cannot receive
    let err = store(&conn)
        .receive_transfer(&t.id, "user-2", &[])
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, message } if *field == "status" && message.contains("draft"))
    );
}

// ── Extended error paths ─────────────────────────────────────────

#[test]
fn send_nonexistent_transfer_errors() {
    let conn = fresh();
    let err = store(&conn).send_transfer("nonexistent").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "stock_transfer"));
}

#[test]
fn receive_nonexistent_transfer_errors() {
    let conn = fresh();
    let err = store(&conn)
        .receive_transfer("nonexistent", "user-2", &[])
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "stock_transfer"));
}

#[test]
fn add_line_to_nonexistent_transfer_errors() {
    let conn = fresh();
    let err = store(&conn)
        .add_transfer_line("nonexistent", "SKU-001", "Widget", 5)
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "stock_transfer"));
}

#[test]
fn remove_nonexistent_line_errors() {
    let conn = fresh();
    let err = store(&conn)
        .remove_transfer_line("nonexistent-line")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "stock_transfer_line"));
}

#[test]
fn remove_line_from_sent_transfer_rejected() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &[])
        .unwrap();
    let line = store(&conn)
        .add_transfer_line(&t.id, "SKU-001", "Widget", 5)
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();

    let err = store(&conn).remove_transfer_line(&line.id).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn create_transfer_with_multiple_lines() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_product(&conn, "SKU-002", "Gadget");
    seed_inventory(&conn, "SKU-001", 100);
    seed_inventory(&conn, "SKU-002", 50);

    let lines = vec![
        make_line("SKU-001", "Widget", 10),
        make_line("SKU-002", "Gadget", 5),
    ];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "multi-line", "user-1", &lines)
        .unwrap();
    assert_eq!(t.status, "draft");

    let fetched_lines = store(&conn).get_transfer_lines(&t.id).unwrap();
    assert_eq!(fetched_lines.len(), 2);
    assert_eq!(fetched_lines[0].sku, "SKU-001");
    assert_eq!(fetched_lines[1].sku, "SKU-002");
}

#[test]
fn list_transfers_with_lines_by_status_batches_lines() {
    let conn = fresh();
    let s = store(&conn);
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_product(&conn, "SKU-002", "Gadget");
    seed_inventory(&conn, "SKU-001", 100);
    seed_inventory(&conn, "SKU-002", 50);

    // Two in-transit transfers (each with lines) and one draft transfer.
    let t1 = s
        .create_transfer(
            None,
            None,
            None,
            None,
            "",
            "user-1",
            &[
                make_line("SKU-001", "Widget", 10),
                make_line("SKU-002", "Gadget", 5),
            ],
        )
        .unwrap();
    s.send_transfer(&t1.id).unwrap();
    let t2 = s
        .create_transfer(
            None,
            None,
            None,
            None,
            "",
            "user-1",
            &[make_line("SKU-001", "Widget", 3)],
        )
        .unwrap();
    s.send_transfer(&t2.id).unwrap();
    let _t3 = s
        .create_transfer(None, None, None, None, "draft", "user-1", &[])
        .unwrap();

    let batched = s.list_transfers_with_lines_by_status("in_transit").unwrap();
    assert_eq!(batched.len(), 2, "only in-transit transfers are returned");

    let t1_batch = batched
        .iter()
        .find(|(t, _)| t.id == t1.id)
        .expect("transfer 1 present");
    assert_eq!(t1_batch.1.len(), 2, "both lines batched for transfer 1");
    assert_eq!(t1_batch.1[0].sku, "SKU-001");
    assert_eq!(t1_batch.1[1].sku, "SKU-002");

    let t2_batch = batched
        .iter()
        .find(|(t, _)| t.id == t2.id)
        .expect("transfer 2 present");
    assert_eq!(t2_batch.1.len(), 1);
    assert_eq!(t2_batch.1[0].qty, 3);
}

#[test]
fn list_transfers_with_lines_empty_status_is_empty() {
    let conn = fresh();
    let result = store(&conn)
        .list_transfers_with_lines_by_status("in_transit")
        .unwrap();
    assert!(result.is_empty());
}

#[test]
fn create_transfer_with_explicit_locations() {
    let conn = fresh();
    let s = store(&conn);
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 100);

    // Create inventory locations for FK compliance.
    let loc_wh_a_id = s
        .create_inventory_location("Warehouse A", "warehouse", "Main warehouse")
        .unwrap();
    let loc_store_b_id = s
        .create_inventory_location("Store B", "store", "Retail store B")
        .unwrap();

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = s
        .create_transfer(
            Some(&loc_wh_a_id),
            Some(&loc_store_b_id),
            None,
            None,
            "warehouse to store",
            "user-1",
            &lines,
        )
        .unwrap();

    let fetched = s.get_transfer(&t.id).unwrap().unwrap();
    assert_eq!(
        fetched.source_location,
        Some(loc_wh_a_id),
        "explicit source location should be preserved"
    );
    assert_eq!(
        fetched.destination_location,
        Some(loc_store_b_id),
        "explicit destination location should be preserved"
    );
}

// ── C18 P1.11: the guard read and its mutation share one transaction ──

/// The line INSERT joins an open transaction: rollback leaves no line, which is
/// what stops a line and its stock movement from being split.
#[test]
fn add_transfer_line_joins_a_caller_transaction() {
    let conn = fresh();
    let s = store(&conn);
    let t = s
        .create_transfer(None, None, None, None, "", "user-1", &[])
        .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    store(&conn)
        .add_transfer_line(&t.id, "SKU-1", "Widget", 3)
        .unwrap();
    tx.rollback().unwrap();

    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_transfer_lines WHERE transfer_id = ?1",
            params![t.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0, "a rolled-back caller must leave no transfer line");
}

/// The DELETE half joins too: a rollback must not have deleted the line.
#[test]
fn remove_transfer_line_joins_a_caller_transaction() {
    let conn = fresh();
    let s = store(&conn);
    let t = s
        .create_transfer(None, None, None, None, "", "user-1", &[])
        .unwrap();
    let line = s.add_transfer_line(&t.id, "SKU-1", "Widget", 3).unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    store(&conn).remove_transfer_line(&line.id).unwrap();
    tx.rollback().unwrap();

    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_transfer_lines WHERE id = ?1",
            params![line.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1, "a rolled-back caller must not have deleted the line");
}
/// An empty transfer must not be sendable — and if it is, `receive_transfer`
/// marks it `received` without a single unit having moved.
///
/// `receive_transfer` computes `all_received` as `COUNT(*) WHERE received_qty < qty`
/// over the transfer's lines. On a transfer with ZERO lines that count is 0, so
/// `all_received` is true, `has_any_received` is false, and `final_status` is
/// `received` — a completed transfer that moved nothing. Nothing in
/// `create_transfer` or `add_transfer_line` requires a line to exist, and
/// `send_transfer`'s `qty <= 0` guard is per-line and therefore vacuous here.
#[test]
fn an_empty_transfer_cannot_be_claimed_as_received() {
    let conn = fresh();
    let s = store(&conn);
    seed_user(&conn, "user-1");

    // No lines at all.
    let transfer = s
        .create_transfer(None, None, None, None, "", "user-1", &[])
        .unwrap();

    // The guard lives at SEND, because that is where the in-transit state is
    // created — a transfer can never reach `in_transit` empty, so no later step
    // has an empty one to mishandle.
    let err = s.send_transfer(&transfer.id).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field: "lines", .. }),
        "an empty transfer must be refused at send, got {err:?}",
    );

    // And the transfer stays a draft: the refused send must not have advanced it.
    let still = s.get_transfer(&transfer.id).unwrap().unwrap();
    assert_eq!(
        still.status, "draft",
        "a refused send must not move the lifecycle"
    );

    // The receive door is therefore unreachable for it.
    assert!(
        s.receive_transfer(&transfer.id, "user-1", &[]).is_err(),
        "an empty transfer must never be receivable",
    );
}

/// COR-19: the send path must route through the canonical per-location
/// writer (ADR-19 §3.1), not the legacy single-PK `inventory` table. The
/// observable proof is a `stock_summary` row at the SOURCE location plus a
/// `stock_movements` delta row — the two things the product-grid reader and
/// sale-time availability read. The module's `next:` claimed transfers still
/// wrote the legacy table only; this pin holds the corrected behaviour in
/// place so the claim cannot silently regress.
#[test]
fn send_transfer_writes_canonical_stock_summary_and_movement() {
    let conn = fresh();
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 50);

    let product_id: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'SKU-001'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let source_loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;

    let lines = vec![make_line("SKU-001", "Widget", 10)];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    // Draft creation must not move stock yet.
    let before: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(qty), 0) FROM stock_summary WHERE item_id = ?1",
            params![product_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(before, 0, "draft creation is inert");

    store(&conn).send_transfer(&t.id).unwrap();

    let canonical: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            params![product_id, source_loc],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        canonical, 40,
        "send must decrement the canonical per-location stock_summary, not only the legacy aggregate"
    );

    let movement: (i64, String) = conn
        .query_row(
            "SELECT delta, reason FROM stock_movements WHERE item_id = ?1 ORDER BY created_at DESC LIMIT 1",
            params![product_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        movement.0, -10,
        "the movement delta must be the negated line qty"
    );
    assert_eq!(movement.1, "stock_transfer_out");
}

#[test]
fn a_transfer_between_one_location_and_itself_is_refused() {
    // STOCK-TRANSFER-SAME-LOCATION-01: send deducts the source, receive credits
    // the destination — the same shelf twice — so the ledger reports a movement
    // that never happened while the stock is unchanged.
    let conn = fresh();
    let s = store(&conn);
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-001", "Widget");
    seed_inventory(&conn, "SKU-001", 100);
    // Both ends must be REAL locations or the FK refuses the row before the
    // same-location guard is even reached (which is how this test first failed).
    for loc in ["loc-a", "loc-b"] {
        conn.execute(
            "INSERT INTO inventory_locations (id, name, type, description) VALUES (?1, ?1, 'store', '')",
            rusqlite::params![loc],
        )
        .unwrap();
    }
    let lines = vec![make_line("SKU-001", "Widget", 10)];

    let err = s
        .create_transfer(
            Some("loc-a"),
            Some("loc-a"),
            None,
            None,
            "nowhere",
            "user-1",
            &lines,
        )
        .unwrap_err();
    match err {
        crate::error::CoreError::Validation { field, .. } => {
            assert_eq!(field, "destination_location");
        }
        other => panic!("expected a named refusal, got {other:?}"),
    }

    // Two different ends still create the transfer.
    let ok = s
        .create_transfer(
            Some("loc-a"),
            Some("loc-b"),
            None,
            None,
            "real move",
            "user-1",
            &lines,
        )
        .unwrap();
    assert_eq!(ok.status, "draft");
}

// ── Wave-2: transfer lifecycle refusals, insufficient stock, atomicity ──

fn wave2_seed(conn: &Connection) {
    seed_user(conn, "user-1");
    seed_product(conn, "SKU-001", "Widget");
    seed_inventory(conn, "SKU-001", 50);
}

fn wave2_qty(conn: &Connection, sku: &str) -> i64 {
    conn.query_row(
        "SELECT qty FROM inventory WHERE product_id = (SELECT id FROM products WHERE sku = ?1)",
        params![sku],
        |r| r.get(0),
    )
    .unwrap()
}

fn wave2_field(err: CoreError) -> &'static str {
    match err {
        CoreError::Validation { field, .. } => field,
        other => panic!("expected Validation, got {other:?}"),
    }
}

/// The create door must refuse a non-positive line quantity by name,
/// exactly as `add_transfer_line` and `send_transfer` already do. Before
/// this pin the schema CHECK was the only guard, so a keypad slip at
/// creation reached the operator as an opaque Db constraint error —
/// and a valid first line did not save the transfer from that fate.
#[test]
fn create_transfer_refuses_a_non_positive_line_quantity_by_name() {
    let conn = fresh();
    wave2_seed(&conn);
    for bad in [0, -3] {
        let lines = vec![
            make_line("SKU-001", "Widget", 10),
            make_line("SKU-001", "Widget", bad),
        ];
        let err = store(&conn)
            .create_transfer(None, None, None, None, "", "user-1", &lines)
            .unwrap_err();
        assert_eq!(wave2_field(err), "qty", "qty {bad}");
    }
    assert!(
        store(&conn).list_transfers().unwrap().is_empty(),
        "no header may survive a refused create"
    );
    let line_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_transfer_lines", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(line_rows, 0);
}

/// Header and lines are one unit: a failing line insert rolls the header
/// back, and a failing header insert stores no lines.
#[test]
fn create_transfer_is_atomic_across_header_and_lines() {
    let conn = fresh();
    wave2_seed(&conn);
    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_transfer_line BEFORE INSERT ON stock_transfer_lines
         WHEN NEW.sku = 'BOOM' BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();
    let lines = vec![
        make_line("SKU-001", "Widget", 10),
        make_line("BOOM", "Boom", 1),
    ];
    let err = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert!(
        store(&conn).list_transfers().unwrap().is_empty(),
        "the header must roll back with its lines"
    );

    conn.execute_batch("DROP TRIGGER wave2_fail_transfer_line;")
        .unwrap();
    let err = store(&conn)
        .create_transfer(
            Some("no-such-location"),
            None,
            None,
            None,
            "",
            "user-1",
            &lines[..1],
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "a missing source location is a storage refusal, got {err:?}"
    );
    assert!(store(&conn).list_transfers().unwrap().is_empty());
}

/// Send refusals roll the lifecycle claim back: an unknown product is
/// NotFound by SKU, and a stored non-positive quantity (written behind
/// the CHECK) is a named qty refusal. A pending transfer may still send.
#[test]
fn send_refusals_roll_back_the_claim_and_pending_may_send() {
    let conn = fresh();
    wave2_seed(&conn);
    let unknown = store(&conn)
        .create_transfer(
            None,
            None,
            None,
            None,
            "",
            "user-1",
            &[make_line("NO-SKU", "Ghost", 5)],
        )
        .unwrap();
    match store(&conn).send_transfer(&unknown.id).unwrap_err() {
        CoreError::NotFound { entity, id } => {
            assert_eq!(entity, "product");
            assert_eq!(id, "NO-SKU");
        }
        other => panic!("expected NotFound product, got {other:?}"),
    }
    assert_eq!(
        store(&conn)
            .get_transfer(&unknown.id)
            .unwrap()
            .unwrap()
            .status,
        "draft"
    );

    let zero = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &[])
        .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "INSERT INTO stock_transfer_lines (id, transfer_id, sku, product_name, qty, received_qty)
         VALUES ('l-zero', ?1, 'SKU-001', 'Widget', 0, 0)",
        params![zero.id],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    assert_eq!(
        wave2_field(store(&conn).send_transfer(&zero.id).unwrap_err()),
        "qty"
    );
    assert_eq!(
        store(&conn).get_transfer(&zero.id).unwrap().unwrap().status,
        "draft"
    );
    assert_eq!(
        wave2_qty(&conn, "SKU-001"),
        50,
        "a refused send moves no stock"
    );

    let pending = store(&conn)
        .create_transfer(
            None,
            None,
            None,
            None,
            "",
            "user-1",
            &[make_line("SKU-001", "Widget", 10)],
        )
        .unwrap();
    conn.execute(
        "UPDATE stock_transfers SET status = 'pending' WHERE id = ?1",
        params![pending.id],
    )
    .unwrap();
    assert_eq!(
        store(&conn).send_transfer(&pending.id).unwrap().status,
        "in_transit"
    );
}

/// Insufficient stock on the SECOND line rolls back the first line's
/// deduction, the claim, and every movement row.
#[test]
fn send_insufficient_stock_on_a_later_line_rolls_back_everything() {
    let conn = fresh();
    wave2_seed(&conn);
    seed_product(&conn, "SKU-002", "Gadget");
    seed_inventory(&conn, "SKU-002", 5);
    let lines = vec![
        make_line("SKU-001", "Widget", 10),
        make_line("SKU-002", "Gadget", 10),
    ];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();

    assert_eq!(
        wave2_field(store(&conn).send_transfer(&t.id).unwrap_err()),
        "qty"
    );
    assert_eq!(
        store(&conn).get_transfer(&t.id).unwrap().unwrap().status,
        "draft"
    );
    assert_eq!(
        wave2_qty(&conn, "SKU-001"),
        50,
        "the first deduction must roll back"
    );
    assert_eq!(wave2_qty(&conn, "SKU-002"), 5);
    let movements: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(movements, 0, "no movement may survive a refused send");
}

/// A storage failure inside the stock writer is passed through as Db
/// (not relabelled as insufficient stock) and still rolls the send back.
#[test]
fn send_storage_failure_is_db_and_rolls_back() {
    let conn = fresh();
    wave2_seed(&conn);
    let t = store(&conn)
        .create_transfer(
            None,
            None,
            None,
            None,
            "",
            "user-1",
            &[make_line("SKU-001", "Widget", 10)],
        )
        .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_movement BEFORE INSERT ON stock_movements
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();
    let err = store(&conn).send_transfer(&t.id).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(
        store(&conn).get_transfer(&t.id).unwrap().unwrap().status,
        "draft"
    );
    assert_eq!(wave2_qty(&conn, "SKU-001"), 50);
}

/// Receive quantities are monotonic and non-negative: going backwards
/// after a partial credit, or below zero, is refused by name and the
/// credited stock does not move.
#[test]
fn receive_refuses_negative_and_decreasing_quantities() {
    let conn = fresh();
    wave2_seed(&conn);
    let t = store(&conn)
        .create_transfer(
            None,
            None,
            None,
            None,
            "",
            "user-1",
            &[make_line("SKU-001", "Widget", 10)],
        )
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();
    let line_id = store(&conn).get_transfer_lines(&t.id).unwrap()[0]
        .id
        .clone();
    let receive = |qty: i64| {
        store(&conn).receive_transfer(
            &t.id,
            "user-1",
            &[ReceivedLine {
                line_id: line_id.clone(),
                received_qty: qty,
            }],
        )
    };

    assert_eq!(wave2_field(receive(-1).unwrap_err()), "received_qty");
    assert_eq!(receive(4).unwrap().status, "received_partial");
    assert_eq!(wave2_qty(&conn, "SKU-001"), 44, "50 - 10 sent + 4 received");
    assert_eq!(wave2_field(receive(3).unwrap_err()), "received_qty");
    assert_eq!(
        wave2_qty(&conn, "SKU-001"),
        44,
        "a decreasing receive must not un-credit stock"
    );
    assert_eq!(
        store(&conn).get_transfer_lines(&t.id).unwrap()[0].received_qty,
        4
    );
    assert_eq!(
        store(&conn).get_transfer(&t.id).unwrap().unwrap().status,
        "received_partial"
    );
}

/// A bogus line in a multi-line receive rolls back the valid line's
/// credit: the transfer stays in transit with nothing received.
#[test]
fn receive_with_a_bogus_line_rolls_back_the_valid_credit() {
    let conn = fresh();
    wave2_seed(&conn);
    seed_product(&conn, "SKU-002", "Gadget");
    seed_inventory(&conn, "SKU-002", 50);
    let lines = vec![
        make_line("SKU-001", "Widget", 10),
        make_line("SKU-002", "Gadget", 10),
    ];
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();
    let stored = store(&conn).get_transfer_lines(&t.id).unwrap();

    let err = store(&conn)
        .receive_transfer(
            &t.id,
            "user-1",
            &[
                ReceivedLine {
                    line_id: stored[0].id.clone(),
                    received_qty: 10,
                },
                ReceivedLine {
                    line_id: "no-such-line".into(),
                    received_qty: 10,
                },
            ],
        )
        .unwrap_err();
    // A bogus line id is a client addressing error: NotFound naming the
    // line, not a raw Db query-returned-no-rows fault (stk18d).
    assert!(
        matches!(&err, CoreError::NotFound { entity, id }
            if *entity == "stock_transfer_line" && id == "no-such-line"),
        "got {err:?}"
    );
    assert_eq!(
        store(&conn).get_transfer(&t.id).unwrap().unwrap().status,
        "in_transit"
    );
    for line in store(&conn).get_transfer_lines(&t.id).unwrap() {
        assert_eq!(
            line.received_qty, 0,
            "no line may keep a rolled-back receipt"
        );
    }
    assert_eq!(
        wave2_qty(&conn, "SKU-001"),
        40,
        "the first credit must roll back"
    );
    assert_eq!(wave2_qty(&conn, "SKU-002"), 40);
}

/// If the product vanishes after dispatch, both receive and cancel
/// refuse as NotFound by SKU and leave the transfer in transit —
/// neither may credit stock to a product that no longer exists.
#[test]
fn receive_and_cancel_refuse_when_the_product_vanished() {
    for door in ["receive", "cancel"] {
        let conn = fresh();
        wave2_seed(&conn);
        let t = store(&conn)
            .create_transfer(
                None,
                None,
                None,
                None,
                "",
                "user-1",
                &[make_line("SKU-001", "Widget", 10)],
            )
            .unwrap();
        store(&conn).send_transfer(&t.id).unwrap();
        let line_id = store(&conn).get_transfer_lines(&t.id).unwrap()[0]
            .id
            .clone();
        conn.execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM products WHERE sku = 'SKU-001'; PRAGMA foreign_keys = ON;")
            .unwrap();

        let err = if door == "receive" {
            store(&conn)
                .receive_transfer(
                    &t.id,
                    "user-1",
                    &[ReceivedLine {
                        line_id,
                        received_qty: 10,
                    }],
                )
                .unwrap_err()
        } else {
            store(&conn).cancel_transfer(&t.id).unwrap_err()
        };
        match err {
            CoreError::NotFound { entity, id } => {
                assert_eq!(entity, "product", "{door}");
                assert_eq!(id, "SKU-001", "{door}");
            }
            other => panic!("{door}: expected NotFound product, got {other:?}"),
        }
        assert_eq!(
            store(&conn).get_transfer(&t.id).unwrap().unwrap().status,
            "in_transit",
            "{door} must not move the lifecycle"
        );
    }
}

/// A partially received transfer cannot be cancelled: destination stock
/// was already credited, so cancellation would strand the reversal.
#[test]
fn cancel_received_partial_is_refused_and_stock_stays() {
    let conn = fresh();
    wave2_seed(&conn);
    let t = store(&conn)
        .create_transfer(
            None,
            None,
            None,
            None,
            "",
            "user-1",
            &[make_line("SKU-001", "Widget", 10)],
        )
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();
    let line_id = store(&conn).get_transfer_lines(&t.id).unwrap()[0]
        .id
        .clone();
    store(&conn)
        .receive_transfer(
            &t.id,
            "user-1",
            &[ReceivedLine {
                line_id,
                received_qty: 4,
            }],
        )
        .unwrap();

    assert_eq!(
        wave2_field(store(&conn).cancel_transfer(&t.id).unwrap_err()),
        "status"
    );
    assert_eq!(
        store(&conn).get_transfer(&t.id).unwrap().unwrap().status,
        "received_partial"
    );
    assert_eq!(wave2_qty(&conn, "SKU-001"), 44);
}

/// Lifecycle claims that update no row (a concurrent winner, modelled
/// by IGNORE triggers) refuse by name and roll their stock writes back,
/// on all three doors.
#[test]
fn lost_lifecycle_claims_refuse_and_roll_back() {
    // Send claim.
    let conn = fresh();
    wave2_seed(&conn);
    let t = store(&conn)
        .create_transfer(
            None,
            None,
            None,
            None,
            "",
            "user-1",
            &[make_line("SKU-001", "Widget", 10)],
        )
        .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER wave2_ignore_send BEFORE UPDATE OF status ON stock_transfers
         WHEN NEW.status = 'in_transit' BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    assert_eq!(
        wave2_field(store(&conn).send_transfer(&t.id).unwrap_err()),
        "status"
    );
    assert_eq!(wave2_qty(&conn, "SKU-001"), 50);
    conn.execute_batch("DROP TRIGGER wave2_ignore_send;")
        .unwrap();
    store(&conn).send_transfer(&t.id).unwrap();
    assert_eq!(wave2_qty(&conn, "SKU-001"), 40);

    // Receive claim: the credit must roll back with the lost claim.
    let line_id = store(&conn).get_transfer_lines(&t.id).unwrap()[0]
        .id
        .clone();
    conn.execute_batch(
        "CREATE TRIGGER wave2_ignore_receive BEFORE UPDATE OF status ON stock_transfers
         WHEN NEW.status IN ('received', 'received_partial') BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    let err = store(&conn)
        .receive_transfer(
            &t.id,
            "user-1",
            &[ReceivedLine {
                line_id: line_id.clone(),
                received_qty: 10,
            }],
        )
        .unwrap_err();
    assert_eq!(wave2_field(err), "status");
    assert_eq!(
        wave2_qty(&conn, "SKU-001"),
        40,
        "the receive credit must roll back"
    );
    assert_eq!(
        store(&conn).get_transfer_lines(&t.id).unwrap()[0].received_qty,
        0
    );
    conn.execute_batch("DROP TRIGGER wave2_ignore_receive;")
        .unwrap();

    // Cancel claim: the source restoration must roll back too.
    conn.execute_batch(
        "CREATE TRIGGER wave2_ignore_cancel BEFORE UPDATE OF status ON stock_transfers
         WHEN NEW.status = 'cancelled' BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    assert_eq!(
        wave2_field(store(&conn).cancel_transfer(&t.id).unwrap_err()),
        "status"
    );
    assert_eq!(
        wave2_qty(&conn, "SKU-001"),
        40,
        "the cancel reversal must roll back"
    );
    assert_eq!(
        store(&conn).get_transfer(&t.id).unwrap().unwrap().status,
        "in_transit"
    );
}

/// Line removal refuses an orphan line as a storage failure, and a
/// delete that removes no row as NotFound — never as silent success.
#[test]
fn remove_transfer_line_orphan_and_noop_delete_refuse() {
    let conn = fresh();
    wave2_seed(&conn);
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute(
        "INSERT INTO stock_transfer_lines (id, transfer_id, sku, product_name, qty, received_qty)
         VALUES ('l-orphan', 'no-transfer', 'SKU-001', 'Widget', 1, 0)",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    let err = store(&conn).remove_transfer_line("l-orphan").unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "an orphan line is not a missing line, got {err:?}"
    );

    let t = store(&conn)
        .create_transfer(
            None,
            None,
            None,
            None,
            "",
            "user-1",
            &[make_line("SKU-001", "Widget", 10)],
        )
        .unwrap();
    let line_id = store(&conn).get_transfer_lines(&t.id).unwrap()[0]
        .id
        .clone();
    conn.execute_batch(
        "CREATE TRIGGER wave2_ignore_line_delete BEFORE DELETE ON stock_transfer_lines
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    match store(&conn).remove_transfer_line(&line_id).unwrap_err() {
        CoreError::NotFound { entity, .. } => assert_eq!(entity, "stock_transfer_line"),
        other => panic!("expected NotFound stock_transfer_line, got {other:?}"),
    }
    assert_eq!(
        store(&conn).get_transfer_lines(&t.id).unwrap().len(),
        1,
        "the line is still there"
    );
}

/// A failing line insert on the add door stores nothing, and read
/// failures across the transfer surface are Db, never None/empty.
#[test]
fn transfer_write_and_read_failures_are_db() {
    let conn = fresh();
    wave2_seed(&conn);
    let t = store(&conn)
        .create_transfer(None, None, None, None, "", "user-1", &[])
        .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_add_line BEFORE INSERT ON stock_transfer_lines
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();
    assert!(matches!(
        store(&conn)
            .add_transfer_line(&t.id, "SKU-001", "Widget", 5)
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(store(&conn).get_transfer_lines(&t.id).unwrap().is_empty());
    conn.execute_batch("DROP TRIGGER wave2_fail_add_line;")
        .unwrap();

    // An unreadable stored status fails every lifecycle door as Db.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE stock_transfers SET status = x'00ff' WHERE id = ?1",
        params![t.id],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    assert!(matches!(
        store(&conn).send_transfer(&t.id).unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        store(&conn)
            .receive_transfer(&t.id, "user-1", &[])
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        store(&conn).cancel_transfer(&t.id).unwrap_err(),
        CoreError::Db(_)
    ));

    conn.execute_batch("DROP TABLE stock_transfer_lines;")
        .unwrap();
    assert!(matches!(
        store(&conn).get_transfer_lines(&t.id).unwrap_err(),
        CoreError::Db(_)
    ));
    conn.execute_batch("DROP TABLE stock_transfers;").unwrap();
    assert!(matches!(
        store(&conn).get_transfer(&t.id).unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        store(&conn).list_transfers().unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        store(&conn)
            .list_transfers_with_lines_by_status("draft")
            .unwrap_err(),
        CoreError::Db(_)
    ));
}

// ── Agent #3: stock-transfer conservation invariant ─────────────────────
//
// A transfer must neither create nor destroy stock: at every lifecycle
// stage, (source + destination + still-in-transit) equals the initial
// total, the movement ledger sums to the negative of what is still in
// transit, and every refusal leaves both locations, the lifecycle status,
// and the ledger exactly as they were. Existing pins cover single
// quantities on the legacy aggregate (both ends at the canonical default);
// these cover two real locations over a quantity table, partial receives,
// double-receive idempotency, and duplicate line entries in one receive
// call — the shapes a quantity-dependent or delta-recrediting regression
// would hide in.

fn agent3_seed(conn: &Connection, sku: &str, source_qty: i64, dest_qty: i64) {
    seed_user(conn, "user-1");
    seed_product(conn, sku, "Widget");
    for loc in ["loc-a", "loc-b"] {
        conn.execute(
            "INSERT INTO inventory_locations (id, name, type, description) \
             VALUES (?1, ?1, 'store', '')",
            params![loc],
        )
        .unwrap();
    }
    let pid: String = conn
        .query_row(
            "SELECT id FROM products WHERE sku = ?1",
            params![sku],
            |r| r.get(0),
        )
        .unwrap();
    for (loc, qty) in [("loc-a", source_qty), ("loc-b", dest_qty)] {
        conn.execute(
            "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, ?3)",
            params![pid, loc, qty],
        )
        .unwrap();
    }
}

fn agent3_loc_qty(conn: &Connection, sku: &str, loc: &str) -> i64 {
    conn.query_row(
        "SELECT COALESCE(SUM(qty), 0) FROM stock_summary \
         WHERE location_id = ?2 \
           AND item_id = (SELECT id FROM products WHERE sku = ?1)",
        params![sku, loc],
        |r| r.get(0),
    )
    .unwrap()
}

fn agent3_ledger_sum(conn: &Connection, sku: &str) -> i64 {
    conn.query_row(
        "SELECT COALESCE(SUM(delta), 0) FROM stock_movements \
         WHERE item_id = (SELECT id FROM products WHERE sku = ?1)",
        params![sku],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn transfer_conserves_stock_across_locations_over_a_quantity_table() {
    // (source, destination, transfer qty, first partial receive)
    let cases: [(i64, i64, i64, i64); 6] = [
        (10, 5, 10, 3),
        (7, 7, 7, 7),
        (100, 0, 1, 1),
        (3, 9, 2, 1),
        (50, 50, 50, 49),
        (1, 100, 1, 0),
    ];
    for (source, dest, qty, partial) in cases {
        let conn = fresh();
        let s = store(&conn);
        agent3_seed(&conn, "SKU-001", source, dest);
        let initial = source + dest;
        let ctx = format!("case source={source} dest={dest} qty={qty} partial={partial}");

        let t = s
            .create_transfer(
                Some("loc-a"),
                Some("loc-b"),
                None,
                None,
                "",
                "user-1",
                &[make_line("SKU-001", "Widget", qty)],
            )
            .unwrap();
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-a"),
            source,
            "{ctx}: draft inert (source)"
        );
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-b"),
            dest,
            "{ctx}: draft inert (dest)"
        );
        assert_eq!(
            agent3_ledger_sum(&conn, "SKU-001"),
            0,
            "{ctx}: draft writes no ledger"
        );

        s.send_transfer(&t.id).unwrap();
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-a"),
            source - qty,
            "{ctx}: send deducts source"
        );
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-b"),
            dest,
            "{ctx}: send leaves dest"
        );
        assert_eq!(
            agent3_ledger_sum(&conn, "SKU-001"),
            -qty,
            "{ctx}: ledger holds the in-transit qty"
        );

        let line_id = s.get_transfer_lines(&t.id).unwrap()[0].id.clone();
        let receive = |received_qty: i64| {
            s.receive_transfer(
                &t.id,
                "user-1",
                &[ReceivedLine {
                    line_id: line_id.clone(),
                    received_qty,
                }],
            )
        };

        if partial < qty {
            let after_partial = receive(partial).unwrap();
            assert_eq!(
                after_partial.status,
                if partial > 0 {
                    "received_partial"
                } else {
                    "in_transit"
                },
                "{ctx}: partial status"
            );
            assert_eq!(
                agent3_loc_qty(&conn, "SKU-001", "loc-b"),
                dest + partial,
                "{ctx}: partial credits dest"
            );
            assert_eq!(
                agent3_loc_qty(&conn, "SKU-001", "loc-a")
                    + agent3_loc_qty(&conn, "SKU-001", "loc-b"),
                initial - (qty - partial),
                "{ctx}: only the still-in-transit remainder is missing from the shelves"
            );
            assert_eq!(
                agent3_ledger_sum(&conn, "SKU-001"),
                -(qty - partial),
                "{ctx}: ledger after partial"
            );

            // Double-receive of the same cumulative quantity is a no-op,
            // never a second credit.
            receive(partial).unwrap();
            assert_eq!(
                agent3_loc_qty(&conn, "SKU-001", "loc-b"),
                dest + partial,
                "{ctx}: re-receive must not double-credit"
            );
            assert_eq!(
                agent3_ledger_sum(&conn, "SKU-001"),
                -(qty - partial),
                "{ctx}: re-receive writes no ledger"
            );
        }

        let done = receive(qty).unwrap();
        assert_eq!(done.status, "received", "{ctx}: full receive completes");
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-a"),
            source - qty,
            "{ctx}: final source"
        );
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-b"),
            dest + qty,
            "{ctx}: final dest"
        );
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-a") + agent3_loc_qty(&conn, "SKU-001", "loc-b"),
            initial,
            "{ctx}: total stock conserved"
        );
        assert_eq!(
            agent3_ledger_sum(&conn, "SKU-001"),
            0,
            "{ctx}: ledger nets to zero"
        );

        // A completed transfer cannot be received again.
        assert!(
            receive(qty).is_err(),
            "{ctx}: receive after received refused"
        );
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-b"),
            dest + qty,
            "{ctx}: refused re-receive credits nothing"
        );
    }
}

#[test]
fn duplicate_received_line_entries_cannot_double_credit() {
    let conn = fresh();
    let s = store(&conn);
    agent3_seed(&conn, "SKU-001", 10, 0);
    let t = s
        .create_transfer(
            Some("loc-a"),
            Some("loc-b"),
            None,
            None,
            "",
            "user-1",
            &[make_line("SKU-001", "Widget", 10)],
        )
        .unwrap();
    s.send_transfer(&t.id).unwrap();
    let line_id = s.get_transfer_lines(&t.id).unwrap()[0].id.clone();
    let entry = |received_qty: i64| ReceivedLine {
        line_id: line_id.clone(),
        received_qty,
    };

    // The same line twice in one call credits the cumulative quantity once.
    s.receive_transfer(&t.id, "user-1", &[entry(6), entry(6)])
        .unwrap();
    assert_eq!(
        agent3_loc_qty(&conn, "SKU-001", "loc-b"),
        6,
        "duplicate entries credit once"
    );
    assert_eq!(agent3_ledger_sum(&conn, "SKU-001"), -4);

    // A decreasing duplicate later in the call refuses the WHOLE call:
    // the earlier entry's credit in the same call must roll back too.
    assert!(
        s.receive_transfer(&t.id, "user-1", &[entry(10), entry(4)])
            .is_err(),
        "decreasing duplicate must refuse"
    );
    assert_eq!(
        agent3_loc_qty(&conn, "SKU-001", "loc-b"),
        6,
        "refused call credits nothing"
    );
    assert_eq!(s.get_transfer_lines(&t.id).unwrap()[0].received_qty, 6);
    assert_eq!(
        s.get_transfer(&t.id).unwrap().unwrap().status,
        "received_partial"
    );

    // Duplicated completion credits only the remaining delta.
    s.receive_transfer(&t.id, "user-1", &[entry(10), entry(10)])
        .unwrap();
    assert_eq!(agent3_loc_qty(&conn, "SKU-001", "loc-a"), 0);
    assert_eq!(agent3_loc_qty(&conn, "SKU-001", "loc-b"), 10);
    assert_eq!(agent3_ledger_sum(&conn, "SKU-001"), 0);
}

#[test]
fn transfer_send_refusals_leave_both_locations_and_ledger_untouched() {
    // Each line set must refuse at send with no stock movement at all:
    // a single over-quantity line, duplicate-SKU lines that only exceed
    // stock in sum, and a valid line followed by an unknown product
    // (the valid line's deduction must roll back with the refusal).
    let line_sets: Vec<Vec<StockTransferLine>> = vec![
        vec![make_line("SKU-001", "Widget", 6)],
        vec![
            make_line("SKU-001", "Widget", 4),
            make_line("SKU-001", "Widget", 4),
        ],
        vec![
            make_line("SKU-001", "Widget", 2),
            make_line("SKU-GHOST", "Ghost", 1),
        ],
    ];
    for lines in line_sets {
        let conn = fresh();
        let s = store(&conn);
        agent3_seed(&conn, "SKU-001", 5, 3);
        let t = s
            .create_transfer(
                Some("loc-a"),
                Some("loc-b"),
                None,
                None,
                "",
                "user-1",
                &lines,
            )
            .unwrap();
        assert!(
            s.send_transfer(&t.id).is_err(),
            "lines {lines:?} must refuse at send"
        );
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-a"),
            5,
            "source untouched on refusal"
        );
        assert_eq!(
            agent3_loc_qty(&conn, "SKU-001", "loc-b"),
            3,
            "destination untouched on refusal"
        );
        assert_eq!(
            agent3_ledger_sum(&conn, "SKU-001"),
            0,
            "no ledger rows on refusal"
        );
        assert_eq!(
            s.get_transfer(&t.id).unwrap().unwrap().status,
            "draft",
            "refused send must not claim the lifecycle"
        );
    }

    // An unknown destination location refuses creation and stores nothing.
    let conn = fresh();
    let s = store(&conn);
    agent3_seed(&conn, "SKU-001", 5, 3);
    assert!(
        s.create_transfer(
            Some("loc-a"),
            Some("loc-ghost"),
            None,
            None,
            "",
            "user-1",
            &[make_line("SKU-001", "Widget", 1)],
        )
        .is_err(),
        "unknown destination location must refuse"
    );
    let stored: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_transfers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, 0, "refused creation stores no transfer");
    assert_eq!(agent3_loc_qty(&conn, "SKU-001", "loc-a"), 5);
    assert_eq!(agent3_loc_qty(&conn, "SKU-001", "loc-b"), 3);
}

#[test]
fn a_transfer_resolving_to_the_same_location_is_refused() {
    // STOCK-TRANSFER-SAME-LOCATION-01 refuses two explicitly equal ends.
    // The same phantom is reachable by naming the canonical default
    // location on ONE end and leaving the other end to default to it:
    // send deducts and receive credits the same shelf while the ledger
    // reports a movement that never happened. Only the legacy
    // None/None pair may resolve to one location.
    let conn = fresh();
    let s = store(&conn);
    agent3_seed(&conn, "SKU-001", 5, 3);
    let canonical = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let lines = [make_line("SKU-001", "Widget", 1)];

    for (source, destination) in [(None, Some(canonical)), (Some(canonical), None)] {
        let err = s
            .create_transfer(source, destination, None, None, "", "user-1", &lines)
            .unwrap_err();
        match err {
            CoreError::Validation { field, .. } => assert_eq!(field, "destination_location"),
            other => panic!("expected a named refusal, got {other:?}"),
        }
    }
    let stored: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_transfers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, 0, "refused same-location creation stores nothing");

    // The legacy default pair still creates.
    let ok = s
        .create_transfer(None, None, None, None, "", "user-1", &lines)
        .unwrap();
    assert_eq!(ok.status, "draft");
}

// ── Agent #3: cancel-after-send conservation ───────────────────────────
//
// Cancelling must neither create nor destroy stock at either location:
// a draft cancel moves nothing, an in-transit cancel restores the source
// exactly once (duplicate-SKU lines included), a zero-quantity receive
// still leaves the transfer cancellable for the full dispatched qty, and
// a partially or fully received transfer refuses cancellation with both
// shelves and the ledger untouched. Every replay after a terminal state
// (double-cancel, send/receive after cancel, cancel after received) must
// refuse by name and move nothing — a replay that credited again would
// manufacture stock from a document that already settled.

#[test]
fn cancel_after_send_conserves_stock_across_locations_and_refuses_replays() {
    fn assert_status_refusal(err: CoreError, ctx: &str) {
        match err {
            CoreError::Validation { field, .. } => {
                assert_eq!(field, "status", "{ctx}: refusal must name the status");
            }
            other => panic!("{ctx}: expected Validation{{field: status}}, got {other:?}"),
        }
    }
    fn state(conn: &Connection, sku: &str) -> (i64, i64, i64) {
        (
            agent3_loc_qty(conn, sku, "loc-a"),
            agent3_loc_qty(conn, sku, "loc-b"),
            agent3_ledger_sum(conn, sku),
        )
    }

    // Draft cancel: nothing was dispatched, so nothing is restored, and
    // the cancelled document cannot be sent, received, or re-cancelled.
    {
        let conn = fresh();
        let s = store(&conn);
        agent3_seed(&conn, "SKU-001", 5, 3);
        let t = s
            .create_transfer(
                Some("loc-a"),
                Some("loc-b"),
                None,
                None,
                "",
                "user-1",
                &[make_line("SKU-001", "Widget", 5)],
            )
            .unwrap();
        let line_id = s.get_transfer_lines(&t.id).unwrap()[0].id.clone();
        assert_eq!(s.cancel_transfer(&t.id).unwrap().status, "cancelled");
        assert_eq!(state(&conn, "SKU-001"), (5, 3, 0), "draft cancel is inert");
        assert_status_refusal(s.cancel_transfer(&t.id).unwrap_err(), "double-cancel draft");
        assert_status_refusal(s.send_transfer(&t.id).unwrap_err(), "send after cancel");
        assert_status_refusal(
            s.receive_transfer(
                &t.id,
                "user-1",
                &[ReceivedLine {
                    line_id,
                    received_qty: 5,
                }],
            )
            .unwrap_err(),
            "receive after cancel",
        );
        assert_eq!(
            state(&conn, "SKU-001"),
            (5, 3, 0),
            "refused replays move no stock"
        );
    }

    // In-transit cancel with duplicate-SKU lines: the dispatched sum is
    // restored to the source exactly once; the destination never sees it.
    {
        let conn = fresh();
        let s = store(&conn);
        agent3_seed(&conn, "SKU-001", 10, 3);
        let t = s
            .create_transfer(
                Some("loc-a"),
                Some("loc-b"),
                None,
                None,
                "",
                "user-1",
                &[
                    make_line("SKU-001", "Widget", 4),
                    make_line("SKU-001", "Widget", 6),
                ],
            )
            .unwrap();
        s.send_transfer(&t.id).unwrap();
        assert_eq!(
            state(&conn, "SKU-001"),
            (0, 3, -10),
            "send deducts the duplicate-line sum from the source only"
        );
        let line_id = s.get_transfer_lines(&t.id).unwrap()[0].id.clone();
        assert_eq!(s.cancel_transfer(&t.id).unwrap().status, "cancelled");
        assert_eq!(
            state(&conn, "SKU-001"),
            (10, 3, 0),
            "cancel restores the full dispatched sum to the source"
        );
        assert_status_refusal(
            s.cancel_transfer(&t.id).unwrap_err(),
            "double-cancel in-transit",
        );
        assert_status_refusal(s.send_transfer(&t.id).unwrap_err(), "send after cancel");
        assert_status_refusal(
            s.receive_transfer(
                &t.id,
                "user-1",
                &[ReceivedLine {
                    line_id,
                    received_qty: 4,
                }],
            )
            .unwrap_err(),
            "receive after cancel",
        );
        assert_eq!(
            state(&conn, "SKU-001"),
            (10, 3, 0),
            "a second cancel must not credit the source again"
        );
    }

    // A zero-quantity receive credits nothing and leaves the transfer
    // in transit, so cancellation still restores the full dispatched qty.
    {
        let conn = fresh();
        let s = store(&conn);
        agent3_seed(&conn, "SKU-001", 7, 7);
        let t = s
            .create_transfer(
                Some("loc-a"),
                Some("loc-b"),
                None,
                None,
                "",
                "user-1",
                &[make_line("SKU-001", "Widget", 7)],
            )
            .unwrap();
        s.send_transfer(&t.id).unwrap();
        let line_id = s.get_transfer_lines(&t.id).unwrap()[0].id.clone();
        let zero = s
            .receive_transfer(
                &t.id,
                "user-1",
                &[ReceivedLine {
                    line_id,
                    received_qty: 0,
                }],
            )
            .unwrap();
        assert_eq!(zero.status, "in_transit");
        assert_eq!(state(&conn, "SKU-001"), (0, 7, -7), "zero receive is inert");
        assert_eq!(s.cancel_transfer(&t.id).unwrap().status, "cancelled");
        assert_eq!(
            state(&conn, "SKU-001"),
            (7, 7, 0),
            "cancel after a zero receive restores everything dispatched"
        );
    }

    // Partial receive: destination stock already exists, so cancellation
    // refuses and both shelves keep exactly what send/receive left; the
    // same holds once the transfer completes.
    {
        let conn = fresh();
        let s = store(&conn);
        agent3_seed(&conn, "SKU-001", 10, 0);
        let t = s
            .create_transfer(
                Some("loc-a"),
                Some("loc-b"),
                None,
                None,
                "",
                "user-1",
                &[make_line("SKU-001", "Widget", 10)],
            )
            .unwrap();
        s.send_transfer(&t.id).unwrap();
        let line_id = s.get_transfer_lines(&t.id).unwrap()[0].id.clone();
        let receive = |received_qty: i64| {
            s.receive_transfer(
                &t.id,
                "user-1",
                &[ReceivedLine {
                    line_id: line_id.clone(),
                    received_qty,
                }],
            )
        };
        assert_eq!(receive(4).unwrap().status, "received_partial");
        assert_eq!(state(&conn, "SKU-001"), (0, 4, -6));
        assert_status_refusal(
            s.cancel_transfer(&t.id).unwrap_err(),
            "cancel after partial receive",
        );
        assert_eq!(
            state(&conn, "SKU-001"),
            (0, 4, -6),
            "refused partial cancel must not also restore the source"
        );
        assert_eq!(
            s.get_transfer(&t.id).unwrap().unwrap().status,
            "received_partial"
        );
        assert_eq!(receive(10).unwrap().status, "received");
        assert_status_refusal(
            s.cancel_transfer(&t.id).unwrap_err(),
            "cancel after full receive",
        );
        assert_eq!(
            state(&conn, "SKU-001"),
            (0, 10, 0),
            "refused cancel after receipt moves nothing"
        );
    }
}

#[test]
fn cancel_multi_line_transfer_rolls_back_when_a_product_vanished() {
    // Failure injection on the cancel path: if one line's product has
    // vanished, the whole cancellation refuses — earlier lines must not
    // keep a restoration the document never settled — and a later retry
    // after the product returns restores each line exactly once.
    let conn = fresh();
    let s = store(&conn);
    agent3_seed(&conn, "SKU-001", 10, 0);
    seed_product(&conn, "SKU-002", "Gadget");
    let pid2: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'SKU-002'", [], |r| {
            r.get(0)
        })
        .unwrap();
    for (loc, qty) in [("loc-a", 3), ("loc-b", 0)] {
        conn.execute(
            "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, ?3)",
            params![pid2, loc, qty],
        )
        .unwrap();
    }
    let t = s
        .create_transfer(
            Some("loc-a"),
            Some("loc-b"),
            None,
            None,
            "",
            "user-1",
            &[
                make_line("SKU-001", "Widget", 4),
                make_line("SKU-002", "Gadget", 3),
            ],
        )
        .unwrap();
    s.send_transfer(&t.id).unwrap();
    assert_eq!(agent3_loc_qty(&conn, "SKU-001", "loc-a"), 6);
    assert_eq!(agent3_ledger_sum(&conn, "SKU-001"), -4);

    conn.execute_batch(
        "PRAGMA foreign_keys = OFF; \
         DELETE FROM products WHERE sku = 'SKU-002'; \
         PRAGMA foreign_keys = ON;",
    )
    .unwrap();
    match s.cancel_transfer(&t.id).unwrap_err() {
        CoreError::NotFound { entity, id } => {
            assert_eq!(entity, "product");
            assert_eq!(id, "SKU-002");
        }
        other => panic!("expected NotFound product SKU-002, got {other:?}"),
    }
    assert_eq!(
        s.get_transfer(&t.id).unwrap().unwrap().status,
        "in_transit",
        "a refused cancel must not move the lifecycle"
    );
    assert_eq!(
        agent3_loc_qty(&conn, "SKU-001", "loc-a"),
        6,
        "the surviving line keeps no partial restoration"
    );
    assert_eq!(agent3_loc_qty(&conn, "SKU-001", "loc-b"), 0);
    assert_eq!(
        agent3_ledger_sum(&conn, "SKU-001"),
        -4,
        "the refused cancel writes no ledger row"
    );

    // The product returns (same identity): the retry settles the cancel
    // and restores both lines once — not twice for the line the failed
    // attempt may have reached first.
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) \
         VALUES (?1, 'SKU-002', 'Gadget', 1000, 'USD', \
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![pid2],
    )
    .unwrap();
    assert_eq!(s.cancel_transfer(&t.id).unwrap().status, "cancelled");
    assert_eq!(agent3_loc_qty(&conn, "SKU-001", "loc-a"), 10);
    assert_eq!(agent3_loc_qty(&conn, "SKU-001", "loc-b"), 0);
    assert_eq!(agent3_ledger_sum(&conn, "SKU-001"), 0);
    assert_eq!(agent3_loc_qty(&conn, "SKU-002", "loc-a"), 3);
    assert_eq!(agent3_loc_qty(&conn, "SKU-002", "loc-b"), 0);
    assert_eq!(agent3_ledger_sum(&conn, "SKU-002"), 0);
}
