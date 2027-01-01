//! The effects an applied (sync) refund has on a terminal that HOLDS the sale:
//! stock credited, loyalty award reversed proportionally, lifetime spend
//! reversed — each exactly once.
//!
//! The `refund_sale` dispatch is idempotent on the refund's own row, so a
//! re-delivery must be a no-op. These tests measure the three numbers the
//! refund moves; before them the applier's effect layer had no test at all
//! (only its audit row did, in `refund_audit_chain.rs`).

use kasirmu_core::{Store, migrations};
use platform_sync::queue::SyncQueue;

/// A migrated DB with one IDR sale: 1000 total, customer C1 who has paid 1000
/// lifetime and already earned the 100 points the sale granted.
fn setup() -> rusqlite::Connection {
    let conn = migrations::fresh_db();
    conn.execute_batch(
        "
        INSERT INTO customers (id, name, total_spent_minor) VALUES ('C1','Ada',1000);
        INSERT INTO products (id, sku, name, price_minor, currency) VALUES ('P1','P1','Widget',200,'IDR');
        INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, subtotal_minor, tax_total_minor, created_at, updated_at, customer_id)
            VALUES ('sale-1','u1','completed',1000,'cash','IDR',2,1000,0,'2026-12-22T10:00:00Z','2026-12-22T10:00:00Z','C1');
        INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points) VALUES ('acc-1','C1',100,100);
        INSERT INTO loyalty_transactions (id, account_id, sale_id, points, txn_type, description, created_at)
            VALUES ('lt-1','acc-1','sale-1',100,'earn','sale earn','2026-12-22T10:00:00Z');
        ",
    )
    .unwrap();
    conn
}

fn payload(refund_id: &str, total_minor: i64, qty: i64) -> String {
    format!(
        r#"{{"id":"{refund_id}","sale_id":"sale-1","total_minor":{total_minor},"currency":"IDR",
            "reason":"customer return","note":"","processed_by":"u1",
            "created_at":"2026-12-22T11:00:00Z",
            "lines":[{{"id":"{refund_id}-l","sale_line_id":"sl-1","sku":"P1","qty":{qty},
                       "unit_minor":200,"line_minor":{total_minor},"currency":"IDR",
                       "created_at":"2026-12-22T11:00:00Z"}}]}}"#
    )
}

/// Enqueue one refund and apply THAT item — the queue keeps every previous
/// item pending, so `remove(0)` would re-apply the oldest one.
fn apply(store: &Store<'_>, queue: &SyncQueue, payload: &str) {
    let enqueued = queue.enqueue(store, "refund_sale", payload).unwrap();
    let item = queue
        .list_pending(store)
        .unwrap()
        .into_iter()
        .find(|i| i.id == enqueued.id)
        .expect("the enqueued item must be pending");
    queue.apply_remote_atomic(store, &item).unwrap();
}

