//! The operator recovery loop, end to end: poison item → quarantine → fix the
//! data → requeue → the next pull re-applies it.
//!
//! The requeue API was only ever asserted at the row level. What an operator
//! actually does is: clear the quarantine, which must ALSO rewind the durable
//! anchor (or the fixed item is below the watermark and never fetched again),
//! and then confirm the effect landed on the second delivery.

use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus, SyncPriority};
use kasirmu_core::{Store, migrations};
use platform_sync::queue::SyncQueue;

fn sale_item(id: &str) -> OfflineQueueItem {
    OfflineQueueItem {
        id: id.into(),
        action: "complete_sale".into(),
        payload: r#"{"sale_id":"sale-1","line_items":[{"sku":"LATE","qty":3}]}"#.into(),
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        tenant_id: "default".into(),
        created_at: "2026-12-22T11:00:00Z".into(),
        synced_at: None,
        priority: SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

#[test]
fn a_requeued_item_is_re_delivered_and_lands_after_the_data_is_fixed() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let item = sale_item("late-sale");
    // The anchor is somewhere past the item — the state an operator finds when
    // they see the quarantine in the dashboard.
    store
        .set_sync_pull_state(Some("2026-12-22T12:00:00.000Z"), Some("cursor-9"))
        .unwrap();

    // 1. The item DEFERS while its SKU does not exist yet (out-of-order
    //    audit 2026-12-25): a missing product is a causal-ordering fact,
    //    so it keeps the three-attempt budget instead of quarantining on
    //    the first failure. The product never arrives in this window, so
    //    the third failure dead-letters — the quarantine an operator
    //    finds in the dashboard.
    for attempt in 1..=2 {
        assert!(queue.apply_remote_atomic(&store, &item).is_err());
        assert!(
            !store.is_remote_failure_dead_lettered(&item.id).unwrap(),
            "attempt {attempt}: a missing SKU defers, it does not quarantine yet"
        );
    }
    assert!(queue.apply_remote_atomic(&store, &item).is_err());
    assert!(
        store.is_remote_failure_dead_lettered(&item.id).unwrap(),
        "a product that never arrives dead-letters after the three-attempt budget"
    );

    // 2. Requeuing rewinds the anchor so the fixed item is inside the next pull.
    store.requeue_remote_failure(&item.id).unwrap();
    assert!(!store.is_remote_failure_dead_lettered(&item.id).unwrap());
    let state = store.get_sync_pull_state().unwrap();
    assert_eq!(
        (state.since, state.cursor),
        (None, None),
        "requeue must rewind BOTH dimensions, or a cursor-based pull skips the item"
    );

    // 2b. The requeue rewinds to a FULL re-pull, so an item that already
    // applied must be absorbed by its receipt — the safety claim the requeue
    // comment makes. Apply one before the rewind and replay it after.
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency)
             VALUES ('coffee', 'COFFEE', 'Coffee', 350, 'USD')",
        [],
    )
    .unwrap();
    let mut already = sale_item("already-applied");
    already.action = "stock.adjusted".into();
    already.payload = r#"{"sku":"COFFEE","delta":5}"#.into();
    assert!(queue.apply_remote_atomic(&store, &already).unwrap());
    assert!(
        !queue.apply_remote_atomic(&store, &already).unwrap(),
        "the receipt must absorb a replay after the anchor rewind"
    );
    let coffee: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(qty),0) FROM inventory WHERE product_id='coffee'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        coffee, 5,
        "a replayed receipt must not apply the delta twice"
    );

    // 3. Fix the data the operator was warned about, then re-deliver.
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency)
             VALUES ('late', 'LATE', 'Late Product', 500, 'IDR');
         INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('late', 5, '2026-12-22T11:00:00.000Z');",
    )
    .unwrap();
    let applied = queue
        .apply_remote_atomic(&store, &item)
        .expect("fixed item must apply");
    assert!(applied, "the re-delivered item must actually apply");

    // 4. The effect landed once, the quarantine is gone, and the receipt exists
    //    so a third delivery cannot duplicate the deduction.
    let stock: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(qty),0) FROM inventory WHERE product_id='late'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stock, 2,
        "the re-delivered sale deducts its 3 units once, from 5"
    );
    let failures: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_remote_failures WHERE item_id=?1",
            ["late-sale"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(failures, 0, "an applied item clears its failure row");
    assert!(
        !queue.apply_remote_atomic(&store, &item).unwrap(),
        "receipt prevents a third application"
    );
    let stock: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(qty),0) FROM inventory WHERE product_id='late'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 2, "a re-re-delivered item must not deduct twice");
}

#[test]
fn requeue_refuses_an_item_that_is_not_quarantined() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    store
        .set_sync_pull_state(Some("2026-12-22T12:00:00.000Z"), Some("cursor-9"))
        .unwrap();

    let err = store.requeue_remote_failure("never-seen").unwrap_err();
    assert!(matches!(
        err,
        kasirmu_core::error::CoreError::NotFound { .. }
    ));
    let state = store.get_sync_pull_state().unwrap();
    assert_eq!(
        (state.since.as_deref(), state.cursor.as_deref()),
        (Some("2026-12-22T12:00:00.000Z"), Some("cursor-9")),
        "a refused requeue must not rewind the anchor (operator would get a surprise full re-pull)"
    );
}
