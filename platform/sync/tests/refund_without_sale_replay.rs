//! A refund applied on a terminal that does NOT hold the sale must credit stock
//! exactly once, however often the queue re-delivers it.
//!
//! `refunds.sale_id` is a real FK to `sales(id)`, so the absent-sale branch of
//! the `refund_sale` arm cannot write the refund ROW the dispatch's
//! `refund_already_applied` probe keys on. It credited stock from the payload
//! and returned, leaving no durable trace — so a re-delivery re-credited the
//! units: measured 2 → 4 on the second apply. That window is reachable without
//! any bug in the queue: the receipt is written after the effect commits, and a
//! crash between the two re-delivers the page on the next run.
//!
//! The receipt this branch owes is the C3 effect ledger
//! (`sync_applied_items.effect_key`, UNIQUE and NULL-tolerant), written in the
//! same transaction as the credit.

use kasirmu_core::{Store, migrations};
use platform_sync::queue::SyncQueue;

const SALE_ABSENT: &str = "sale-absent";

fn payload(refund_id: &str) -> String {
    format!(
        r#"{{"id":"{refund_id}","sale_id":"{SALE_ABSENT}","total_minor":1000,"currency":"IDR",
            "reason":"customer returned one unit","note":"","processed_by":"u1",
            "created_at":"2026-12-22T11:00:00Z",
            "lines":[{{"id":"rl-1","sale_line_id":"sl-1","sku":"P1","qty":2,
                       "unit_minor":500,"line_minor":1000,"currency":"IDR",
                       "created_at":"2026-12-22T11:00:00Z"}}]}}"#
    )
}

/// A migrated DB holding the product but NOT the sale — the topology a peer
/// terminal sees when a refund's sale never replicated to it.
fn setup() -> rusqlite::Connection {
    let conn = migrations::fresh_db();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency) VALUES ('P1','P1','Widget',500,'IDR')",
        [],
    )
    .unwrap();
    conn
}

/// Build a `refund_sale` queue item (the payload `payload()` already returns).
struct SyncQueueItem;

impl SyncQueueItem {
    fn refund(id: &str, refund_id: &str) -> kasirmu_core::offline::OfflineQueueItem {
        kasirmu_core::offline::OfflineQueueItem {
            id: id.to_string(),
            action: "refund_sale".into(),
            payload: payload(refund_id),
            status: kasirmu_core::offline::OfflineQueueStatus::Pending,
            retry_count: 0,
            last_error: None,
            tenant_id: "default".into(),
            created_at: "2026-12-22T11:00:00Z".into(),
            synced_at: None,
            priority: kasirmu_core::offline::SyncPriority::Critical,
            origin_terminal_id: None,
            sale_id: Some(SALE_ABSENT.to_string()),
            v: 1,
        }
    }
}

fn stock(conn: &rusqlite::Connection) -> i64 {
    conn.query_row(
        "SELECT COALESCE(SUM(qty),0) FROM stock_summary WHERE item_id = 'P1'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn a_redelivered_refund_credits_stock_once() {
    let conn = setup();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    queue
        .enqueue(&store, "refund_sale", &payload("ref-9"))
        .unwrap();
    let item = queue.list_pending(&store).unwrap().remove(0);

    queue.apply_remote_atomic(&store, &item).unwrap();
    assert_eq!(
        stock(&conn),
        2,
        "the first apply must credit the refunded units"
    );

    // The crash window: the effect committed, the receipt did not advance.
    queue.apply_remote_atomic(&store, &item).unwrap();
    assert_eq!(
        stock(&conn),
        2,
        "REFUND-ABSENT-SALE-REPLAY-01: a re-delivery must not credit the units \
         a second time"
    );
}

#[test]
fn a_different_item_carrying_the_same_refund_is_refused_too() {
    // The receipt names the REFUND, not the queue item: two items carrying one
    // refund are one effect, and the item id would let the second through.
    let conn = setup();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    queue
        .enqueue(&store, "refund_sale", &payload("ref-9"))
        .unwrap();
    queue
        .enqueue(&store, "refund_sale", &payload("ref-9"))
        .unwrap();
    let items = queue.list_pending(&store).unwrap();
    assert_eq!(items.len(), 2, "the queue keeps both deliveries pending");

    queue.apply_remote_atomic(&store, &items[0]).unwrap();
    queue.apply_remote_atomic(&store, &items[1]).unwrap();
    assert_eq!(
        stock(&conn),
        2,
        "the second delivery carries the same refund, so the effect ledger must \
         refuse it"
    );
}

#[test]
fn a_duplicate_effect_is_skipped_but_still_receipted() {
    // Same refund, a DIFFERENT queue item: the C3 effect key recognises the
    // duplicate and the mutation is skipped. The skip must still leave a
    // delivery receipt — without one the item is re-pulled forever.
    let conn = setup();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let a = SyncQueueItem::refund("it-a", "ref-9");
    let b = SyncQueueItem::refund("it-b", "ref-9");

    assert!(
        queue.apply_remote_atomic(&store, &a).unwrap(),
        "first delivery applies"
    );
    assert!(
        !queue.apply_remote_atomic(&store, &b).unwrap(),
        "the same refund under a new item id is the same effect and must be skipped"
    );
    assert_eq!(stock(&conn), 2, "the duplicate must not credit again");

    let receipts: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE item_id IN ('it-a','it-b')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        receipts, 2,
        "the skipped duplicate needs its own delivery receipt, or every page \
         re-delivers it"
    );
}