/// (stock units, loyalty points, lifetime spend in minor)
fn effects(conn: &rusqlite::Connection) -> (i64, i64, i64) {
    let stock = conn
        .query_row(
            "SELECT COALESCE(SUM(qty),0) FROM stock_summary WHERE item_id = 'P1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let points = conn
        .query_row(
            "SELECT points FROM loyalty_accounts WHERE id = 'acc-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let spent = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'C1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    (stock, points, spent)
}

#[test]
fn a_sale_held_refund_reverses_stock_loyalty_and_spend_once() {
    let conn = setup();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    assert_eq!(effects(&conn), (0, 100, 1000));

    // 400 of a 1000 sale = 40% of the 100-point award, and 400 off the spend.
    apply(&store, &queue, &payload("ref-1", 400, 2));
    assert_eq!(
        effects(&conn),
        (2, 60, 600),
        "stock +2 units, 40 points reversed (round-half-up), spend 1000 -> 600"
    );

    // The receipt is the refunds row, so a re-delivery must move nothing.
    apply(&store, &queue, &payload("ref-1", 400, 2));
    assert_eq!(
        effects(&conn),
        (2, 60, 600),
        "REFUND-ABSENT-SALE-REPLAY-01's sibling check: a sale-held refund must \
         not apply its effects twice"
    );
}

#[test]
fn two_partial_refunds_reverse_the_award_and_the_spend_exactly() {
    let conn = setup();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    apply(&store, &queue, &payload("ref-a", 400, 2));
    apply(&store, &queue, &payload("ref-b", 600, 3));

    // 40 + 60 points, 400 + 600 spend, 2 + 3 units. The cap is the award, so
    // the second reversal is 60 and not the same 100 again.
    assert_eq!(
        effects(&conn),
        (5, 0, 0),
        "the two halves of a full refund must reverse 100 points and 1000 spend \
         between them, not repeat the proportion against the remaining award"
    );
}

#[test]
fn a_refund_beyond_the_sale_total_cannot_drive_the_counters_negative() {
    // Since the money cap is re-derived on arrival, an over-sized refund is
    // REFUSED before it touches any counter — nothing to clamp. This test used
    // to assert the clamp because the applier trusted the wire; the refusal is
    // the stronger guarantee the class now carries.
    let conn = setup();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    apply(&store, &queue, &payload("ref-a", 400, 2));
    let before = effects(&conn);

    let enqueued = queue
        .enqueue(&store, "refund_sale", &payload("ref-over", 5000, 1))
        .unwrap();
    let item = queue
        .list_pending(&store)
        .unwrap()
        .into_iter()
        .find(|i| i.id == enqueued.id)
        .expect("the enqueued item must be pending");
    let err = queue
        .apply_remote_atomic(&store, &item)
        .expect_err("a refund beyond the refundable balance must be refused");
    let text = format!("{err:?}");
    assert!(
        text.contains("field: \"total\""),
        "the refusal must name the refundable balance, got: {text}"
    );
    assert_eq!(effects(&conn), before, "a refused refund moves no counter");
}

/// REFUND-DOES-NOT-REDUCE-KASBON-01, sync half: the originator now shrinks the
/// receivable a credit sale was bought on, but the applier carried every other
/// originator guard and not this effect — so the terminal that received the
/// refund kept charging the customer for goods that had come back.
#[test]
fn applying_a_refund_shrinks_the_receivable_the_sale_was_bought_on() {
    let conn = setup();
    conn.execute_batch(
        "INSERT INTO receivables (id, tenant_id, customer_id, sale_id, source, reference,
                                  amount_minor, paid_minor, currency, status)
           VALUES ('recv-sync', 'default', 'C1', 'sale-1', 'pos', 'KASBON-1',
                   1000, 0, 'IDR', 'open');",
    )
    .unwrap();

    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    apply(&store, &queue, &payload("ref-sync", 400, 1));

    let (amount, status): (i64, String) = conn
        .query_row(
            "SELECT amount_minor, status FROM receivables WHERE id = 'recv-sync'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        amount, 600,
        "the refunded 400 must come off the debt on this terminal too"
    );
    assert_eq!(status, "open");
}

/// KDS-SYNC-NEVER-CANCELLED-01: the originator cancels the kitchen's tickets when
/// every line has come back, but the applier replayed no such effect and its comment
/// claimed the daemon's KDS path did it — `rg kds platform/sync/src` found nothing.
/// A peer terminal therefore kept cooking a fully returned order.
#[test]
fn applying_a_complete_refund_cancels_the_peer_terminals_kds_ticket() {
    let conn = setup();
    conn.execute_batch(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
           VALUES ('sl-1', 'sale-1', 'P1', 2, 500, 1000, 'IDR', 1);
         INSERT INTO kds_orders (id, sale_id, status, items_summary, item_count)
           VALUES ('kds-1', 'sale-1', 'preparing', '2 x P1', 2);",
    )
    .unwrap();

    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    // Refund both sold units: a COMPLETE return by quantity.
    apply(&store, &queue, &payload("ref-kds", 400, 2));

    let status: String = conn
        .query_row(
            "SELECT status FROM kds_orders WHERE id = 'kds-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        status, "cancelled",
        "the received terminal must stop cooking a fully returned order"
    );
}
