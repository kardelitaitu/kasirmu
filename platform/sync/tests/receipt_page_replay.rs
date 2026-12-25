//! A pulled page can be re-delivered whole (a crash between applying the page
//! and durably advancing the pull cursor replays it), so the receipt ledger is
//! what stops the replay from being a second effect. This pins the property at
//! PAGE level rather than per action: every item in the page is receipted in
//! the same transaction as its mutation, a replayed page applies nothing, and
//! the stock deduction exists exactly once.

use kasirmu_core::Store;
use kasirmu_core::migrations;
use kasirmu_core::offline::OfflineQueueItem;
use platform_sync::queue::SyncQueue;

fn sale_item(id: &str, sale_id: &str, sku: &str, qty: i64) -> OfflineQueueItem {
    OfflineQueueItem {
        id: id.to_string(),
        action: "complete_sale".into(),
        payload: format!(
            r#"{{"sale_id":"{sale_id}","line_items":[{{"sku":"{sku}","qty":{qty}}}]}}"#
        ),
        status: kasirmu_core::offline::OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        tenant_id: "default".into(),
        created_at: "2026-12-22T11:00:00Z".into(),
        synced_at: None,
        priority: kasirmu_core::offline::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

fn qty(conn: &rusqlite::Connection) -> i64 {
    conn.query_row("SELECT qty FROM inventory", [], |r| r.get(0))
        .unwrap()
}

fn receipts(conn: &rusqlite::Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM sync_applied_items", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn a_replayed_page_applies_nothing_and_deducts_once() {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store
            .conn()
            .execute_batch(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
                   VALUES ('p1','COFFEE','Coffee',350,'USD','2025-01-01T00:00:00.000Z','2025-01-01T00:00:00.000Z');
                 INSERT INTO inventory (product_id, qty, updated_at)
                   VALUES ('p1', 50, '2025-01-01T00:00:00.000Z');",
            )
            .unwrap();
    }
    let queue = SyncQueue::new();
    let page = [
        sale_item("it-a", "sale-a", "COFFEE", 2),
        sale_item("it-b", "sale-b", "COFFEE", 3),
    ];

    // First delivery: both items applied, both receipted in the same commit.
    {
        let store = Store::new(&conn);
        for item in &page {
            assert!(
                queue.apply_remote_atomic(&store, item).unwrap(),
                "first delivery must apply {}",
                item.id
            );
        }
    }
    assert_eq!(qty(&conn), 45, "2 + 3 deducted from 50");
    assert_eq!(receipts(&conn), 2, "each item leaves its receipt");

    // The page is re-delivered (crash before the cursor advanced): the same
    // rows arrive again with their original ids.
    {
        let store = Store::new(&conn);
        for item in &page {
            assert!(
                !queue.apply_remote_atomic(&store, item).unwrap(),
                "a replayed page must skip {}",
                item.id
            );
        }
    }
    assert_eq!(
        qty(&conn),
        45,
        "a page replay must not deduct the quantities a second time"
    );
    assert_eq!(receipts(&conn), 2, "skips must not add receipts");
}
