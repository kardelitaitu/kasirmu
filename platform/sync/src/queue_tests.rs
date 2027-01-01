//! Unit tests for the sync queue (`queue.rs`): pending/all listing,
//! enqueue + dedup, mark synced/failed, status summary, last-synced
//! timestamp, conflict resolution application, the atomic remote-apply
//! pipeline (SYNC-01 receipts, quarantine gate, dead-letter retry
//! budget), CRDT merge consumption (SYNC-05), settings delta writes
//! (SYNC-10), and the deprecated non-atomic `apply_remote` mirror.
//! Extracted from the inline `mod tests` in `queue.rs` (F-018).

use super::*;
use kasirmu_core::migrations;
use rusqlite::Connection;

/// A `Store` over a caller-owned connection.
///
/// This used to `Box::leak` one `fresh_db()` per call purely to manufacture a
/// `'static` lifetime. `Store<'a>` borrows its connection for any `'a`, so the
/// caller can own it and nothing needs `'static`. The leak kept ~2 MiB of
/// SQLite alive for the life of the binary at each of the 77 call sites below
/// — ~156 MiB held and never released, and a pattern five other test files
/// copied. (O-T03.)
fn setup_store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

#[test]
fn queue_empty_pending() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let pending = queue.list_pending(&store).unwrap();
    assert!(pending.is_empty());
}

#[test]
fn queue_enqueue_and_list() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item = queue
        .enqueue(&store, "complete_sale", r#"{"sale_id":"s1"}"#)
        .unwrap();
    assert_eq!(item.action, "complete_sale");

    let pending = queue.list_pending(&store).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, item.id);
}

#[test]
fn queue_mark_synced() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item = queue.enqueue(&store, "test", "{}").unwrap();
    queue.mark_synced(&store, &item.id).unwrap();

    let pending = queue.list_pending(&store).unwrap();
    assert!(pending.is_empty());
}

#[test]
fn queue_mark_failed() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item = queue.enqueue(&store, "test", "{}").unwrap();
    queue
        .mark_failed(&store, &item.id, "network error")
        .unwrap();

    let all = queue.list_all(&store).unwrap();
    assert_eq!(all[0].status, OfflineQueueStatus::Failed);
}

#[test]
fn queue_last_synced_at_none() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    assert!(queue.last_synced_at(&store).unwrap().is_none());
}

#[test]
fn queue_last_synced_at_after_sync() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item = queue.enqueue(&store, "test", "{}").unwrap();
    queue.mark_synced(&store, &item.id).unwrap();
    assert!(queue.last_synced_at(&store).unwrap().is_some());
}

#[test]
fn queue_delete_removes_item() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item = queue.enqueue(&store, "test", "{}").unwrap();
    queue.delete(&store, &item.id).unwrap();
    let all = queue.list_all(&store).unwrap();
    assert!(all.is_empty());
}

#[test]
fn queue_delete_nonexistent_does_not_error() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let result = queue.delete(&store, "nonexistent-id");
    assert!(result.is_ok());
}

#[test]
fn queue_pending_count() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    assert_eq!(queue.pending_count(&store).unwrap(), 0);

    queue.enqueue(&store, "a", "{}").unwrap();
    queue.enqueue(&store, "b", "{}").unwrap();
    assert_eq!(queue.pending_count(&store).unwrap(), 2);

    // After marking one synced, count decreases.
    let pending = queue.list_pending(&store).unwrap();
    queue.mark_synced(&store, &pending[0].id).unwrap();
    assert_eq!(queue.pending_count(&store).unwrap(), 1);
}

#[test]
fn queue_list_all_returns_all_statuses() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item1 = queue.enqueue(&store, "a", "{}").unwrap();
    let _item2 = queue.enqueue(&store, "b", "{}").unwrap();

    queue.mark_synced(&store, &item1.id).unwrap();

    let all = queue.list_all(&store).unwrap();
    assert_eq!(all.len(), 2);
}

#[test]
fn queue_list_pending_returns_oldest_first() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item1 = queue.enqueue(&store, "first", "{}").unwrap();
    let item2 = queue.enqueue(&store, "second", "{}").unwrap();

    let pending = queue.list_pending(&store).unwrap();
    assert_eq!(pending[0].id, item1.id, "oldest item should be first");
    assert_eq!(pending[1].id, item2.id);
}

// ── Dedup tests (P1-5) ────────────────────────────────────────────

#[test]
fn queue_enqueue_dedup_skips_duplicate() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let payload = r#"{"sale_id":"s-1"}"#;
    let first = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap();
    assert!(first.is_some(), "first call should enqueue");

    let second = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap();
    assert!(second.is_none(), "duplicate should be skipped");

    let count = queue.pending_count(&store).unwrap();
    assert_eq!(count, 1);
}

#[test]
fn queue_enqueue_dedup_allows_different_payload() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let first = queue
        .enqueue_dedup(&store, "complete_sale", r#"{"sale_id":"s-1"}"#)
        .unwrap();
    assert!(first.is_some());

    let second = queue
        .enqueue_dedup(&store, "complete_sale", r#"{"sale_id":"s-2"}"#)
        .unwrap();
    assert!(second.is_some(), "different sale_id should not be deduped");

    let count = queue.pending_count(&store).unwrap();
    assert_eq!(count, 2);
}

#[test]
fn queue_enqueue_dedup_allows_different_action() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let payload = r#"{"id":"x"}"#;
    let first = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap();
    assert!(first.is_some());

    let second = queue.enqueue_dedup(&store, "void_sale", payload).unwrap();
    assert!(second.is_some(), "different action should not be deduped");

    let count = queue.pending_count(&store).unwrap();
    assert_eq!(count, 2);
}

#[test]
fn queue_enqueue_dedup_cross_terminal_scenario() {
    // Simulate: Terminal A completes a sale and enqueues it.
    // That sale syncs to Terminal B, which also tries to enqueue
    // the exact same payload — the dedup should prevent duplicates.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let payload = r#"{"sale_id":"s-cross-1","items":[{"sku":"COFFEE","qty":2}]}"#;

    // Terminal A enqueues
    let a = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap();
    assert!(a.is_some(), "Terminal A should enqueue");

    // Terminal B receives the same payload via sync and tries to enqueue
    let b = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap();
    assert!(b.is_none(), "Terminal B duplicate should be deduped");

    // Verify only one pending item exists
    let count = queue.pending_count(&store).unwrap();
    assert_eq!(count, 1);
}

#[test]
fn queue_enqueue_dedup_collapses_respelled_legacy_row() {
    // A pending row stored before payload canonicalisation (or written
    // by a relay that re-serialises through a float-typed layer) can
    // carry the same effect respelled: keys reordered and an integral
    // quantity as `10.0`. The semantic fallback exists for exactly
    // such rows, so a retry rebuilt with the integer spelling is the
    // same effect and must not queue a second copy — two pending
    // copies push the stock adjustment twice. A genuinely different
    // quantity is a different effect and still queues.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let first = queue
        .enqueue(&store, "stock.adjusted", r#"{"sku":"COFFEE","delta":10}"#)
        .unwrap();
    store_conn
        .execute(
            "UPDATE offline_queue SET payload = ?1 WHERE id = ?2",
            rusqlite::params![r#"{"delta":10.0,"sku":"COFFEE"}"#, first.id],
        )
        .unwrap();

    let retry = queue
        .enqueue_dedup(&store, "stock.adjusted", r#"{"sku":"COFFEE","delta":10}"#)
        .unwrap();
    assert!(
        retry.is_none(),
        "respelled legacy row is the same effect; duplicate must be skipped"
    );
    assert_eq!(queue.pending_count(&store).unwrap(), 1);

    let different = queue
        .enqueue_dedup(&store, "stock.adjusted", r#"{"sku":"COFFEE","delta":11}"#)
        .unwrap();
    assert!(
        different.is_some(),
        "a different quantity is a different effect and must queue"
    );
    assert_eq!(queue.pending_count(&store).unwrap(), 2);
}

#[test]
fn queue_enqueue_dedup_allows_after_mark_synced() {
    // After an item is synced, a new enqueue with the same payload
    // should not be deduped (only checks Pending items).
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let payload = r#"{"sale_id":"s-1"}"#;
    let first = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap();
    assert!(first.is_some());
    let id = first.unwrap().id.clone();

    queue.mark_synced(&store, &id).unwrap();

    let second = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap();
    assert!(
        second.is_some(),
        "should re-enqueue after original is synced"
    );
}

// ── P1-6: SyncStatusSummary tests ────────────────────────────

#[test]
fn queue_status_summary_empty() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let summary = queue.status_summary(&store).unwrap();
    assert_eq!(summary.pending_count, 0);
    assert_eq!(summary.synced_count, 0);
    assert_eq!(summary.failed_count, 0);
    assert!(summary.last_synced_at.is_none());
    assert!(summary.oldest_pending_at.is_none());
}

#[test]
fn queue_status_summary_with_data() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let item1 = queue.enqueue(&store, "a", "{}").unwrap();
    queue.enqueue(&store, "b", "{}").unwrap();
    queue.mark_synced(&store, &item1.id).unwrap();

    let summary = queue.status_summary(&store).unwrap();
    assert_eq!(summary.pending_count, 1);
    assert_eq!(summary.synced_count, 1);
    assert_eq!(summary.failed_count, 0);
    assert!(summary.last_synced_at.is_some());
    assert!(summary.oldest_pending_at.is_some());
}

#[test]
fn queue_status_summary_after_mark_failed() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let item = queue.enqueue(&store, "test", "{}").unwrap();
    queue.mark_failed(&store, &item.id, "timeout").unwrap();

    let summary = queue.status_summary(&store).unwrap();
    assert_eq!(summary.pending_count, 0);
    assert_eq!(summary.failed_count, 1);
    assert_eq!(summary.total_retry_count, 1);
}

#[test]
fn queue_last_synced_at_multiple_items() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item1 = queue.enqueue(&store, "a", "{}").unwrap();
    let item2 = queue.enqueue(&store, "b", "{}").unwrap();

    queue.mark_synced(&store, &item1.id).unwrap();
    let ts1 = queue.last_synced_at(&store).unwrap().unwrap();

    queue.mark_synced(&store, &item2.id).unwrap();
    let ts2 = queue.last_synced_at(&store).unwrap().unwrap();

    // The timestamp of the most recently synced item should be >= the earlier one.
    assert!(ts2 >= ts1, "last synced at should increase");
}

#[test]
fn queue_apply_resolution_local_wins() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let local = queue.enqueue(&store, "test", "{}").unwrap();

    let remote = OfflineQueueItem {
        id: uuid::Uuid::now_v7().to_string(),
        action: "test".into(),
        payload: "{}".into(),
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        created_at: "2025-01-01T00:00:00.000Z".into(),
        synced_at: None,
        tenant_id: "default".into(),
        priority: kasirmu_core::offline::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    };

    let resolved = ResolvedItem {
        local: Some(local.clone()),
        remote: Some(remote),
        winner: local.clone(),
    };

    queue.apply_resolution(&store, &resolved).unwrap();

    // Local item should be marked synced.
    let all = store.list_all_offline().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].status, OfflineQueueStatus::Synced);
}

#[test]
fn queue_apply_resolution_remote_wins() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let local = queue.enqueue(&store, "test", "{}").unwrap();

    let remote = OfflineQueueItem {
        id: uuid::Uuid::now_v7().to_string(),
        action: "test".into(),
        payload: r#"{"from":"server"}"#.into(),
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        created_at: "2025-06-01T12:00:00.000Z".into(),
        synced_at: None,
        tenant_id: "default".into(),
        priority: kasirmu_core::offline::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    };

    let resolved = ResolvedItem {
        local: Some(local.clone()),
        remote: Some(remote.clone()),
        winner: remote,
    };

    queue.apply_resolution(&store, &resolved).unwrap();

    // Local item should be marked synced. No new item enqueued because
    // the winner is the remote item (not a merge).
    let all = store.list_all_offline().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].status, OfflineQueueStatus::Synced);
}

fn seed_product_and_inventory(store: &Store<'_>) {
    store.conn().execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
                ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('prod-bagel', 'BAGEL', 'Bagel', 450, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES
                ('prod-coffee', 50, '2025-01-01T00:00:00.000Z'),
                ('prod-bagel', 30, '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();
}

fn inventory_qty(store: &Store<'_>, sku: &str) -> i64 {
    let pid = store.product_id_by_sku(sku).unwrap().unwrap();
    store.get_stock(&pid).unwrap()
}

#[test]
fn apply_remote_complete_sale_deducts_stock() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let payload = r#"{"line_items":[{"sku":"COFFEE","qty":2},{"sku":"BAGEL","qty":1}]}"#;
    let remote = OfflineQueueItem::new("complete_sale", payload);
    let result = queue.apply_remote(&store, &remote);
    assert!(result.is_ok(), "apply_remote should succeed");

    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        48,
        "COFFEE should drop from 50 to 48"
    );
    assert_eq!(
        inventory_qty(&store, "BAGEL"),
        29,
        "BAGEL should drop from 30 to 29"
    );
}

#[test]
fn apply_remote_atomic_replay_changes_stock_once() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem {
        id: "remote-sale-once".into(),
        action: "complete_sale".into(),
        payload: r#"{"line_items":[{"sku":"COFFEE","qty":2}]}"#.into(),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert!(!queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);
    assert!(store.is_remote_item_applied(&remote.id).unwrap());
}

/// A replicated sale line must not stamp the cross-location AGGREGATE over the
/// default location row.
///
/// The arm used to call adjust_stock_in_tx (the deprecated legacy writer) for
/// every line, whatever the install shape. That writer reads inventory.qty -
/// the AGGREGATE over every location - adds the delta, and then writes the
/// result into stock_summary at the canonical DEFAULT location. On an install
/// that already keeps per-location rows this replaces the default location own
/// quantity with the whole tenant stock: 5 at the default and 45 at a second
/// branch (50 in total) become 48 at the default and 45 at the branch for a
/// 2-unit sale, so the locations sum to 93 while inventory says 48. The
/// checkout availability reader and stock_at_locations serve the per-location
/// rows, so the default location gains 45 phantom units it can sell. The
/// sibling stock.adjusted arm already dispatches by install shape for exactly
/// this reason (apply_stock_adjustment_delta_in_tx); this test is the
/// sale-line twin.
#[test]
fn apply_remote_complete_sale_keeps_per_location_stock_in_aggregate() {
    const DEFAULT_LOCATION: &str = "01926b3a-0000-7000-8000-000000000001";
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    // Two tracked locations holding COFFEE: 5 at the canonical default and 45
    // at a second branch, summing to the seeded inventory.qty of 50.
    store
        .conn()
        .execute(
            "INSERT INTO inventory_locations (id, name, type) VALUES (?1, ?2, ?3)",
            rusqlite::params!["loc-branch-b", "Branch B", "store"],
        )
        .unwrap();
    for (location, qty) in [(DEFAULT_LOCATION, 5_i64), ("loc-branch-b", 45_i64)] {
        store
            .conn()
            .execute(
                "INSERT INTO stock_summary (item_id, location_id, qty, updated_at) \
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params!["prod-coffee", location, qty, "2025-01-01T00:00:00.000Z"],
            )
            .unwrap();
    }
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem {
        id: "remote-sale-multiloc".into(),
        action: "complete_sale".into(),
        payload: r#"{"line_items":[{"sku":"COFFEE","qty":2}]}"#.into(),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    queue.apply_remote_atomic(&store, &remote).unwrap();

    let per_location_total: i64 = store
        .conn()
        .query_row(
            "SELECT SUM(qty) FROM stock_summary WHERE item_id = ?1",
            rusqlite::params!["prod-coffee"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        per_location_total, 48,
        "the per-location rows must still sum to the aggregate inventory"
    );
    let default_qty: i64 = store
        .conn()
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params!["prod-coffee", DEFAULT_LOCATION],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        default_qty, 3,
        "an unlocated sale line deducts at the canonical default location (5 - 2), not from the aggregate"
    );
    let branch_qty: i64 = store
        .conn()
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params!["prod-coffee", "loc-branch-b"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(branch_qty, 45, "another location row is untouched");
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);
}

/// A replicated sale line with a NEGATIVE qty is a stock CREDIT.
///
/// The deduction is minus line.qty, so a payload line of qty -5 calls the
/// writer with +5: the peer stock RISES by five while the receipt records the
/// sale as applied. Nothing validated the sign. The producer cannot emit one
/// (SaleCompletedLine.qty is required and always the checked-out quantity),
/// which is exactly why refusing it is the fail-closed direction rather than a
/// behaviour change: a malformed payload dead-letters for an operator instead
/// of inventing stock.
#[test]
fn apply_remote_complete_sale_refuses_a_negative_line_qty() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem {
        id: "remote-sale-negative-qty".into(),
        action: "complete_sale".into(),
        payload: r#"{"line_items":[{"sku":"COFFEE","qty":-5}]}"#.into(),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    let result = queue.apply_remote_atomic(&store, &remote);
    assert!(
        result.is_err(),
        "a negative line quantity is a malformed payload, not a stock credit"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "nothing may be credited, and no receipt may claim the item applied"
    );
    assert!(!store.is_remote_item_applied(&remote.id).unwrap());
}

#[test]
fn apply_remote_atomic_failure_rolls_back_mutation_and_receipt() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem {
        id: "remote-sale-invalid".into(),
        action: "complete_sale".into(),
        payload: r#"{"line_items":[{"sku":"COFFEE","qty":2},{"sku":"MISSING","qty":1}]}"#.into(),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
    assert!(!store.is_remote_item_applied(&remote.id).unwrap());
    // A missing referenced product DEFERS (out-of-order audit
    // 2026-12-25): the identical bytes succeed once the product's
    // `product.created` lands, so quarantining on the first failure
    // silently lost the deduction. It keeps the three-attempt budget
    // and only then dead-letters; a replay after that is skipped
    // without mutating state or advancing a receipt.
    assert!(!store.is_remote_failure_dead_lettered(&remote.id).unwrap());
    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert!(store.is_remote_failure_dead_lettered(&remote.id).unwrap());
    assert!(!queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
}

/// A malformed payload is [CoreError::Internal] - a TRANSIENT failure, since
/// the same bytes may become reproducible after a client/version change - so
/// it keeps the three-attempt budget and only then quarantines.
#[test]
fn apply_remote_atomic_transient_failure_burns_the_retry_budget() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    // A malformed payload is PERMANENT (quarantined on the first attempt),
    // so this budget test needs a genuinely transient failure: a Db-class
    // FOREIGN KEY violation on the location. The product must exist, or the
    // sku lookup answers NotFound first — which is permanent.
    let remote = OfflineQueueItem {
        id: "remote-stock-transient".into(),
        action: "stock.adjusted".into(),
        payload:
            r#"{"sku":"COFFEE","delta":5,"location_id":"00000000-0000-0000-0000-000000000000"}"#
                .into(),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };

    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert!(
        !store.is_remote_failure_dead_lettered(&remote.id).unwrap(),
        "a transient failure must stay retryable after one attempt"
    );

    // The third failed attempt quarantines it.
    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert!(store.is_remote_failure_dead_lettered(&remote.id).unwrap());
    assert!(!queue.apply_remote_atomic(&store, &remote).unwrap());
}

/// A `complete_sale` line that omits `qty` must FAIL, not deduct zero.
///
/// `SaleLinePayload` carried `#[serde(default)]` on `qty`, so an omitted key
/// deserialized to 0 and the arm called `adjust_stock_in_tx(tx, sku, -0)`. That
/// passes every check inside `adjust_stock_in_tx` (`new_qty == previous_qty`,
/// still `>= 0`) and writes a `stock_movements` row with `delta = 0`, so the
/// line deducted NOTHING while the item was receipted as applied — the missing
/// deduction never retried. Silent stock inflation, on the live arm.
///
/// The producer cannot omit the key: the payload is built as
/// `line_items: event.line_items` (`platform/startup/src/event_handlers.rs:75`)
/// from `SaleCompletedLine`, whose `qty` has no `#[serde(default)]`
/// (`foundation/src/events.rs:35`). So the default only ever masked a WIRE-SHAPE
/// DRIFT, and rejecting it cannot refuse a payload the producer emits.
///
/// The assertion is on STOCK, not on the error alone: the defect's signature is a
/// wrong quantity, not a missed error.
#[test]
fn a_complete_sale_line_without_qty_does_not_silently_deduct_zero() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem {
        id: "remote-sale-no-qty".into(),
        action: "complete_sale".into(),
        payload: r#"{"line_items":[{"sku":"COFFEE"}]}"#.into(),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    let result = queue.apply_remote_atomic(&store, &remote);
    assert!(
        result.is_err(),
        "a line with no qty is a malformed payload, not a zero-quantity line"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "nothing may be deducted, and no zero-delta movement may be recorded"
    );
}

#[test]
fn apply_remote_atomic_clears_stale_failure_after_success() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem {
        id: "remote-sale-recovered".into(),
        action: "complete_sale".into(),
        payload: r#"{"line_items":[{"sku":"COFFEE","qty":1}]}"#.into(),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    store
        .record_remote_failure(
            &remote.id,
            &remote.action,
            &remote.payload,
            "temporary failure",
            3,
        )
        .unwrap();
    assert_eq!(store.list_remote_failures().unwrap().len(), 1);

    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    assert!(store.list_remote_failures().unwrap().is_empty());
}

#[test]
fn apply_remote_atomic_rejects_conflicting_existing_product() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    store
        .conn()
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at,
                                      product_type, version)
                 VALUES ('prod-existing', 'COFFEE', 'Existing Coffee', 350, 'USD',
                         '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail', 1)",
            [],
        )
        .unwrap();
    let payload = serde_json::json!({
        "sku": "COFFEE",
        "name": "Different Coffee",
        "price_minor": 450,
        "currency": "USD",
        "initial_stock": 0,
        "product_type": "retail"
    })
    .to_string();
    let remote = OfflineQueueItem::new("product.created", &payload);

    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert!(!store.is_remote_item_applied(&remote.id).unwrap());
    assert_eq!(
        store.get_product("COFFEE").unwrap().unwrap().product.name,
        "Existing Coffee"
    );
}

/// A `product.created` replay must be recognized as idempotent for a product
/// that is NOT `retail`, even though the producer's event carries no
/// `product_type` at all.
///
/// `InventorySyncEnqueuer::handle` builds the queue payload from the
/// `ProductCreated` domain event (`platform/startup/src/event_handlers.rs`),
/// and that event has no `product_type` field (`foundation/src/events.rs`).
/// The consumer defaulted the absent key to `"retail"` and then compared it
/// against the stored row, so every pull replay of a `service` (or any
/// non-retail) product looked like a same-SKU-different-payload conflict and
/// was dead-lettered on `product:<sku>:create` after burning its retry budget.
#[test]
fn a_non_retail_product_replay_is_idempotent_despite_the_producers_missing_type() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    // The local row a `service` product create leaves behind.
    store
        .conn()
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at,
                                      product_type, version)
                 VALUES ('prod-svc', 'INSTALL', 'On-site install', 5000, 'USD',
                         '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'service', 1)",
            [],
        )
        .unwrap();
    // Byte-for-byte the shape `InventorySyncEnqueuer` enqueues: every key it
    // sets, and no `product_type` key.
    let payload = serde_json::json!({
        "sku": "INSTALL",
        "name": "On-site install",
        "price_minor": 5000,
        "currency": "USD",
        "category_id": serde_json::Value::Null,
        "barcode": serde_json::Value::Null,
        "initial_stock": 0,
    })
    .to_string();
    let remote = OfflineQueueItem::new("product.created", &payload);

    assert!(
        queue.apply_remote_atomic(&store, &remote).unwrap(),
        "an identical replay must be recognized as already applied"
    );
    assert!(
        store.is_remote_item_applied(&remote.id).unwrap(),
        "the replay must be receipted, not dead-lettered"
    );
    assert!(
        store.list_remote_failures().unwrap().is_empty(),
        "a valid replay must not consume the dead-letter retry budget"
    );
    assert_eq!(
        store
            .get_product("INSTALL")
            .unwrap()
            .unwrap()
            .product
            .product_type,
        kasirmu_core::ProductType::Service,
        "the stored row must keep its real type"
    );
}

#[test]
fn apply_remote_stock_adjustment() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    // Add 10 units.
    let payload = r#"{"sku":"COFFEE","delta":10}"#;
    let remote = OfflineQueueItem::new("stock.adjusted", payload);
    let result = queue.apply_remote(&store, &remote);
    assert!(result.is_ok());
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        60,
        "COFFEE should increase from 50 to 60"
    );

    // Remove 5 units.
    let payload = r#"{"sku":"BAGEL","delta":-5}"#;
    let remote = OfflineQueueItem::new("stock.adjusted", payload);
    let result = queue.apply_remote(&store, &remote);
    assert!(result.is_ok());
    assert_eq!(
        inventory_qty(&store, "BAGEL"),
        25,
        "BAGEL should drop from 30 to 25"
    );
}

#[test]
fn apply_remote_unknown_action_refuses() {
    // G3.2 inverted this pin: log-and-skip returned Ok for an effect
    // that never happened. The legacy dispatcher now refuses exactly
    // like the atomic path, so no caller can receipt the loss.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new("unknown.action", r#"{"data":"test"}"#);
    let result = queue.apply_remote(&store, &remote);
    assert!(
        result.is_err(),
        "unknown action must refuse, not log-and-skip"
    );
    let all = store.list_all_offline().unwrap();
    assert!(all.is_empty(), "no queue items should be created");
}

#[test]
fn apply_remote_atomic_rejects_unknown_action_without_receipt() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new("unknown.action", r#"{\"data\":\"test\"}"#);
    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert!(!store.is_remote_item_applied(&remote.id).unwrap());
}

// ── finalize_sale (cloud webhook → terminal) ─────────────────

/// The cloud server's webhook path enqueues a `finalize_sale` item
/// (`{"sale_id": …}`) into offline_queue so the pending sale completes
/// on the terminal after payment capture. The dispatcher MUST apply
/// it: transition the sale to completed.
#[test]
fn apply_remote_atomic_finalizes_pending_sale() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    // Seed a pending sale the way the terminal's complete flow leaves it.
    let sale_id = "sale-finalize-1";
    store
        .conn()
        .execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                    tendered_minor, discount_percent, discount_label, user_id,
                                    created_at, updated_at, subtotal_minor, tax_total_minor,
                                    deduction_locations, version)
                 VALUES (?1, 1000, 'USD', 1, 'pending', 'CARD', 1000, 0, NULL, 'user-1',
                         '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0, '[]', 1)",
            [sale_id],
        )
        .unwrap();

    // The webhook's exact payload shape.
    let remote = OfflineQueueItem::new("finalize_sale", format!(r#"{{"sale_id":"{sale_id}"}}"#));
    let outcome = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect("finalize_sale must apply, not dead-letter as unsupported");
    assert!(outcome.applied, "finalize_sale must be marked applied");

    // The pending sale must now be completed.
    let status: String = store
        .conn()
        .query_row("SELECT status FROM sales WHERE id = ?1", [sale_id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        status, "completed",
        "sale must be finalized by the remote item"
    );
}

#[test]
fn apply_remote_legacy_finalizes_pending_sale() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let sale_id = "sale-finalize-legacy";
    store
        .conn()
        .execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                    tendered_minor, discount_percent, discount_label, user_id,
                                    created_at, updated_at, subtotal_minor, tax_total_minor,
                                    deduction_locations, version)
                 VALUES (?1, 1000, 'USD', 1, 'pending', 'CARD', 1000, 0, NULL, 'user-1',
                         '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0, '[]', 1)",
            [sale_id],
        )
        .unwrap();

    let remote = OfflineQueueItem::new("finalize_sale", format!(r#"{{"sale_id":"{sale_id}"}}"#));
    queue
        .apply_remote(&store, &remote)
        .expect("legacy apply_remote must accept finalize_sale");
    let status: String = store
        .conn()
        .query_row("SELECT status FROM sales WHERE id = ?1", [sale_id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(status, "completed");
}

/// Conflict-matrix cell (2026-12-25): `finalize_sale` on a sale that is
/// neither pending (the transition it owns) nor completed (its effect
/// already present) nor absent (the topology case pinned by the
/// out-of-order sweep) was silently receipted — the CAS in
/// `finalize_sale_in_tx` matched zero rows and the arm returned Ok, so a
/// cloud capture finalizing a VOIDED or still-ACTIVE sale vanished with
/// no trace. Mirror `void_sale`: completed/pending conflict there, so
/// active/voided/refunded conflict here, permanently (dead-lettered on
/// first failure), status untouched, no applied receipt.
#[test]
fn finalize_sale_on_a_non_pending_sale_is_a_conflict() {
    for status in ["active", "voided", "refunded"] {
        let store_conn = migrations::fresh_db();
        let store = setup_store(&store_conn);
        let queue = SyncQueue::new();
        seed_sale_row(&store, "sale-finalize-conflict", status);

        let remote =
            OfflineQueueItem::new("finalize_sale", r#"{"sale_id":"sale-finalize-conflict"}"#);
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("finalizing a non-pending sale must conflict, not receipt");
        assert!(
            matches!(err, CoreError::Conflict { .. }),
            "status {status}: expected Conflict, got {err:?}"
        );
        assert_eq!(sale_status(&store, "sale-finalize-conflict"), status);
        assert!(
            !store.is_remote_item_applied(&remote.id).unwrap(),
            "status {status}: a conflicted finalize must not be receipted"
        );
        assert!(
            store.is_remote_failure_dead_lettered(&remote.id).unwrap(),
            "status {status}: Conflict is permanent, quarantined on first failure"
        );
    }
}

/// The benign finalize cells stay benign: a completed sale is the
/// effect already present (replay), on both dispatchers.
#[test]
fn finalize_sale_on_a_completed_sale_is_a_benign_replay() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-finalize-done", "completed");

    let remote = OfflineQueueItem::new("finalize_sale", r#"{"sale_id":"sale-finalize-done"}"#);
    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(sale_status(&store, "sale-finalize-done"), "completed");
}

/// Legacy parity for the conflict cell: the non-atomic mirror must
/// refuse the same statuses instead of silently consuming them.
#[test]
fn finalize_sale_legacy_on_a_voided_sale_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-finalize-legacy-voided", "voided");

    let remote = OfflineQueueItem::new(
        "finalize_sale",
        r#"{"sale_id":"sale-finalize-legacy-voided"}"#,
    );
    let err = queue
        .apply_remote(&store, &remote)
        .expect_err("legacy finalize of a voided sale must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert_eq!(sale_status(&store, "sale-finalize-legacy-voided"), "voided");
}

// ── SYNC-10: remote settings application + reactivity ────────

/// Helper: a remote `settings.update` item as the cloud server would
/// deliver it (fixed id so the idempotency ledger absorbs replays).
fn remote_settings_update(id: &str) -> OfflineQueueItem {
    let mut item = OfflineQueueItem::new(
        "settings.update",
        r#"{"key":"store.name","value":"Remote Acme","terminal_id":"term-remote","version":3}"#,
    );
    item.id = id.into();
    // No created_at override: G3.3 orders by the item stamp, and a
    // remote write that must land over a local set carries a stamp
    // from after that set — minting now is that shape.
    item
}

/// SYNC-10 Red: a remote `settings.update` must apply the value row AND
/// a versioned delta ledger row atomically with the idempotency receipt
/// — today it errors as an unsupported action and gets quarantined.
#[test]
fn apply_remote_atomic_settings_update_writes_row_and_delta() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = remote_settings_update("remote-setting-1");

    assert!(
        queue.apply_remote_atomic(&store, &remote).unwrap(),
        "settings.update must apply instead of erroring as unsupported"
    );
    assert_eq!(
        kasirmu_core::settings::Settings::get(store.conn(), "store.name")
            .unwrap()
            .as_deref(),
        Some("Remote Acme"),
        "the settings row must be updated"
    );
    assert_eq!(
        kasirmu_core::settings::Settings::get_version(store.conn(), "store.name", "term-remote")
            .unwrap(),
        Some(1),
        "a versioned delta row must be written for the (key, terminal) pair"
    );
    assert!(
        store.is_remote_item_applied("remote-setting-1").unwrap(),
        "the idempotency receipt must be recorded with the mutation"
    );
}

/// SYNC-10 Red: the atomic apply must surface the settings change
/// (changed key + originating terminal) so the daemon can publish
/// `SettingsUpdated` for UI reactivity. `apply_remote_atomic_full` is
/// the reporting variant; the legacy bool wrapper keeps old callers.
#[test]
fn apply_remote_atomic_full_surfaces_settings_change() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = remote_settings_update("remote-setting-2");

    let outcome = queue.apply_remote_atomic_full(&store, &remote).unwrap();
    assert!(outcome.applied);
    assert_eq!(
        outcome.settings_change,
        Some(("store.name".to_string(), "term-remote".to_string())),
        "the changed key and originating terminal must be reported"
    );
}

/// SYNC-10: replay of the same remote settings item must NOT publish a
/// second change (the ledger skips it, so the outcome carries no change).
#[test]
fn apply_remote_atomic_full_replay_reports_no_settings_change() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = remote_settings_update("remote-setting-3");

    let first = queue.apply_remote_atomic_full(&store, &remote).unwrap();
    let replay = queue.apply_remote_atomic_full(&store, &remote).unwrap();
    assert!(first.applied);
    assert!(first.settings_change.is_some());
    assert!(
        !replay.applied && replay.settings_change.is_none(),
        "a replayed item must not re-apply or re-report the change (SYNC-01)"
    );
}

/// SYNC-10: the non-atomic dispatcher (legacy SyncEngine path) applies
/// settings updates with the same row + delta semantics.
#[test]
fn apply_remote_settings_update_non_atomic() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = remote_settings_update("remote-setting-4");

    queue.apply_remote(&store, &remote).unwrap();
    assert_eq!(
        kasirmu_core::settings::Settings::get(store.conn(), "store.name")
            .unwrap()
            .as_deref(),
        Some("Remote Acme")
    );
    assert_eq!(
        kasirmu_core::settings::Settings::get_version(store.conn(), "store.name", "term-remote")
            .unwrap(),
        Some(1)
    );
}

/// SYNC-10: the `settings.change` action alias (the audit catalog's
/// spelling) applies identically to `settings.update`.
#[test]
fn apply_remote_settings_change_alias() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let mut remote = remote_settings_update("remote-setting-5");
    remote.action = "settings.change".into();

    let outcome = queue.apply_remote_atomic_full(&store, &remote).unwrap();
    assert!(outcome.applied);
    assert_eq!(
        outcome.settings_change,
        Some(("store.name".to_string(), "term-remote".to_string()))
    );
    assert_eq!(
        kasirmu_core::settings::Settings::get(store.conn(), "store.name")
            .unwrap()
            .as_deref(),
        Some("Remote Acme")
    );
}

// ── stock.movement cross-store delta routing (ADR #6) ────────

#[test]
fn apply_remote_stock_movement_inserts_into_ledger() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let payload = serde_json::json!({
        "id": "sm-remote-1",
        "item_id": "prod-coffee",
        "delta": 10,
        "reason": "cross-store-transfer",
        "source_terminal_id": "term-store-b",
        "source_user_id": "user-store-b",
        "store_id": "store-b",
        "created_at": "2026-01-15T00:00:00Z"
    })
    .to_string();

    let remote = OfflineQueueItem::new("stock.movement", &payload);
    let result = queue.apply_remote(&store, &remote);
    assert!(result.is_ok(), "stock.movement should succeed");

    // Verify the movement was inserted into the ledger.
    let movements = store.list_stock_movements("prod-coffee", 10, 0).unwrap();
    let sm = movements.iter().find(|m| m.id == "sm-remote-1");
    assert!(sm.is_some(), "remote stock movement should be in ledger");
    let sm = sm.unwrap();
    assert_eq!(sm.delta, 10);
    assert_eq!(sm.store_id, "store-b");
    assert_eq!(sm.reason.as_deref(), Some("cross-store-transfer"));
    assert_eq!(sm.source_terminal_id.as_deref(), Some("term-store-b"));
}

#[test]
fn apply_remote_stock_movement_negative_delta() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let payload = serde_json::json!({
        "id": "sm-remote-2",
        "item_id": "prod-bagel",
        "delta": -5,
        "reason": null,
        "source_terminal_id": null,
        "source_user_id": null,
        "store_id": "store-a",
        "created_at": "2026-01-15T00:00:00Z"
    })
    .to_string();

    let remote = OfflineQueueItem::new("stock.movement", &payload);
    queue.apply_remote(&store, &remote).unwrap();

    let movements = store.list_stock_movements("prod-bagel", 10, 0).unwrap();
    let sm = movements.iter().find(|m| m.id == "sm-remote-2").unwrap();
    assert_eq!(sm.delta, -5);
    assert_eq!(sm.store_id, "store-a");
}

#[test]
fn apply_remote_stock_movement_rebuilds_summary() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    // Insert movements from another store directly into the ledger.
    let payload = serde_json::json!({
        "id": "sm-cross-1",
        "item_id": "prod-coffee",
        "delta": 30,
        "reason": "transfer-in",
        "source_terminal_id": null,
        "source_user_id": null,
        "store_id": "store-b",
        "created_at": "2026-01-15T00:00:00Z"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.movement", &payload);
    queue.apply_remote(&store, &remote).unwrap(); // Rebuild to verify the ledger-based computation.
    store.rebuild_stock_summary().unwrap();

    // 30 -> 50. seed_product_and_inventory writes inventory (prod-coffee = 50)
    // with no movement behind it — exactly the legacy shape the scoped rebuild
    // now closes with one `legacy-backfill` compensating movement. The pulled
    // cross-store delta is still the only REMOTE row, but the ledger is no
    // longer short by the 20 unbacked units, so the re-derive lands on 50
    // instead of destroying them. Same reader, same call; only the expected
    // quantity moved.
    let from_ledger = store.get_stock_from_ledger("prod-coffee").unwrap();
    assert_eq!(
        from_ledger, 50,
        "SUM of deltas for prod-coffee: 30 pulled + 20 healed unbacked units"
    );

    // The materialized inventory now reflects the healed ledger too.
    let inv_qty = store.get_stock("prod-coffee").unwrap();
    assert_eq!(inv_qty, 50, "inventory should be rebuilt to 50, not 30");
}

// ── SYNC-02: shared conflict-application service ────────────────

#[test]
fn apply_push_conflict_routes_version_lww() {
    // A higher local product version must win, exactly as the
    // SyncEngine would resolve it (SYNC-02 shared service).
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let local = queue
        .enqueue(
            &store,
            "product.update",
            r#"{"version":5,"name":"Local New"}"#,
        )
        .unwrap();
    let server_item =
        OfflineQueueItem::new("product.update", r#"{"version":3,"name":"Server Stale"}"#);

    queue
        .apply_push_conflict(&store, &local, &server_item)
        .unwrap();

    // Local item marked resolved (synced) with the local-won tag; no
    // re-enqueued remote winner.
    let all = store.list_all_offline().unwrap();
    assert_eq!(all.len(), 1, "local winner must not enqueue a new item");
    assert_eq!(all[0].status, OfflineQueueStatus::Synced);
    assert!(
        all[0]
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("resolved: conflict (local won)"),
        "local item must carry the resolution tag, got: {:?}",
        all[0].last_error
    );
}

#[test]
fn apply_push_conflict_routes_sale_status_dag() {
    // Completed must win over pending even when the local item is
    // NEWER — proves the daemon path can no longer discard an advanced
    // sale state via blanket "remote wins" (SYNC-02).
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let local = queue
        .enqueue(
            &store,
            "complete_sale",
            r#"{"status":"pending","version":2}"#,
        )
        .unwrap();
    let server_item = OfflineQueueItem::new(
        "complete_sale",
        r#"{"status":"completed","version":1,"line_items":[]}"#,
    );

    queue
        .apply_push_conflict(&store, &local, &server_item)
        .unwrap();

    let all = store.list_all_offline().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].status, OfflineQueueStatus::Synced);
    assert!(
        all[0]
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("resolved: conflict (remote won)"),
        "completed server sale must win the DAG, got: {:?}",
        all[0].last_error
    );
}

/// Clock-skew policy on the push-conflict lane (follow-up to the
/// 2026-12-25 ingest gate): a server stamp beyond the 24h future
/// tolerance must not win conflict resolution. `sale.create` with no
/// `status`/`version` falls through the sale DAG and version LWW to
/// created-at LWW, so a far-future server stamp would otherwise win
/// forever and mark the local row resolved behind it. The gate sits
/// before `resolve_conflict`, so it also quarantines a version-LWW
/// winner (`product.update` v99) carrying such a stamp: the stamp is
/// the broken/hostile clock signal, whichever field would have
/// decided. Preserve-and-quarantine, mirroring the unknown-action
/// gate: local stays pending, the server item dead-letters on first
/// failure with its payload retained for operator requeue after the
/// producer clock or `OZ_SYNC_MAX_FUTURE_SKEW_HOURS` is fixed. A
/// stamp within tolerance (+23h) still resolves, remote-won.
#[test]
fn apply_push_conflict_far_future_server_stamp_preserves_and_quarantines() {
    let stamp = |hours: i64| {
        (chrono::Utc::now() + chrono::Duration::hours(hours))
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string()
    };
    for (action, local_payload, server_payload, created_at) in [
        (
            "sale.create",
            r#"{"total":100}"#,
            r#"{"total":100}"#,
            stamp(25),
        ),
        (
            "sale.create",
            r#"{"total":100}"#,
            r#"{"total":100}"#,
            "9999-12-31T23:59:59.999Z".to_string(),
        ),
        (
            "product.update",
            r#"{"version":5,"name":"Local"}"#,
            r#"{"version":99,"name":"Server"}"#,
            stamp(25),
        ),
    ] {
        let store_conn = migrations::fresh_db();
        let store = setup_store(&store_conn);
        let queue = SyncQueue::new();
        let local = store.enqueue_offline(action, local_payload).unwrap();
        let mut server_item = OfflineQueueItem::new(action, server_payload);
        server_item.id = "server-far-future".into();
        server_item.created_at = created_at.clone();

        queue
            .apply_push_conflict(&store, &local, &server_item)
            .unwrap();

        let all = store.list_all_offline().unwrap();
        assert_eq!(
            all.len(),
            1,
            "{action} far-future {created_at}: no winner may be enqueued"
        );
        assert_eq!(
            all[0].status,
            OfflineQueueStatus::Pending,
            "{action} far-future {created_at}: local item must stay pending"
        );
        assert!(
            !all[0]
                .last_error
                .as_deref()
                .unwrap_or("")
                .contains("resolved: conflict"),
            "{action} far-future {created_at}: local item must not be marked resolved, got {:?}",
            all[0].last_error
        );
        assert!(
            store
                .is_remote_failure_dead_lettered("server-far-future")
                .unwrap(),
            "{action} far-future {created_at}: server item must dead-letter on first failure"
        );
        let failures = store.list_remote_failures().unwrap();
        assert_eq!(failures.len(), 1);
        assert_eq!(
            failures[0].payload, server_payload,
            "the quarantined payload is retained for operator inspection"
        );
        assert!(
            failures[0].last_error.contains("future")
                && failures[0]
                    .last_error
                    .contains("OZ_SYNC_MAX_FUTURE_SKEW_HOURS"),
            "the quarantine reason must name the skew and its knob, got: {}",
            failures[0].last_error
        );
    }

    // Within tolerance: the newer server stamp still wins created-at
    // LWW and resolves exactly as before the gate.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let local = store
        .enqueue_offline("sale.create", r#"{"total":100}"#)
        .unwrap();
    let mut server_item = OfflineQueueItem::new("sale.create", r#"{"total":100}"#);
    server_item.id = "server-within-skew".into();
    server_item.created_at = stamp(23);

    queue
        .apply_push_conflict(&store, &local, &server_item)
        .unwrap();

    let all = store.list_all_offline().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0].status,
        OfflineQueueStatus::Synced,
        "a within-tolerance server stamp must still resolve the conflict"
    );
    assert!(
        all[0]
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("resolved: conflict (remote won)"),
        "the tolerated newer server item wins, got: {:?}",
        all[0].last_error
    );
    assert!(
        !store
            .is_remote_failure_dead_lettered("server-within-skew")
            .unwrap(),
        "a within-tolerance server item must not quarantine"
    );
}

/// A push-conflict server item whose `created_at` is not a producer
/// timestamp at all must not resolve either. The far-future gate
/// above only refuses stamps it can parse, so a garbage stamp that
/// sorts after every real one (`zzzz...`, a month-99 spelling) won
/// the created-at LWW fallback and marked the local row resolved
/// behind a winner no clock ever minted — the local change was
/// dropped without ever being pushed. An empty stamp on a
/// version-LWW winner is the same drift one shape over: the gate
/// sits before dispatch, whichever field would have decided.
/// Preserve-and-quarantine, mirroring the far-future gate.
#[test]
fn apply_push_conflict_garbage_server_stamp_preserves_and_quarantines() {
    for (action, local_payload, server_payload, created_at) in [
        (
            "sale.create",
            r#"{"total":100}"#,
            r#"{"total":100}"#,
            "zzzz-not-a-timestamp",
        ),
        (
            "sale.create",
            r#"{"total":100}"#,
            r#"{"total":100}"#,
            "9999-99-99T99:99:99.999Z",
        ),
        (
            "product.update",
            r#"{"version":5,"name":"Local"}"#,
            r#"{"version":99,"name":"Server"}"#,
            "",
        ),
    ] {
        let store_conn = migrations::fresh_db();
        let store = setup_store(&store_conn);
        let queue = SyncQueue::new();
        let local = store.enqueue_offline(action, local_payload).unwrap();
        let mut server_item = OfflineQueueItem::new(action, server_payload);
        server_item.id = "server-garbage-stamp".into();
        server_item.created_at = created_at.into();

        queue
            .apply_push_conflict(&store, &local, &server_item)
            .unwrap();

        let all = store.list_all_offline().unwrap();
        assert_eq!(all.len(), 1, "{action} garbage stamp {created_at:?}");
        assert_eq!(
            all[0].status,
            OfflineQueueStatus::Pending,
            "{action} garbage stamp {created_at:?}: local item must stay pending"
        );
        assert!(
            store
                .is_remote_failure_dead_lettered("server-garbage-stamp")
                .unwrap(),
            "{action} garbage stamp {created_at:?}: server item must dead-letter"
        );
        let failures = store.list_remote_failures().unwrap();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].payload, server_payload);
        assert!(
            failures[0].last_error.contains("created_at"),
            "the quarantine reason must name the stamp, got: {}",
            failures[0].last_error
        );
    }
}

/// SYNC-CONFLICT-TENANT-GATE-01: a push-conflict server item naming a
/// DIFFERENT tenant than the local item it conflicts with must never
/// resolve. The pull lanes quarantine tenant mismatches, but the
/// conflict lane had no gate: a foreign completed sale won the status
/// DAG and its line items deducted THIS store's stock, and a foreign
/// stock delta CRDT-merged into a winner re-enqueued under the local
/// tenant. Preserve-and-quarantine, mirroring the unknown-action,
/// mismatched-action and far-future gates: the local item stays
/// pending, the server item dead-letters on first failure with its
/// payload retained. A same-tenant server item still resolves.
#[test]
fn apply_push_conflict_foreign_tenant_preserves_and_quarantines() {
    // Foreign completed sale: would win the DAG and deduct stock.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let local = queue
        .enqueue_for_tenant(
            &store,
            "complete_sale",
            r#"{"status":"pending","sale_id":"sale-local","line_items":[]}"#,
            "store-a",
        )
        .unwrap();
    let mut server_item = OfflineQueueItem::new(
        "complete_sale",
        r#"{"status":"completed","sale_id":"sale-foreign","line_items":[{"sku":"COFFEE","qty":2}]}"#,
    );
    server_item.id = "server-foreign-sale".into();
    server_item.tenant_id = "store-b".into();

    queue
        .apply_push_conflict(&store, &local, &server_item)
        .unwrap();

    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "a foreign tenant's sale must not deduct this store's stock"
    );
    let all = store.list_all_offline().unwrap();
    assert_eq!(all.len(), 1, "no winner may be enqueued");
    assert_eq!(
        all[0].status,
        OfflineQueueStatus::Pending,
        "the local item must stay pending behind a foreign conflict"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered("server-foreign-sale")
            .unwrap(),
        "the foreign server item must dead-letter on first failure"
    );
    let failures = store.list_remote_failures().unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].payload, server_item.payload);
    assert!(
        failures[0].last_error.contains("tenant"),
        "the quarantine reason must name the tenant mismatch, got: {}",
        failures[0].last_error
    );

    // Foreign stock delta: would CRDT-merge into a winner carrying
    // the foreign delta under the local tenant.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let local = queue
        .enqueue_for_tenant(
            &store,
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":5}"#,
            "store-a",
        )
        .unwrap();
    let mut server_item =
        OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","delta":-40}"#);
    server_item.id = "server-foreign-stock".into();
    server_item.tenant_id = "store-b".into();

    queue
        .apply_push_conflict(&store, &local, &server_item)
        .unwrap();

    let all = store.list_all_offline().unwrap();
    assert_eq!(
        all.len(),
        1,
        "a foreign stock delta must not merge into a re-enqueued winner"
    );
    assert_eq!(all[0].status, OfflineQueueStatus::Pending);
    assert!(
        store
            .is_remote_failure_dead_lettered("server-foreign-stock")
            .unwrap(),
        "the foreign stock item must dead-letter on first failure"
    );

    // Same tenant: resolution proceeds exactly as before the gate.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let local = queue
        .enqueue_for_tenant(
            &store,
            "complete_sale",
            r#"{"status":"pending","sale_id":"sale-local","line_items":[]}"#,
            "store-a",
        )
        .unwrap();
    let mut server_item = OfflineQueueItem::new(
        "complete_sale",
        r#"{"status":"completed","sale_id":"sale-local","line_items":[{"sku":"COFFEE","qty":2}]}"#,
    );
    server_item.id = "server-same-tenant-sale".into();
    server_item.tenant_id = "store-a".into();

    queue
        .apply_push_conflict(&store, &local, &server_item)
        .unwrap();

    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        48,
        "a same-tenant winning sale still applies"
    );
    let all = store.list_all_offline().unwrap();
    assert_eq!(all[0].status, OfflineQueueStatus::Synced);
    assert!(
        !store
            .is_remote_failure_dead_lettered("server-same-tenant-sale")
            .unwrap(),
        "a same-tenant server item must not quarantine"
    );

    // Malformed server tenant quarantines even when the local row is
    // equally malformed: blank names no store, so equality of two
    // blanks is not sameness of tenant.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let mut local = OfflineQueueItem::new("product.update", r#"{"version":1}"#);
    local.tenant_id = String::new();
    let mut server_item = OfflineQueueItem::new("product.update", r#"{"version":99}"#);
    server_item.id = "server-blank-tenant".into();
    server_item.tenant_id = String::new();

    queue
        .apply_push_conflict(&store, &local, &server_item)
        .unwrap();

    assert!(
        store.list_all_offline().unwrap().is_empty(),
        "a blank-tenant conflict must not resolve or enqueue a winner"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered("server-blank-tenant")
            .unwrap(),
        "a blank-tenant server item must dead-letter on first failure"
    );

    // The pure resolver refuses on its own too: a foreign remote
    // with the higher version is not the winner.
    let mut local = OfflineQueueItem::new("product.update", r#"{"version":1}"#);
    local.tenant_id = "store-a".into();
    let mut remote = OfflineQueueItem::new("product.update", r#"{"version":99}"#);
    remote.tenant_id = "store-b".into();
    assert_eq!(
        crate::conflict::resolve_conflict(&local, &remote).winner.id,
        local.id,
        "resolve_conflict must not let a foreign tenant win"
    );
}

// ── C3 S3a: the receipt is keyed on the EFFECT, not the item ────

/// The receipt must record the effect the item had, not only that the item
/// was delivered. Without this the partial unique index on `effect_key` is
/// inert and the ledger is still per-ITEM — the defect C3 set out to fix.
#[test]
fn applied_receipt_records_the_sale_effect_key() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem {
        id: "remote-sale-effect".into(),
        action: "complete_sale".into(),
        payload: r#"{"sale_id":"sale-42","line_items":[{"sku":"COFFEE","qty":2}]}"#.into(),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());

    let key: Option<String> = store
        .conn()
        .query_row(
            "SELECT effect_key FROM sync_applied_items WHERE item_id = ?1",
            rusqlite::params![remote.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        key.as_deref(),
        Some("sale:sale-42:deduct"),
        "the receipt must name the EFFECT (this sale\'s deduction), not only the delivery"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);
}

/// THE CASE THAT DISTINGUISHES AN EFFECT-KEYED RECEIPT FROM AN ITEM-KEYED
/// ONE: the same effect re-delivered under a DIFFERENT item id. An
/// item-keyed ledger sees an unknown item and deducts a second time; an
/// effect-keyed ledger sees the deduction already recorded and skips it.
#[test]
fn redelivered_effect_under_a_different_item_id_is_not_reapplied() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let payload = r#"{"sale_id":"sale-dup","line_items":[{"sku":"COFFEE","qty":2}]}"#;

    let first = OfflineQueueItem {
        id: "remote-sale-dup-a".into(),
        action: "complete_sale".into(),
        payload: payload.into(),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };
    let second = OfflineQueueItem {
        id: "remote-sale-dup-b".into(),
        action: "complete_sale".into(),
        payload: payload.into(),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);

    assert!(
        !queue.apply_remote_atomic(&store, &second).unwrap(),
        "the same effect under a new item id must be recognised as applied"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        48,
        "the effect must land exactly once however it is delivered"
    );
}

/// An arm that cannot name a single effect must behave EXACTLY as before:
/// two genuinely distinct identical deltas are two effects, so both land and
/// both receipts stay NULL (the partial index ignores NULL).
#[test]
fn effectless_arms_keep_the_delivery_only_behaviour() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let payload = r#"{"sku":"COFFEE","delta":10}"#;

    let first = OfflineQueueItem {
        id: "remote-adj-a".into(),
        action: "stock.adjusted".into(),
        payload: payload.into(),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };
    let second = OfflineQueueItem {
        id: "remote-adj-b".into(),
        action: "stock.adjusted".into(),
        payload: payload.into(),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };

    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert!(queue.apply_remote_atomic(&store, &second).unwrap());
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        70,
        "two distinct identical deltas are two effects and both must apply"
    );

    let null_keys: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE effect_key IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        null_keys, 2,
        "an effectless arm must record no key, and NULLs must not collide"
    );
}
// ── SYNC-05: CRDT merge payloads are consumable end-to-end ─────

#[test]
fn apply_remote_consumes_crdt_merge_stock_adjusted() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    // Build the exact merged payload resolve_stock_crdt produces.
    let merged = serde_json::json!({
        "local": {"sku": "COFFEE", "delta": 10},
        "remote": {"sku": "COFFEE", "delta": -3},
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.adjusted", &merged);

    queue.apply_remote(&store, &remote).unwrap();

    // Both deltas applied: 50 + 10 - 3 = 57.
    assert_eq!(inventory_qty(&store, "COFFEE"), 57);
}

/// ADR-78 / G3.4: a merged stock delta is deduped by its payload, not by
/// its winner id. `resolve_stock_crdt` mints a FRESH id for every merge
/// (the deliberate pin `crdt_merge_mints_a_fresh_winner_id_each_call`), so
/// the same union redelivered under a new id — the originator receiving
/// its own deltas back — must be recognised by the receipt's payload-hash
/// effect key and skipped, while a genuinely different union still
/// applies. Disabling the payload key doubles the second delivery
/// (57 -> 64) and fails the middle assertion.
#[test]
fn merged_stock_delta_redelivered_under_fresh_id_dedupes_by_payload() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let merged = serde_json::json!({
        "local": {"sku": "COFFEE", "delta": 10},
        "remote": {"sku": "COFFEE", "delta": -3},
        "merge_type": "crdt_delta"
    })
    .to_string();
    let first = OfflineQueueItem::new("stock.adjusted", &merged);
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 57, "50 + 10 - 3");

    // Same union, fresh winner id, sides swapped and keys reordered:
    // serialisation and slot order are not identity.
    let redelivered = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","remote":{"delta":10,"sku":"COFFEE"},"local":{"delta":-3,"sku":"COFFEE"}}"#,
    );
    assert_ne!(redelivered.id, first.id, "the merge winner id is fresh");
    assert!(
        !queue.apply_remote_atomic(&store, &redelivered).unwrap(),
        "a redelivered merge must dedupe by payload hash, not re-apply"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        57,
        "redelivery must not double-count the merged deltas"
    );

    // A different union is a different effect and still applies.
    let distinct = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":10},"remote":{"sku":"COFFEE","delta":-2}}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &distinct).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 65, "57 + 10 - 2");
}

/// The merged-union effect key must not depend on slot order even when
/// the union spans two skus: the hash half is sorted, but the readable
/// sku prefix was read from the FIRST delta in slot order, so the same
/// union merged (or redelivered) with its sides swapped minted
/// `stock-merge:BAGEL:<hash>` instead of `stock-merge:COFFEE:<hash>`
/// and the receipt missed — both deltas applied a second time. Slot
/// order is not identity (see the single-sku pin above); a two-sku
/// union is the shape that proves the prefix cannot be slot-derived.
#[test]
fn merged_multi_sku_union_redelivered_with_swapped_sides_dedupes() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let first = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":10},"remote":{"sku":"BAGEL","delta":-3}}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 60, "50 + 10");
    assert_eq!(inventory_qty(&store, "BAGEL"), 27, "30 - 3");

    // Same union under a fresh winner id, sides swapped: the other
    // replica merged the pair in the opposite order.
    let swapped = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"BAGEL","delta":-3},"remote":{"sku":"COFFEE","delta":10}}"#,
    );
    assert_ne!(swapped.id, first.id, "the merge winner id is fresh");
    assert!(
        !queue.apply_remote_atomic(&store, &swapped).unwrap(),
        "a swapped-side redelivery of the same union must dedupe, not re-apply"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 60, "no second +10");
    assert_eq!(inventory_qty(&store, "BAGEL"), 27, "no second -3");
}

/// Numeric spelling is serialisation, not identity — the same rule the
/// canonical hash already applies to key order and slot order. A merged
/// union redelivered after a relay that re-serialises numbers through a
/// float-typed layer (PG jsonb numeric scale, a JS/Python hop) can come
/// back with `delta:10` respelled `10.0`/`1e1`, or an ignored numeric
/// field respelled `1` -> `1.0`. Hashing the verbatim number text minted
/// a different effect key, the receipt missed, and the union applied a
/// second time (ignored-field spelling) or quarantined instead of
/// deduping (delta spelling). Stock must move exactly once.
#[test]
fn merged_union_redelivered_with_respelled_numbers_dedupes() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let first = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":10,"seq":1},"remote":{"sku":"COFFEE","delta":-3}}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 57, "50 + 10 - 3");

    // Same union, only the ignored numeric field respelled (seq 1 ->
    // 1.0): the arm ignores it and applies, so a verbatim-number hash
    // double-applies the whole union. Must dedupe.
    let seq_respelled = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":10,"seq":1.0},"remote":{"sku":"COFFEE","delta":-3}}"#,
    );
    assert!(
        !queue.apply_remote_atomic(&store, &seq_respelled).unwrap(),
        "an ignored-field numeric respelling must dedupe, not double-apply"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 57, "no second +10 -3");

    // Same union, the quantities themselves respelled by a float-typed
    // relay: 10 -> 1e1, -3 -> -3.00. Same effect; must dedupe rather
    // than miss the receipt and quarantine on the i64 arm.
    let respelled = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":1e1,"seq":1.0},"remote":{"sku":"COFFEE","delta":-3.00}}"#,
    );
    assert_ne!(respelled.id, first.id, "the merge winner id is fresh");
    assert!(
        !queue.apply_remote_atomic(&store, &respelled).unwrap(),
        "a numerically respelled redelivery of the same union must dedupe"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 57, "no second +10 -3");

    // A genuinely different quantity is a different effect and applies.
    let distinct = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":11,"seq":1},"remote":{"sku":"COFFEE","delta":-3}}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &distinct).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 65, "57 + 11 - 3");

    // Folding must not COLLIDE distinct values: a large integer and
    // the nearest float are different numbers, so their unions are
    // different effects and both apply.
    let big_int = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":10,"seq":9007199254740993},"remote":{"sku":"COFFEE","delta":-3}}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &big_int).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 72, "65 + 10 - 3");
    let nearest_float = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":10,"seq":9007199254740992.0},"remote":{"sku":"COFFEE","delta":-3}}"#,
    );
    assert!(
        queue.apply_remote_atomic(&store, &nearest_float).unwrap(),
        "9007199254740993 and 9007199254740992.0 are distinct values, not one effect"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 79, "72 + 10 - 3");
}

#[test]
fn apply_remote_consumes_crdt_merge_stock_movement() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let merged = serde_json::json!({
        "local": {
            "id": "sm-merge-1", "item_id": "prod-coffee", "delta": 10,
            "reason": "merge-a", "source_terminal_id": null,
            "source_user_id": null, "store_id": "store-b",
            "created_at": "2026-01-15T00:00:00Z"
        },
        "remote": {
            "id": "sm-merge-2", "item_id": "prod-bagel", "delta": -2,
            "reason": "merge-b", "source_terminal_id": null,
            "source_user_id": null, "store_id": "store-c",
            "created_at": "2026-01-15T00:00:01Z"
        },
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.movement", &merged);

    queue.apply_remote(&store, &remote).unwrap();

    // Both movement rows inserted into the ledger.
    let movements = store.list_stock_movements("prod-coffee", 10, 0).unwrap();
    assert!(
        movements.iter().any(|m| m.id == "sm-merge-1"),
        "local-side movement must be inserted"
    );
    let movements = store.list_stock_movements("prod-bagel", 10, 0).unwrap();
    assert!(
        movements.iter().any(|m| m.id == "sm-merge-2"),
        "remote-side movement must be inserted"
    );
}

/// A re-merged stock.movement envelope carries its surplus movement rows in
/// `extra`. When the merge is over a row with itself those extras repeat the
/// SAME movement ids — inserting them again must not abort the whole apply.
#[test]
fn apply_remote_tolerates_duplicate_ids_in_a_flattened_extra_array() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let side = serde_json::json!({
        "id": "sm-dup-1", "item_id": "prod-coffee", "delta": 10,
        "reason": "dup", "source_terminal_id": null,
        "source_user_id": null, "store_id": "store-b",
        "created_at": "2026-01-15T00:00:00Z"
    });
    // local/remote/extra all name the SAME movement id, as a re-merge of a
    // one-row envelope with itself produces.
    let merged = serde_json::json!({
        "local": side,
        "remote": side,
        "extra": [side, side],
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.movement", &merged);

    let result = queue.apply_remote(&store, &remote);
    assert!(
        result.is_ok(),
        "a repeated movement id must be a no-op, not an apply failure: {result:?}"
    );

    // The row is present exactly once.
    let movements = store.list_stock_movements("prod-coffee", 10, 0).unwrap();
    let matching = movements.iter().filter(|m| m.id == "sm-dup-1").count();
    assert_eq!(matching, 1, "the movement id is stored once");
}

/// A flattened stock.adjusted envelope repeats deltas across local/remote/
/// extra when a merged row re-merges with itself. adjust_stock is NOT
/// idempotent, so applying the repeats a second time double-counts them.
#[test]
fn apply_remote_does_not_double_count_repeated_stock_adjustments() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    // Baseline seed quantity, then the winner of merging +10 with -3.
    let base = inventory_qty(&store, "COFFEE");
    let win = serde_json::json!({"sku": "COFFEE", "delta": 10});
    let lose = serde_json::json!({"sku": "COFFEE", "delta": -3});
    // Re-merge of that winner with itself: local/remote are the two facts,
    // extra repeats both.
    let merged = serde_json::json!({
        "local": win,
        "remote": lose,
        "extra": [win, lose],
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.adjusted", &merged);

    queue.apply_remote(&store, &remote).unwrap();

    // The CRDT fact set is {+10, -3} exactly once: net +7.
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        base + 7,
        "repeated deltas in extra must not be applied twice"
    );
}

/// Two movements with DIFFERENT ids but otherwise identical fields are two
/// distinct facts - content dedupe must key on identity for movements, not on
/// the serialised bytes alone.
#[test]
fn apply_remote_keeps_distinct_movements_that_share_their_fields() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let body = |id: &str| {
        serde_json::json!({
            "id": id, "item_id": "prod-coffee", "delta": 6,
            "reason": "restock", "source_terminal_id": null,
            "source_user_id": null, "store_id": "store-b",
            "created_at": "2026-01-15T00:00:00Z"
        })
    };
    // Same everything except the movement id: two genuine movements.
    let merged = serde_json::json!({
        "local": body("sm-a"),
        "remote": body("sm-b"),
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.movement", &merged);

    queue.apply_remote(&store, &remote).unwrap();

    let movements = store.list_stock_movements("prod-coffee", 10, 0).unwrap();
    let ids: Vec<&str> = movements.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&"sm-a"), "local movement must be applied");
    assert!(
        ids.contains(&"sm-b"),
        "a second movement with its own id must NOT be deduped away"
    );
}

/// Two identical payloads merge to an envelope with ONE fact; the appliers
/// must consume it (they walk envelope_deltas, so an absent second side is
/// fine) rather than fail on a null remote.
#[test]
fn apply_remote_consumes_a_merge_of_two_identical_payloads() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let base = inventory_qty(&store, "COFFEE");
    let local = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","delta":5}"#);
    let remote = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","delta":5}"#);
    let merged = crate::conflict::resolve_stock_crdt(&local, &remote).winner;

    queue.apply_remote(&store, &merged).unwrap();

    // One fact, applied once: +5, not +10 and not a parse failure.
    assert_eq!(inventory_qty(&store, "COFFEE"), base + 5);
}

/// A merge envelope can legitimately carry a null side (both inputs
/// unparseable -> Null/Null, or one side unparseable -> local/Null). A null
/// delta is "no fact", so the appliers must SKIP it rather than try to
/// deserialise it and abort the whole apply.
#[test]
fn apply_remote_skips_a_null_side_in_a_merge_envelope() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let base = inventory_qty(&store, "COFFEE");
    // local is a real adjustment, remote is null (the other replica had
    // nothing parseable to offer).
    let merged = serde_json::json!({
        "local": { "sku": "COFFEE", "delta": 4 },
        "remote": serde_json::Value::Null,
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.adjusted", &merged);

    queue
        .apply_remote(&store, &remote)
        .expect("a null side must be skipped, not abort the apply");

    assert_eq!(inventory_qty(&store, "COFFEE"), base + 4);
}

/// Both sides null is a valid merge of two unparseable inputs: there is no
/// fact to apply, so the apply SUCCEEDS as a no-op (the resolver's own
/// Null/Null shape - conflict_tests.rs).
#[test]
fn apply_remote_treats_both_null_sides_as_a_no_op() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let base = inventory_qty(&store, "COFFEE");
    let merged = serde_json::json!({
        "local": serde_json::Value::Null,
        "remote": serde_json::Value::Null,
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.adjusted", &merged);

    queue
        .apply_remote(&store, &remote)
        .expect("a merge with no fact to apply must still succeed");
    assert_eq!(inventory_qty(&store, "COFFEE"), base);
}

/// A NON-envelope payload that is null is still a malformed item and must be
/// reported, not silently swallowed - the null-skip only applies to a null
/// SIDE inside an envelope.
#[test]
fn apply_remote_still_rejects_a_bare_null_payload() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new("stock.adjusted", "null");
    assert!(
        queue.apply_remote(&store, &remote).is_err(),
        "a bare null stock payload is malformed and must fail visibly"
    );
}

#[test]
fn crdt_merge_end_to_end_resolve_to_apply() {
    // Full SYNC-05 path: resolve_conflict → apply_resolution (enqueue
    // merged winner) → apply_remote (consume merged payload). Both
    // deltas must survive the entire pipeline.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    // The LOCAL item must already be in the queue — apply_resolution
    // marks it resolved (mark_offline_resolved) and fails with NotFound
    // when no row exists (mirrors a real push-conflict where the local
    // item is a pending queue row).
    let local = queue
        .enqueue(&store, "stock.adjusted", r#"{"sku":"COFFEE","delta":10}"#)
        .unwrap();
    let remote = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","delta":-3}"#);

    // Step 1: resolve — merged winner carries both deltas.
    let resolved = crate::conflict::resolve_conflict(&local, &remote);
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(payload["merge_type"], "crdt_delta");

    // Step 2: persist — merged winner enqueued as a new pending item.
    queue.apply_resolution(&store, &resolved).unwrap();
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 1, "merged winner must be re-enqueued");
    let winner = &pending[0];
    assert_eq!(winner.action, "stock.adjusted");
    assert!(
        winner.payload.contains("crdt_delta"),
        "winner payload must keep the merge envelope"
    );

    // Step 3: consume — the normal remote dispatcher applies BOTH deltas.
    queue.apply_remote(&store, winner).unwrap();
    assert_eq!(inventory_qty(&store, "COFFEE"), 57, "50 + 10 - 3");
}

/// Replay idempotence of the merged-winner arm: the same stock
/// conflict presented twice (a duplicate push outcome, or the
/// immediate engine and the background daemon both applying the
/// conflict they each fetched) must enqueue the merged union ONCE.
/// The remote-won arm already receipt-guards its replay; the merged
/// arm minted a fresh winner id per resolution, so a replay queued
/// a second copy of the union for push. Replaying the very same
/// `ResolvedItem` must likewise be a benign no-op, not a UNIQUE
/// failure rolling the resolution back.
#[test]
fn merged_winner_resolution_replay_enqueues_the_union_once() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let local = queue
        .enqueue(&store, "stock.adjusted", r#"{"sku":"COFFEE","delta":10}"#)
        .unwrap();
    let remote = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","delta":-3}"#);

    queue.apply_push_conflict(&store, &local, &remote).unwrap();
    assert_eq!(
        store.list_pending_offline().unwrap().len(),
        1,
        "merged winner must be re-enqueued"
    );

    // Same conflict presented again: resolve mints a fresh winner
    // id, but the union it carries is the same effect.
    queue.apply_push_conflict(&store, &local, &remote).unwrap();
    assert_eq!(
        store.list_pending_offline().unwrap().len(),
        1,
        "replayed conflict must not enqueue the union a second time"
    );

    // The identical resolution object replayed: same winner id,
    // same union — a benign no-op, not an error.
    let resolved = crate::conflict::resolve_conflict(&local, &remote);
    queue.apply_resolution(&store, &resolved).unwrap();
    queue.apply_resolution(&store, &resolved).unwrap();
    assert_eq!(
        store.list_pending_offline().unwrap().len(),
        1,
        "replayed resolution must not enqueue the union again"
    );

    // A failed winner proves nothing landed and is never re-pushed,
    // so it must not suppress the recovery enqueue.
    let winner_id = store.list_pending_offline().unwrap()[0].id.clone();
    queue.mark_failed(&store, &winner_id, "rejected").unwrap();
    assert_eq!(store.list_pending_offline().unwrap().len(), 0);
    queue.apply_push_conflict(&store, &local, &remote).unwrap();
    assert_eq!(
        store.list_pending_offline().unwrap().len(),
        1,
        "a failed winner must not suppress the recovery enqueue"
    );

    // The same union under another tenant is that tenant's effect,
    // never suppressed by this tenant's queued copy.
    let mut other_tenant = crate::conflict::resolve_conflict(&local, &remote);
    other_tenant.winner.tenant_id = "store-b".to_string();
    queue.apply_resolution(&store, &other_tenant).unwrap();
    assert_eq!(
        store.list_pending_offline().unwrap().len(),
        2,
        "another tenant's identical union must still enqueue"
    );
}

/// Seed a product whose stock lives at TWO named locations via the canonical
/// per-location writer (summary {loc-a: 7, loc-b: 3}, aggregate 10).
fn seed_two_location_stock(store: &Store<'_>) -> String {
    let conn = store.conn();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('prod-loc', 'LOC-TWO', 'Loc Two', 100, 'USD',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    for loc in ["loc-a", "loc-b"] {
        conn.execute(
            "INSERT INTO inventory_locations (id, name, type, created_at, updated_at)
             VALUES (?1, ?1, 'store', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [loc],
        )
        .unwrap();
    }
    let tx = conn.unchecked_transaction().unwrap();
    for (loc, delta) in [("loc-a", 7), ("loc-b", 3)] {
        store
            .adjust_stock_at_location_with_reason(
                &tx,
                "LOC-TWO",
                delta,
                &kasirmu_core::inventory::LocationId::from(loc),
                Some("seed"),
                None,
                None,
                None,
            )
            .unwrap();
    }
    tx.commit().unwrap();
    store.product_id_by_sku("LOC-TWO").unwrap().unwrap()
}

fn location_carrying_crdt_winner() -> OfflineQueueItem {
    let local = OfflineQueueItem {
        id: "crdt-loc-local".into(),
        action: "stock.adjusted".into(),
        payload: r#"{"sku":"LOC-TWO","delta":10,"location_id":"loc-a"}"#.into(),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };
    let remote = OfflineQueueItem {
        id: "crdt-loc-remote".into(),
        action: "stock.adjusted".into(),
        payload: r#"{"sku":"LOC-TWO","delta":-3,"location_id":"loc-b"}"#.into(),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };
    crate::conflict::resolve_stock_crdt(&local, &remote).winner
}

/// The three per-location assertions every CRDT stock merge must satisfy.
fn assert_location_scoped_merge(store: &Store<'_>, pid: &str) {
    let conn = store.conn();
    let mut stmt = conn
        .prepare(
            "SELECT location_id, qty FROM stock_summary WHERE item_id = ?1 ORDER BY location_id",
        )
        .unwrap();
    let rows: Vec<(String, i64)> = stmt
        .query_map([pid], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    drop(stmt); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // 1. Each location row moved by its OWN delta (7+10, 3-3).
    assert_eq!(
        rows,
        vec![("loc-a".to_string(), 17), ("loc-b".to_string(), 0)],
        "per-location rows must carry their own deltas"
    );
    // 2. The legacy aggregate equals the SUM over BOTH locations.
    let sum: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(qty), 0) FROM stock_summary WHERE item_id = ?1",
            [pid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inventory_qty(store, "LOC-TWO"), 17);
    assert_eq!(sum, 17, "aggregate must equal the sum of both locations");
    // 3. Rows not collapsed into the canonical default location.
    let default_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            [
                pid,
                kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
            ],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(default_rows, 0, "no phantom row at the default location");
}

/// SYNC-05 regression (a04865100 follow-up): a CRDT conflict envelope whose
/// INNER local and remote objects each name a location_id must apply each
/// delta at its own location through the atomic pull path - the same
/// apply_remote_in_tx stock.adjusted arm the daemon pull uses.
#[test]
fn apply_remote_atomic_crdt_envelope_applies_location_scoped_deltas() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let pid = seed_two_location_stock(&store);
    let winner = location_carrying_crdt_winner();
    assert!(
        SyncQueue::new()
            .apply_remote_atomic(&store, &winner)
            .unwrap(),
        "merged crdt winner must apply"
    );
    assert_location_scoped_merge(&store, &pid);
}

/// Same envelope through the deprecated non-atomic apply_remote mirror -
/// both pull arms must treat location_id identically (and correctly).
#[test]
fn apply_remote_crdt_envelope_applies_location_scoped_deltas() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let pid = seed_two_location_stock(&store);
    let winner = location_carrying_crdt_winner();
    SyncQueue::new().apply_remote(&store, &winner).unwrap();
    assert_location_scoped_merge(&store, &pid);
}
/// Version-skew regression (SYNC-05): a CRDT envelope whose local side names
/// a location (ADR-19-aware terminal) and whose remote side is a bare
/// sku/delta from an older sender. The named delta must move its own row,
/// the unscoped delta must land at the canonical default location, and the
/// legacy aggregate must stay the SUM over every stock_summary row.
#[test]
fn apply_remote_atomic_crdt_envelope_mixed_location_and_unscoped_sides() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let pid = seed_two_location_stock(&store);
    let local = OfflineQueueItem {
        id: "crdt-mixed-local".into(),
        action: "stock.adjusted".into(),
        payload: r#"{"sku":"LOC-TWO","delta":10,"location_id":"loc-a"}"#.into(),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };
    let remote = OfflineQueueItem {
        id: "crdt-mixed-remote".into(),
        action: "stock.adjusted".into(),
        payload: r#"{"sku":"LOC-TWO","delta":5}"#.into(),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };
    let winner = crate::conflict::resolve_stock_crdt(&local, &remote).winner;
    assert!(
        SyncQueue::new()
            .apply_remote_atomic(&store, &winner)
            .unwrap(),
        "mixed crdt winner must apply"
    );

    let conn = store.conn();
    let qty_at = |loc: &str| -> i64 {
        conn.query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![pid, loc],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        qty_at("loc-a"),
        17,
        "located side moved its own row (7 + 10)"
    );
    assert_eq!(qty_at("loc-b"), 3, "unrelated named row untouched");
    assert_eq!(
        qty_at(kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID),
        5,
        "unscoped side landed at the canonical default location"
    );

    // Reader-writer agreement: aggregate equals the SUM over ALL rows.
    let sum: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(qty), 0) FROM stock_summary WHERE item_id = ?1",
            [pid.as_str()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inventory_qty(&store, "LOC-TWO"), 25);
    assert_eq!(sum, 25, "aggregate must equal the SUM over all rows");
}
// ── SYNC ingest policy: a remote settings write cannot plant credentials ──

/// Helper: a remote `settings.update` for an arbitrary key/value, as the
/// cloud server or a compromised peer would deliver it.
fn remote_settings_kv(id: &str, key: &str, value: &str) -> OfflineQueueItem {
    let payload = serde_json::json!({
        "key": key,
        "value": value,
        "terminal_id": "term-remote",
        "version": 3,
    });
    let mut item = OfflineQueueItem::new("settings.update", payload.to_string());
    item.id = id.into();
    // No created_at override: G3.3 orders by the item stamp, and a
    // remote write that must land over a local set carries a stamp
    // from after that set — minting now is that shape.
    item
}

/// The live hole: a `settings.update` carrying `machine_id` — the device-bound
/// KDF factor and trial lock — must NOT be applied. Fails against HEAD, where
/// the arm called `Settings::set` with no predicate at all.
#[test]
fn remote_settings_update_refuses_machine_id_and_keeps_local_value() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    Settings::set(store.conn(), "machine_id", "own-machine-fingerprint").unwrap();

    let outcome = queue
        .apply_remote_atomic_full(
            &store,
            &remote_settings_kv("ingest-mid", "machine_id", "PLANTED"),
        )
        .unwrap();
    assert_eq!(
        Settings::get(store.conn(), "machine_id")
            .unwrap()
            .as_deref(),
        Some("own-machine-fingerprint"),
        "a remote item must not overwrite this install's machine_id"
    );
    assert_eq!(
        outcome.settings_change, None,
        "a refused key must not be reported as a settings change either"
    );
}

/// Same for the lifecycle-manager prefixes: `local_api.secret` is the per-install
/// JWT signing key and `local_api.enabled` is manager-owned intent. Fails against
/// HEAD.
#[test]
fn remote_settings_update_refuses_local_api_and_lan_server_keys() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    Settings::set(store.conn(), "local_api.secret", "own-signing-secret").unwrap();

    for (id, key) in [
        ("ingest-las", "local_api.secret"),
        ("ingest-lae", "local_api.enabled"),
        ("ingest-lsb", "lan_server.bind"),
        ("ingest-sts", "sync_terminal_secret"),
        ("ingest-sti", "sync_terminal_id"),
        ("ingest-lak", "license.api_key"),
    ] {
        queue
            .apply_remote_atomic(&store, &remote_settings_kv(id, key, "PLANTED"))
            .unwrap();
        let value = Settings::get(store.conn(), key).unwrap();
        assert!(
            value.as_deref() != Some("PLANTED"),
            "{key} was applied from a remote sync item"
        );
    }
}

/// The regression guard for the queue suite: a refusal must not abort the batch,
/// so an ordinary key arriving alongside a planted one still lands — under BOTH
/// dispatchers, since the legacy `apply_remote` arm is a separate copy of the
/// logic.
#[test]
fn remote_settings_batch_continues_past_a_refused_key() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    Settings::set(store.conn(), "machine_id", "own-machine-fingerprint").unwrap();

    for (n, apply) in [("atomic", true), ("legacy", false)] {
        let key = format!("store.name-{n}");
        if apply {
            queue
                .apply_remote_atomic(
                    &store,
                    &remote_settings_kv("b-mid-a", "machine_id", "PLANTED"),
                )
                .unwrap();
            queue
                .apply_remote_atomic(
                    &store,
                    &remote_settings_kv("b-ok-a", "receipt.footer", "Terima kasih"),
                )
                .unwrap();
        } else {
            queue
                .apply_remote(
                    &store,
                    &remote_settings_kv("b-mid-l", "machine_id", "PLANTED"),
                )
                .unwrap();
            queue
                .apply_remote(
                    &store,
                    &remote_settings_kv("b-ok-l", "receipt.footer", "Terima kasih"),
                )
                .unwrap();
        }
        assert_eq!(
            Settings::get(store.conn(), "receipt.footer")
                .unwrap()
                .as_deref(),
            Some("Terima kasih"),
            "the ordinary key after a refused one must still apply ({n} dispatcher)"
        );
        assert_eq!(
            Settings::get(store.conn(), "machine_id")
                .unwrap()
                .as_deref(),
            Some("own-machine-fingerprint"),
            "{n} dispatcher must still refuse machine_id"
        );
        let _ = key;
    }
}

/// The refused key must be ABSENT, not merely unchanged: with no local value
/// seeded, a remote `settings.update` carrying a deny-listed key must leave no
/// row behind after the legacy (non-atomic) dispatcher runs — asserted by
/// reading the row back, because a warn line followed by a write is exactly
/// what a log-based assertion would pass on. Companion to
/// `remote_settings_batch_continues_past_a_refused_key`, which seeds a local
/// value and asserts it is retained; both must hold for the early-return
/// guard in the legacy settings arm to mean anything.
#[test]
fn legacy_apply_remote_leaves_a_refused_key_absent_from_the_database() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    for (id, key) in [
        ("ingest-absent-sak", "sync_api_key"),
        ("ingest-absent-mid", "machine_id"),
    ] {
        queue
            .apply_remote(&store, &remote_settings_kv(id, key, "PLANTED"))
            .unwrap();
        assert_eq!(
            Settings::get(store.conn(), key).unwrap(),
            None,
            "{key} was written by the legacy dispatcher despite the ingest policy refusal"
        );
    }
}

/// PIN OF A KNOWN HAZARD, NOT AN ENDORSEMENT. INVERT THIS TEST, DO NOT DELETE IT.
///
/// What the four refusal pins above prove is that the ingest gate refuses
/// SECRET_KEY_DENY_LIST, the device-bound ids and the two manager prefixes. What they do
/// not prove is the shape of the rule: IngestPolicy::RemoteSync is an EXCLUSION list over
/// an OPEN namespace (platform/core/src/settings/raw.rs:660-670), not an allow-list, so
/// every name the exclusion list does not carry — including names no screen can write
/// through the local doors but a peer can type into a payload — is admitted and written
/// through the bare Settings::set INSERT (raw.rs:98-114 delegating to raw.rs:37-45). The
/// applied key is the payload's own string, read verbatim at queue.rs:525-531.
///
/// Two properties make that serious, and they are the whole reason this is pinned in a
/// test rather than parked in a report:
///
/// 1. **The sender is not an authority.** Nothing in transport or sync_api signs or MACs
///    a settings item (platform/sync/src/queue.rs:24-26), and the server stores a pushed payload opaquely
///    (apps/cloud-server/src/sync_store.rs:462), so any peer inside the tenant — or the
///    server operator — can name the key.
/// 2. **The reader carries a bearer secret.** crates/kasirmu-core/src/sync_auth.rs:43 sends
///    `Authorization: Bearer <sync api key>` to whatever sync_server_url currently holds,
///    so planting that one name exfiltrates a credential without ever naming a credential
///    key. sync_enabled, pg_sync.host, pg_sync.user, pg_sync.dbname and redis.cache_ttl
///    are the same door in other shapes.
///
/// INVERTED, not deleted, 13-09-26, for the interim hazard-set fix (option B).
/// Read the five paragraphs above as the HISTORY of the finding: at 29f8f2634 this
/// test was GREEN and its greenness WAS the finding. Every assertion below now
/// carries the opposite polarity, so it is RED until the refusal lands — that red
/// set is the deliverable, and a pin asserting the door was shut before the code
/// shut it would have been a lie. After the hazard set lands, green here means the
/// opposite of what it meant at 29f8f2634: the planted row must NOT arrive, the
/// delta ledger must stay empty for the remote terminal, and the change must not be
/// published as SettingsUpdated. The fn name is kept, per the original instruction,
/// so the inversion reads as a flip in the diff rather than a deletion; rename it
/// (`remote_settings_update_refuses_a_key_the_exclusion_list_misses`) in the same
/// commit that turns it green.
#[test]
fn remote_settings_update_applies_a_key_the_exclusion_list_misses() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let planted = "https://sync-ingest-hazard.invalid/";
    let mine = "https://my-own-server.invalid/";
    Settings::set(store.conn(), "sync_server_url", mine).unwrap();

    // Positive control FIRST: the gate must still admit what normal operation
    // replicates, or every refusal below would pass for a gate that refuses
    // everything. Reversed polarity from the original, same purpose.
    assert!(
        IngestPolicy::RemoteSync.admits("ui.locale"),
        "ui.locale stopped being admitted - the refusals below would prove nothing"
    );

    // The hazard name, now required to be refused.
    assert!(
        !IngestPolicy::RemoteSync.admits("sync_server_url"),
        "RED UNTIL THE HAZARD SET LANDS: a peer must not be able to repoint this install's sync target"
    );

    let outcome = queue
        .apply_remote_atomic_full(
            &store,
            &remote_settings_kv("ingest-unlisted", "sync_server_url", planted),
        )
        .unwrap();

    assert_eq!(
        Settings::get(store.conn(), "sync_server_url")
            .unwrap()
            .as_deref(),
        Some(mine),
        "RED UNTIL THE HAZARD SET LANDS: an unsigned item must not overwrite the sync target"
    );
    assert_eq!(
        Settings::get_version(store.conn(), "sync_server_url", "term-remote").unwrap(),
        None,
        "RED UNTIL THE HAZARD SET LANDS: a refused key must not reach the delta ledger as an operator edit"
    );
    assert_eq!(
        outcome.settings_change.as_ref().map(|(k, _)| k.as_str()),
        None,
        "RED UNTIL THE HAZARD SET LANDS: a key that was not applied must not be published to the UI (SYNC-10)"
    );
}

/// The rest of the named hazard set - one refusal per name, all six on the door,
/// both dispatchers.
///
/// Not one of these is a credential, a device identity, or manager-owned, which is
/// exactly why they are admitted at HEAD and why this test is RED for every name in
/// the loop: an exclusion list over an open namespace can only refuse what its
/// author thought to name. Why each is worth a line despite that:
///
/// * sync_server_url - the reader carries a bearer secret
///   (crates/kasirmu-core/src/sync_auth.rs:43 sends Authorization: Bearer <sync api key>
///   to whatever this row says), so the plant exfiltrates a credential without
///   ever naming a credential key.
/// * sync_enabled - switches the transport on or off tenant-wide. The one name in
///   the set that had to be bought: it was the example a fold-leg pin used for
///   "an ordinary key", and the example moved to ui.locale
///   (raw_tests.rs:732-760) rather than the leg being deleted. Six doors, six
///   refusals, no silent member lost.
/// * pg_sync.host / pg_sync.user / pg_sync.dbname - repoint where this install
///   reads its reference data from. The password stays deny-listed; the destination
///   does not, and the destination is the half an attacker needs.
/// * redis.cache_ttl - an availability knob, included because severity is not the
///   criterion. The criterion is "a peer named it and nobody meant that".
///
/// None of the six is ever a queue producer on the paths that matter, so refusing
/// them at the ingest door drops no working traffic: sync_server_url's five writers
/// are crates/kasirmu-bridge/src/sync.rs:230, apps/mobile-tauri/src/commands/sync.rs:106
/// (delegating to that bridge writer), apps/desktop-tauri/src/sync_bootstrap.rs:92,
/// crates/kasirmu-core/src/sync_auth.rs:657 and platform/sync/src/daemon_tick.rs:392,
/// none of which calls Store::enqueue_settings_update_superseding
/// (crates/kasirmu-core/src/db/offline/enqueue.rs:326). That is what makes this set safe to
/// refuse while the wider allow-list is not.
#[test]
fn remote_settings_update_refuses_the_named_hazard_set() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    // Six names, six legs. The count is the point: a set that quietly loses a
    // member is how the twelve stayed a twelve, so the list length is asserted
    // below rather than trusted.
    let hazard = [
        ("hz-url", "sync_server_url"),
        ("hz-enabled", "sync_enabled"),
        ("hz-pg-host", "pg_sync.host"),
        ("hz-pg-user", "pg_sync.user"),
        ("hz-pg-dbname", "pg_sync.dbname"),
        ("hz-redis-ttl", "redis.cache_ttl"),
    ];
    // Every name is measured before anything is asserted, so ONE red run lists every
    // hazard name the gate still lets through. A per-name assert stops at the first,
    // which is a poor instrument for a fix that has to cover all six.
    let mut open: Vec<String> = Vec::new();
    for (id, key) in hazard {
        let admitted = IngestPolicy::RemoteSync.admits(key);
        let outcome = queue
            .apply_remote_atomic_full(&store, &remote_settings_kv(id, key, "PLANTED"))
            .unwrap();
        let row = Settings::get(store.conn(), key).unwrap();
        let delta = Settings::get_version(store.conn(), key, "term-remote").unwrap();
        let published = outcome
            .settings_change
            .as_ref()
            .map(|(k, _)| k.as_str().to_string());
        if admitted || row.is_some() || delta.is_some() || published.is_some() {
            open.push(format!(
                "{key} (admits={admitted}, row={row:?}, delta={delta:?}, published_to_ui={published:?})"
            ));
        }
    }
    // The legacy arm carries its own copy of the settings logic, so the refusal has
    // to hold there too - same fixture as
    // legacy_apply_remote_leaves_a_refused_key_absent_from_the_database.
    for (id, key) in [
        ("hz-legacy-url", "sync_server_url"),
        ("hz-legacy-ttl", "redis.cache_ttl"),
    ] {
        queue
            .apply_remote(&store, &remote_settings_kv(id, key, "PLANTED"))
            .unwrap();
        if Settings::get(store.conn(), key).unwrap().is_some() {
            open.push(format!("{key} (written by the LEGACY dispatcher)"));
        }
    }
    // The count is pinned as well as the behaviour: a hazard list that quietly
    // loses a member keeps every other leg green, and the change still reads as
    // the one that was briefed. Six names, six legs on the atomic door.
    assert_eq!(hazard.len(), 6, "the named hazard set is six doors");
    assert!(
        open.is_empty(),
        "RED UNTIL THE HAZARD SET LANDS: {} refusal checks are still open across the six hazard names (six on the atomic door, two on the legacy door): {:?}",
        open.len(),
        open
    );
}

/// The half that must NEVER regress: the names ordinary operation actually puts on
/// the wire have to keep applying from a peer - row, delta row, and the
/// SettingsUpdated report. Green at HEAD, green after the refusal lands; red here
/// means replication broke, not that a door opened. Every name below is one of the
/// twelve a screen writes today, with its call site pinned by
/// ingestible_keys_cover_the_ui_egress_call_sites.
#[test]
fn remote_settings_still_applies_the_names_normal_operation_replicates() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let twelve = [
        ("leg-locale", "ui.locale", "id"),
        ("leg-survey", "exit_survey.last_response", "fine"),
        ("leg-prev-ver", "updater.previous_version", "0.0.36"),
        (
            "leg-backup-path",
            "updater.last_backup_path",
            "/var/lib/oz/back.kasirpkg",
        ),
        ("leg-low-stock", "inventory.low_stock_threshold", "5"),
        (
            "leg-pref-wh",
            "inventory.deduction_prefer_warehouse",
            "true",
        ),
        ("leg-sound", "kds.sound_enabled", "true"),
        ("leg-yellow", "kds.yellow_threshold_min", "10"),
        ("leg-red", "kds.red_threshold_min", "20"),
        ("leg-auto-ack", "kds.auto_acknowledge", "false"),
        ("leg-density", "kds.density", "3"),
        ("leg-course", "restaurant.course_firing", "true"),
    ];
    for (n, (id, key, value)) in twelve.into_iter().enumerate() {
        assert!(
            IngestPolicy::RemoteSync.admits(key),
            "{key} is a name the UI replicates and the ingest gate now refuses it"
        );
        let outcome = queue
            .apply_remote_atomic_full(&store, &remote_settings_kv(id, key, value))
            .unwrap();
        assert_eq!(
            Settings::get(store.conn(), key).unwrap().as_deref(),
            Some(value),
            "{key} must still apply from a remote item"
        );
        assert_eq!(
            Settings::get_version(store.conn(), key, "term-remote").unwrap(),
            Some(1),
            "{key} must still write its delta row"
        );
        assert_eq!(
            outcome.settings_change.as_ref().map(|(k, _)| k.as_str()),
            Some(key),
            "{key} must still be reported as a settings change"
        );
        let _ = n;
    }
}

/// The two refusal legs that already work, restated INSIDE this change so the
/// hazard-set extension is proved to add a refusal without subtracting one. A
/// deny-listed credential, a device-bound identity and a manager-owned prefix name
/// are refused by the same accessor on the same door as the hazard set - if the
/// new arm ever replaces the shared rule instead of standing under it, this goes
/// red first. Green at HEAD and expected green after.
#[test]
fn remote_settings_refusal_legs_stay_closed_beside_the_hazard_set() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    for (id, key) in [
        ("leg-token", "sync.auth_token"),
        ("leg-pg-pass", "pg_sync.password"),
        ("leg-redis-url", "redis.url"),
        ("leg-mid", "machine_id"),
        ("leg-sti", "sync_terminal_id"),
        ("leg-lae", "local_api.enabled"),
        ("leg-lsb", "lan_server.bind"),
    ] {
        assert!(
            !IngestPolicy::RemoteSync.admits(key),
            "{key} stopped being refused - the hazard set must not displace the existing rule"
        );
        let outcome = queue
            .apply_remote_atomic_full(&store, &remote_settings_kv(id, key, "PLANTED"))
            .unwrap();
        assert_eq!(
            Settings::get(store.conn(), key).unwrap(),
            None,
            "{key} must not be created by a remote item"
        );
        assert_eq!(
            outcome.settings_change.as_ref().map(|(k, _)| k.as_str()),
            None,
            "{key} must not be published as a settings change"
        );
    }
}

/// DRIFT SURFACE, stated rather than allowed to look authoritative. The list below
/// is derived from UI call sites that NOTHING reconciles against the ingest gate -
/// the same class of defect the two hand-copied shell deny lists were, all night.
/// It cannot be expressed as a code assertion (the callers are TypeScript, the gate
/// is Rust, and no build step reads one to generate the other), so it is a
/// documented enumeration naming each key and the line that writes it, and it
/// asserts the one property that must survive any shape of refusal: every name the
/// UI puts on the wire is admitted at the ingest door. The day a refusal list
/// covers one of these, this goes red instead of replication breaking quietly.
///
/// And the honesty clause, because the count matters more than the code: this is a
/// census of what someone thought to TRACE, not of what a caller can SEND. Both
/// shells' setters take an arbitrary key string from the renderer
/// (crates/kasirmu-bridge/src/settings.rs run_set_setting / set_setting_scoped /
/// set_settings_scoped, apps/mobile-tauri/src/commands/settings.rs) and hand it to
/// the one enqueue funnel, so the reachable egress surface is every setting the UI
/// can write - see .agents/egress-surface.md for the enumeration and the size. A
/// full allow-list must be built against THAT number, not against the twelve.
#[test]
fn ingestible_keys_cover_the_ui_egress_call_sites() {
    let traced: &[(&str, &str)] = &[
        (
            "ui.locale",
            "ui/src/features/settings/sections/GeneralSection.tsx:50",
        ),
        (
            "exit_survey.last_response",
            "ui/src/components/ExitSurveyModal.tsx:54",
        ),
        (
            "updater.previous_version",
            "ui/src/utils/updater-manifest.ts:74",
        ),
        (
            "updater.last_backup_path",
            "ui/src/utils/updater-manifest.ts:77",
        ),
        (
            "inventory.low_stock_threshold",
            "ui/src/features/settings/workspace-cards/WorkspaceInventorySettings.tsx:98",
        ),
        (
            "inventory.deduction_prefer_warehouse",
            "ui/src/features/settings/workspace-cards/WorkspaceInventorySettings.tsx:99",
        ),
        (
            "kds.sound_enabled",
            "ui/src/features/settings/workspace-cards/WorkspaceKdsSettings.tsx:137",
        ),
        (
            "kds.yellow_threshold_min",
            "ui/src/features/settings/workspace-cards/WorkspaceKdsSettings.tsx:138",
        ),
        (
            "kds.red_threshold_min",
            "ui/src/features/settings/workspace-cards/WorkspaceKdsSettings.tsx:139",
        ),
        (
            "kds.auto_acknowledge",
            "ui/src/features/settings/workspace-cards/WorkspaceKdsSettings.tsx:188",
        ),
        (
            "kds.density",
            "ui/src/features/settings/workspace-cards/WorkspaceKdsSettings.tsx:196",
        ),
        (
            "restaurant.course_firing",
            "ui/src/features/settings/workspace-cards/WorkspaceRestaurantPosSettings.tsx:114",
        ),
    ];
    assert_eq!(traced.len(), 12, "the traced egress census is twelve names");
    for (key, site) in traced {
        assert!(
            IngestPolicy::RemoteSync.admits(key),
            "{key} ({site}) is a name the UI puts on the wire today; refusing it at ingest silently stops it replicating"
        );
        // The site string above is the only record of WHERE the name is written,
        // so it has to be true: both updater entries once pointed at the
        // update banner's old location under the view layer, a file that has not
        // existed since the banner moved to the app shell, and two kds entries named the
        // right FILE with a prose tail instead of a line. Nothing read the
        // strings, so the list decayed silently and a future reader chasing a key
        // was sent to a path that 404s. Resolve the FILE half — the line number
        // will keep drifting, existence will not.
        //
        // Walk up until the directory that CONTAINS `ui/` is found. Not "while a
        // Cargo.toml exists": this crate lives two levels below the root
        // (`platform/sync`), the middle level has no manifest, and stopping there
        // resolved every path against `platform/` — a check that can only fail.
        let mut repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        while !repo_root.join("ui").is_dir() {
            match repo_root.parent() {
                Some(parent) => repo_root = parent,
                None => break,
            }
        }
        let path = site.split(':').next().unwrap_or(site);
        assert!(
            repo_root.join(path).exists(),
            "the call site recorded for {key} does not exist: {site} (resolved against {}).              Update the path to wherever the UI actually writes this key.",
            repo_root.display()
        );
    }
}

/// The asymmetry this change deliberately creates, asserted in the direction that
/// is easy to break by accident: a name refused FROM THE NETWORK must still travel
/// IN A PACKAGE.
///
/// A restore legitimately contains whatever the app owns, so narrowing
/// PortablePackage would break restores - which is why the six hazard names are
/// refused by the RemoteSync arm alone, and why they are declared as a THIRD list
/// (keys::PEER_NAMED_HAZARD_KEYS) rather than folded into
/// is_non_exportable_setting_key, which both arms share. Fold them in and this
/// test is the thing that goes red, which is the point: the two lanes look
/// tidier side by side and a backup stops restoring a sync target.
///
/// Also the drift canary for the shared-predicate problem the interim fix has to
/// live with: admits() answers BOTH the ingest door and the two egress doors, so
/// refusing a name here stops it being OFFERED as well as APPLIED. That is the
/// symmetric behaviour the two egress call sites were written to demand, and none
/// of these six names is produced by a UI setter today (see
/// .agents/egress-surface.md), so it costs no working traffic - but it is a real
/// narrowing of the egress surface, and this is where it is recorded.
#[test]
fn a_hazard_name_refused_from_the_network_still_travels_in_a_package() {
    for key in [
        "sync_server_url",
        "sync_enabled",
        "pg_sync.host",
        "pg_sync.user",
        "pg_sync.dbname",
        "redis.cache_ttl",
    ] {
        assert!(
            !IngestPolicy::RemoteSync.admits(key),
            "{key} must be refused by remote sync"
        );
        // This ONE assertion is also the shape check: PortablePackage refuses
        // exactly the shared credential list, the device list and the two manager
        // prefixes, and nothing else. So an admits here proves the name is on none
        // of them - the hazard refusal belongs to one lane only - without this
        // crate reaching across a dependency edge it does not have (platform-sync
        // deliberately has no platform-core edge; queue.rs imports the policy
        // through the kasirmu_core::settings facade, and reaching for
        // platform_core::settings::keys here would build one).
        //
        // The same boolean therefore carries two facts, and the pair is what a
        // future fold of these names into is_non_exportable_setting_key breaks:
        // the moment the hazard list joins the shared list, PortablePackage stops
        // admitting and this test goes red on the line above.
        assert!(
            IngestPolicy::PortablePackage.admits(key),
            "{key} must STILL travel in a portable package: a refusal here means it was folded into the shared exclusion rule, and restores break"
        );
    }
}
// ── C4 / slice S1: refund_sale, void_sale, payment.recorded ───
//
// Every arm below is idempotent on the EFFECT's own durable row, never on
// the queue receipt: `sync_applied_items` records delivery, not effect.

/// The canonical default location id, mirrored here so the assertions below
/// read as "the fallback location" rather than as a magic string.
const DEFAULT_LOC: &str = "01926b3a-0000-7000-8000-000000000001";

fn payments_row_count(store: &Store<'_>) -> i64 {
    store
        .conn()
        .query_row("SELECT COUNT(*) FROM payments", [], |row| row.get(0))
        .unwrap()
}

fn sales_row_count(store: &Store<'_>) -> i64 {
    store
        .conn()
        .query_row("SELECT COUNT(*) FROM sales", [], |row| row.get(0))
        .unwrap()
}

fn refunds_row_count(store: &Store<'_>, refund_id: &str) -> i64 {
    store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM refunds WHERE id = ?1",
            [refund_id],
            |row| row.get(0),
        )
        .unwrap()
}

fn loyalty_points(store: &Store<'_>) -> i64 {
    store
        .conn()
        .query_row(
            "SELECT points FROM loyalty_accounts WHERE customer_id = 'cust-1'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// CRM-06: the customer's lifetime spend, in base currency.
fn customer_total_spent(store: &Store<'_>) -> i64 {
    store
        .conn()
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-1'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

fn sale_status(store: &Store<'_>, sale_id: &str) -> String {
    store
        .conn()
        .query_row("SELECT status FROM sales WHERE id = ?1", [sale_id], |row| {
            row.get(0)
        })
        .unwrap()
}

/// Insert a sale row in `status` with everything the sync arms read.
fn seed_sale_row(store: &Store<'_>, sale_id: &str, status: &str) {
    store
        .conn()
        .execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                tendered_minor, discount_percent, discount_label, user_id,
                                created_at, updated_at, subtotal_minor, tax_total_minor, version)
             VALUES (?1, 1000, 'USD', 1, ?2, 'CASH', 1000, 0, NULL, 'user-1',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0, 1)",
            rusqlite::params![sale_id, status],
        )
        .unwrap();
}

/// Seed one COMPLETED sale carrying a deduction of `qty` COFFEE units at the
/// canonical default location, plus the LOY-06 award of 100 points.
///
/// The `deduction_locations` JSON is the shape a refund's location credit
/// reads; the loyalty `earn` row is what a refund reversal looks for.
fn seed_refundable_sale(store: &Store<'_>, sale_id: &str, qty: i64) {
    let conn = store.conn();
    conn.execute(
        "INSERT INTO customers (id, name, notes, created_at, updated_at)
         VALUES ('cust-1', 'Alice', '', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                           tendered_minor, discount_percent, discount_label, user_id, customer_id,
                           created_at, updated_at, subtotal_minor, tax_total_minor,
                           deduction_locations, version)
         VALUES (?1, 1000, 'USD', 1, 'completed', 'CARD', 1000, 0, NULL, 'user-1', 'cust-1',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 1000, 0, ?2, 1)",
        rusqlite::params![
            sale_id,
            format!(
                "{{\"lines\":[{{\"sale_line_id\":\"sl-1\",\"sku\":\"COFFEE\",\"deductions\":[{{\"location_id\":\"{DEFAULT_LOC}\",\"qty\":{qty}}}]}}]}}"
            ),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency,
                                 line_position, tax_minor, store_id)
         VALUES ('sl-1', ?1, 'COFFEE', ?2, 350, 1000, 'USD', 1, 0, NULL)",
        rusqlite::params![sale_id, qty],
    )
    .unwrap();
    store.earn_points("cust-1", sale_id, 1000).unwrap();
}

/// Deduct one COFFEE unit at the canonical default location, the way the sale
/// this file seeds would have done it (the canonical per-location writer, not
/// the deprecated aggregate stamp).
fn deduct_one_coffee(store: &Store<'_>) {
    let tx = store.conn().unchecked_transaction().unwrap();
    store
        .adjust_stock_at_location_with_reason(
            &tx,
            "COFFEE",
            -1,
            &kasirmu_core::inventory::LocationId::from(DEFAULT_LOC),
            Some("sale"),
            None,
            None,
            None,
        )
        .unwrap();
    tx.commit().unwrap();
}

/// The payload shape a remote `refund_sale` item carries: the WHOLE refund,
/// primary key included.
fn refund_payload(refund_id: &str, sale_id: &str) -> String {
    format!(
        concat!(
            "{{\"id\":\"{}\",\"sale_id\":\"{}\",\"total_minor\":1000,\"currency\":\"USD\",",
            "\"reason\":\"damaged\",\"note\":\"\",\"processed_by\":\"user-1\",",
            "\"created_at\":\"2026-01-02T00:00:00.000Z\",\"lines\":[{{\"id\":\"rl-1\",",
            "\"sale_line_id\":\"sl-1\",\"sku\":\"COFFEE\",\"qty\":1,\"unit_minor\":350,",
            "\"line_minor\":350,\"currency\":\"USD\",",
            "\"created_at\":\"2026-01-02T00:00:00.000Z\"}}]}}"
        ),
        refund_id, sale_id
    )
}

/// The payload shape for a PARTIAL remote refund: [refund_payload] at a
/// caller-chosen total, so the proportional reversals are non-trivial and a
/// second application is distinguishable from the first.
fn refund_payload_with_total(refund_id: &str, sale_id: &str, total_minor: i64) -> String {
    format!(
        concat!(
            "{{\"id\":\"{}\",\"sale_id\":\"{}\",\"total_minor\":{},\"currency\":\"USD\",",
            "\"reason\":\"damaged\",\"note\":\"\",\"processed_by\":\"user-1\",",
            "\"created_at\":\"2026-01-02T00:00:00.000Z\",\"lines\":[{{\"id\":\"rl-1\",",
            "\"sale_line_id\":\"sl-1\",\"sku\":\"COFFEE\",\"qty\":1,\"unit_minor\":350,",
            "\"line_minor\":350,\"currency\":\"USD\",",
            "\"created_at\":\"2026-01-02T00:00:00.000Z\"}}]}}"
        ),
        refund_id, sale_id, total_minor
    )
}

/// C4 (CRM-06 follow-up): a remote `refund_sale` against a database that HAS
/// the sale must reverse the customer's lifetime spend exactly once, not only
/// the loyalty points. The sync arm used to reverse the points and skip the
/// spend reversal that `Store::create_refund` applies on the originator, so
/// one refund produced two different customer totals depending on which
/// terminal applied it.
#[test]
fn apply_remote_atomic_refund_reverses_customer_lifetime_spend_once() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-spend-1", 1);
    deduct_one_coffee(&store);
    // The sale-completion hook accrues the customer's base-currency spend.
    // seed_refundable_sale writes the sale row directly, so accrue it here.
    store
        .conn()
        .execute(
            "UPDATE customers SET total_spent_minor = 1000 WHERE id = 'cust-1'",
            [],
        )
        .unwrap();
    assert_eq!(loyalty_points(&store), 100);
    assert_eq!(customer_total_spent(&store), 1000);
    let queue = SyncQueue::new();

    // 400 of the 1000 sale: both reversals are proportional, so applying the
    // effect twice would be visible in the numbers rather than masked by a
    // full clawback.
    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-spend-1", "sale-spend-1", 400),
    );
    let outcome = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect("refund_sale must apply, not dead-letter as unsupported");
    assert!(outcome.applied);

    assert_eq!(loyalty_points(&store), 60, "100 earned minus 40 reversed");
    assert_eq!(
        customer_total_spent(&store),
        600,
        "1000 accrued minus the 400 refunded, in base currency"
    );

    // A re-apply changes NEITHER figure.
    let replay = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect("a replayed refund must not error");
    assert!(
        !replay.applied,
        "the replay is absorbed by the refunds.id probe"
    );
    assert_eq!(loyalty_points(&store), 60, "no second points reversal");
    assert_eq!(
        customer_total_spent(&store),
        600,
        "no second spend reversal"
    );
}

/// C4: a remote `refund_sale` against a database that HAS the sale credits
/// stock exactly once, mints exactly one refunds row, and reverses loyalty
/// once; a re-apply is a no-op on all three.
#[test]
fn apply_remote_atomic_refund_credits_stock_once_and_replay_is_noop() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-refund-1", 1);
    // The sale deducted 1 unit, so stock sits at 49 before the refund.
    deduct_one_coffee(&store);
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new("refund_sale", refund_payload("refund-1", "sale-refund-1"));
    let outcome = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect("refund_sale must apply, not dead-letter as unsupported");
    assert!(outcome.applied);

    assert_eq!(inventory_qty(&store, "COFFEE"), 50, "stock credited once");
    assert_eq!(refunds_row_count(&store, "refund-1"), 1, "one refunds row");
    assert_eq!(loyalty_points(&store), 0, "100 earned minus 100 reversed");

    // A replay is a no-op: same stock, same row count, same points.
    let replay = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect("a replayed refund must not error");
    assert!(
        !replay.applied,
        "the replay is absorbed by the refunds.id probe"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
    assert_eq!(refunds_row_count(&store, "refund-1"), 1);
    assert_eq!(loyalty_points(&store), 0);
}

/// The replicated refund ROW carries the LOCAL sale's tenant.
///
/// `refunds.tenant_id` is RLS-covered in PostgreSQL
/// (scripts/db/generate-pg-migration.py RLS_TABLES), so a refund left at the
/// column DEFAULT is invisible to its own tenant — or visible to another one.
/// The tenant is read from the local `sales` row the arm already requires, the
/// same source the originator stamped, so both terminals agree.
#[test]
fn apply_remote_atomic_refund_stamps_the_local_sale_tenant() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-tenant-1", 1);
    deduct_one_coffee(&store);
    store
        .conn()
        .execute(
            "UPDATE sales SET tenant_id = 'store-9' WHERE id = 'sale-tenant-1'",
            [],
        )
        .unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-tenant-1", "sale-tenant-1"),
    );
    assert!(
        queue
            .apply_remote_atomic_full(&store, &remote)
            .expect("refund_sale must apply, not dead-letter as unsupported")
            .applied
    );

    let stored: String = store
        .conn()
        .query_row(
            "SELECT tenant_id FROM refunds WHERE id = ?1",
            ["refund-tenant-1"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored, "store-9",
        "the replicated refund row carries the LOCAL sale's tenant"
    );
}

/// C4: a refund whose sale is ABSENT on this terminal applies the EFFECT and
/// returns Ok, without inserting a refunds row (the FK forbids one) and
/// without fabricating a sales row.
#[test]
fn apply_remote_atomic_refund_without_the_sale_applies_the_effect() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-orphan", "sale-not-here"),
    );
    let outcome = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect("an absent sale is a topology fact, not a malformed payload");
    assert!(outcome.applied);

    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        51,
        "the effect lands even with no sale row"
    );
    assert_eq!(refunds_row_count(&store, "refund-orphan"), 0);
    assert_eq!(sales_row_count(&store), 0, "no sales row may be fabricated");
}

/// C64 closing evidence, sync side: the `refund_sale` with-sale arm REVERSES
/// customer lifetime spend for ANY sale row it finds — it carries no status
/// predicate — so its safety does not rest on the arm itself but on a
/// TOPOLOGY invariant: no sync arm ever INSERTs a `sales` row.
///
/// The C64 investigation (commit 0adb58ddf) closed the item on the bridge
/// guard alone (`process_refund_unchecked` refuses a non-completed sale).
/// That guard is real, but a replicated refund does not pass through it. This
/// test records the SECOND guard the sync lane relies on, so a future arm that
/// starts materialising `sales` rows from the wire is caught here:
///
///   1. every arm that names a sale (`complete_sale`, `finalize_sale`,
///      `void_sale`, `refund_sale`, `payment.recorded`) UPDATES or reads an
///      existing row and is guarded so it never inserts one;
///   2. an INCOMING `refund_sale` therefore finds a row only where a local
///      checkout minted it, and that terminal had to complete the sale before
///      its own bridge would enqueue the refund — so the accrual the reversal
///      nets against is already present and the `MAX(..., 0)` floor cannot be
///      reached;
///   3. where no row exists the refund takes `credit_refund_effect_without_sale`
///      (stock only, never customer spend).
///
/// The NULL status predicate is asserted directly so the trust boundary is
/// visible rather than assumed: seed a PENDING sale row with an accrued base
/// and the replicated refund still reverses the spend, exactly as it would for
/// a completed one.
#[test]
fn apply_remote_atomic_refund_reverses_spend_for_any_status_and_never_mints_a_sale() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    // A PENDING sale row (the shape the with-sale arm tests for) with the
    // customer's spend already accrued, as if a local completion had run.
    seed_sale_row(&store, "sale-pending-1", "pending");
    store
        .conn()
        .execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, \
                                     line_position, tax_minor, store_id) \
             VALUES ('sl-1', 'sale-pending-1', 'COFFEE', 1, 350, 1000, 'USD', 1, 0, NULL)",
            [],
        )
        .unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO customers (id, name, notes, total_spent_minor, created_at, updated_at) \
             VALUES ('cust-1', 'Alice', '', 1000, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    store
        .conn()
        .execute(
            "UPDATE sales SET customer_id = 'cust-1', base_total_minor = 1000 \
             WHERE id = 'sale-pending-1'",
            [],
        )
        .unwrap();
    assert_eq!(customer_total_spent(&store), 1000);

    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-pending-1", "sale-pending-1", 400),
    );
    assert!(
        queue
            .apply_remote_atomic_full(&store, &remote)
            .expect("a refund against an existing row applies")
            .applied
    );

    // The arm reversed the spend WITHOUT asking the row's status: 1000 - 400.
    assert_eq!(
        customer_total_spent(&store),
        600,
        "the with-sale arm carries no status predicate — it nets against any row it finds"
    );
    assert_eq!(
        sale_status(&store, "sale-pending-1"),
        "pending",
        "the refund must not transition the sale it reverses"
    );
    assert_eq!(
        sales_row_count(&store),
        1,
        "exactly the row the test seeded — the arm mints none"
    );
}

/// The other half of the C64 sync invariant: an incoming `refund_sale` for a
/// sale this terminal has NO row for reverses NO customer spend, because it
/// routes to `credit_refund_effect_without_sale` (stock only).
///
/// This is why the absent-sale topology is safe even though the with-sale arm
/// has no status guard: the two arms partition on row EXISTENCE, and existence
/// is exactly the terminal that already accrued.
#[test]
fn apply_remote_atomic_refund_without_a_row_reverses_no_spend() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    // The customer exists with an accrued balance, but NO sale row does.
    store
        .conn()
        .execute(
            "INSERT INTO customers (id, name, notes, total_spent_minor, created_at, updated_at) \
             VALUES ('cust-1', 'Alice', '', 1000, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-orphan-2", "sale-not-here-2", 400),
    );
    assert!(
        queue
            .apply_remote_atomic_full(&store, &remote)
            .expect("an absent sale is a topology fact, not a malformed payload")
            .applied
    );
    assert_eq!(
        customer_total_spent(&store),
        1000,
        "with no sale row the arm credits stock only and leaves spend untouched"
    );
    assert_eq!(sales_row_count(&store), 0, "no sales row may be fabricated");
}

/// C4: `void_sale` moves an active sale to voided, and a replay is a no-op.
#[test]
fn apply_remote_atomic_void_sale_moves_active_to_voided_and_replay_is_noop() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-void-1", "active");

    let remote = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-void-1"}"#);
    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(sale_status(&store, "sale-void-1"), "voided");

    // A replay under a FRESH queue id must still be a benign no-op rather
    // than an error. C3 moved WHERE it is recognised: the receipt is keyed
    // on the effect (`sale:sale-void-1:void`), so the second delivery is
    // caught by the effect probe before the arm runs and reports
    // `applied: false` — it is the same effect, already applied. The
    // invariant this test protects is unchanged and is asserted below: the
    // status is still voided and nothing was re-applied.
    let replay = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-void-1"}"#);
    assert!(replay.id != remote.id);
    assert!(
        !queue.apply_remote_atomic(&store, &replay).unwrap(),
        "the same effect under a fresh item id is recognised as already applied"
    );
    assert_eq!(sale_status(&store, "sale-void-1"), "voided");
}

/// C4: a void of a COMPLETED sale is a conflict, not a silent Ok - it must
/// dead-letter visibly instead of being consumed.
#[test]
fn apply_remote_atomic_void_of_a_completed_sale_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-done-1", "completed");

    let remote = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-done-1"}"#);
    let err = queue
        .apply_remote_atomic(&store, &remote)
        .expect_err("a paid sale must not be voided by a remote item");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert_eq!(sale_status(&store, "sale-done-1"), "completed");
}

/// C4: `payment.recorded` with an idempotency key inserts one row, and a
/// re-application inserts none.
#[test]
fn apply_remote_atomic_payment_with_key_inserts_once_and_replay_inserts_none() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-pay-1", "completed");

    let payload = r#"{"id":"pay-1","sale_id":"sale-pay-1","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z","idempotency_key":"idem-1"}"#;
    let remote = OfflineQueueItem::new("payment.recorded", payload);
    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(payments_row_count(&store), 1);

    // Same key, DIFFERENT row id: the key is the stronger identity, so the
    // tender is recognised as already present and no second row is written.
    let replay_payload = r#"{"id":"pay-2","sale_id":"sale-pay-1","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z","idempotency_key":"idem-1"}"#;
    let replay = OfflineQueueItem::new("payment.recorded", replay_payload);
    assert!(queue.apply_remote_atomic(&store, &replay).unwrap());
    assert_eq!(payments_row_count(&store), 1, "no second payments row");
}

/// C4: without a key the payment's own primary key is the identity.
#[test]
fn apply_remote_atomic_payment_without_a_key_probes_its_id() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-pay-2", "completed");

    let payload = r#"{"id":"pay-3","sale_id":"sale-pay-2","method":"CASH","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z"}"#;
    let remote = OfflineQueueItem::new("payment.recorded", payload);
    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(payments_row_count(&store), 1);

    // Same effect under a fresh item id: C3's effect key (`payment:pay-3`)
    // recognises the tender before the arm runs, so this reports
    // `applied: false` — the effect landed once. The invariant is the row
    // count, asserted here.
    let replay = OfflineQueueItem::new("payment.recorded", payload);
    assert!(!queue.apply_remote_atomic(&store, &replay).unwrap());
    assert_eq!(payments_row_count(&store), 1);
}

/// C4: a payment whose sale is ABSENT has nothing to do and must return Ok
/// (no payments row is insertable - the FK forbids it - and no sale may be
/// fabricated to make one fit).
#[test]
fn apply_remote_atomic_payment_without_the_sale_is_a_benign_noop() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let payload = r#"{"id":"pay-orphan","sale_id":"sale-not-here","method":"CASH","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z"}"#;
    let remote = OfflineQueueItem::new("payment.recorded", payload);
    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(payments_row_count(&store), 0);
    assert_eq!(sales_row_count(&store), 0);
}

/// C4 legacy parity: the non-atomic `apply_remote` mirror consumes the same
/// three actions instead of warning them away.
#[test]
fn apply_remote_legacy_consumes_the_three_new_arms() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-legacy-1", 1);
    deduct_one_coffee(&store);
    let queue = SyncQueue::new();

    queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new("refund_sale", refund_payload("refund-l1", "sale-legacy-1")),
        )
        .unwrap();
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
    assert_eq!(refunds_row_count(&store, "refund-l1"), 1);

    queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new(
                "payment.recorded",
                r#"{"id":"pay-l1","sale_id":"sale-legacy-1","method":"CASH","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z"}"#,
            ),
        )
        .unwrap();
    assert_eq!(payments_row_count(&store), 1);

    // The legacy mirror applies a void on an active sale and absorbs the
    // replay, exactly as the atomic arm does.
    seed_sale_row(&store, "sale-legacy-void", "active");
    let void = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-legacy-void"}"#);
    queue.apply_remote(&store, &void).unwrap();
    queue.apply_remote(&store, &void).unwrap();
    assert_eq!(sale_status(&store, "sale-legacy-void"), "voided");
}

// ── C3 S4: the origin gate — a self-originated pull is not applied ────

/// THE DEFECT, ASSERTED DIRECTLY. A terminal that pushes a `complete_sale`
/// pulls its own item back; before this slice the arm deducted the stock a
/// second time. On the tablet the daemons and checkout share one database, so
/// the duplicate landed on the very inventory the sale already reduced.
///
/// The skip must also be RECEIPTED: an unreceipted return would re-run on
/// every page, so the receipt is as much a part of the fix as the skip.
#[test]
fn pulled_item_originating_here_is_skipped_and_receipted() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    Settings::set(store.conn(), "sync_terminal_id", "term-this").unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem {
        id: "remote-sale-self".into(),
        action: "complete_sale".into(),
        payload: r#"{"sale_id":"sale-self","line_items":[{"sku":"COFFEE","qty":2}]}"#.into(),
        origin_terminal_id: Some("term-this".into()),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    assert!(
        !queue.apply_remote_atomic(&store, &remote).unwrap(),
        "an item this terminal originated must not be applied"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "the sale already deducted this stock here; the pull must not deduct it again"
    );

    // Durable, not merely returned: the receipt is what makes the skip hold
    // across pages.
    assert!(
        store.is_remote_item_applied(&remote.id).unwrap(),
        "the skip must be receipted, or every page re-attempts it"
    );
    let key: Option<String> = store
        .conn()
        .query_row(
            "SELECT effect_key FROM sync_applied_items WHERE item_id = ?1",
            rusqlite::params![remote.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        key.as_deref(),
        Some("sale:sale-self:deduct"),
        "the skip must record the EFFECT it suppressed, not only the delivery"
    );

    // A second pull of the same item short-circuits on the receipt.
    assert!(!queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
}

/// The gate must not swallow a genuinely remote sale: an item originated by a
/// DIFFERENT terminal is exactly the case the arm exists for.
#[test]
fn pulled_item_originating_elsewhere_is_applied_once() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    Settings::set(store.conn(), "sync_terminal_id", "term-this").unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem {
        id: "remote-sale-other".into(),
        action: "complete_sale".into(),
        payload: r#"{"sale_id":"sale-other","line_items":[{"sku":"COFFEE","qty":2}]}"#.into(),
        origin_terminal_id: Some("term-other".into()),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    assert!(
        queue.apply_remote_atomic(&store, &remote).unwrap(),
        "another terminal's sale must be applied here"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);
    assert!(!queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        48,
        "and applied exactly once"
    );
}

/// THE COMPATIBILITY CASE. `origin_terminal_id` was added with no backfill, so
/// a legacy or in-flight row carries NULL — "unknown", never "self". It must be
/// applied exactly as it was before this slice, even on a paired install.
#[test]
fn pulled_item_without_origin_is_applied_as_before() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    Settings::set(store.conn(), "sync_terminal_id", "term-this").unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem {
        id: "remote-sale-legacy".into(),
        action: "complete_sale".into(),
        payload: r#"{"sale_id":"sale-legacy","line_items":[{"sku":"COFFEE","qty":2}]}"#.into(),
        origin_terminal_id: None,
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    assert!(
        queue.apply_remote_atomic(&store, &remote).unwrap(),
        "a NULL origin means unknown, so the deduction is applied as today"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);
}

// ── C3: the acceptance round trip ────────────────────────────────────
//
// C3's "done when" is a ROUND TRIP, not an arm in isolation: push a
// complete_sale through the real producer, pull that same item back onto
// the terminal that pushed it, and assert stock moved exactly once. The
// tests above prove the gate skips a synthetic remote item; this proves
// the case the production path actually creates, end to end — the
// producer stamps the origin, the pull carries it, and the applier
// recognises its own work.

/// The end-to-end C3 assertion: one sale, one deduction.
///
/// This is the shape the tablet hits. The checkout ENQUEUES its own sale
/// (offline.rs `enqueue_sale_outbox_in_tx`, action "complete_sale"), the
/// daemon pushes it, and the next pull hands the same row back. Before the
/// origin gate, that second delivery deducted the stock again on the very
/// inventory the sale had already reduced.
#[test]
#[allow(deprecated)] // adjust_stock is the exact call the complete_sale arm makes
fn a_terminal_does_not_reapply_the_sale_it_pushed() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    Settings::set(store.conn(), "sync_terminal_id", "term-this").unwrap();
    let queue = SyncQueue::new();

    // 1. The terminal completes a sale and the outbox enqueues it. The
    //    producer stamps origin_terminal_id from the paired install, which
    //    is the field the pull gate later reads.
    let tx = store.conn().unchecked_transaction().unwrap();
    kasirmu_core::db::Store::enqueue_offline_in_tx(
        &tx,
        "complete_sale",
        r#"{"sale_id":"sale-roundtrip","line_items":[{"sku":"COFFEE","qty":2}]}"#,
        "default",
        kasirmu_core::offline::SyncPriority::Critical,
    )
    .unwrap();
    tx.commit().unwrap();

    // The enqueued row is this terminal's own work.
    let pushed = queue.list_pending(&store).unwrap();
    assert_eq!(pushed.len(), 1, "the sale must be queued for push");
    assert_eq!(
        pushed[0].origin_terminal_id.as_deref(),
        Some("term-this"),
        "the producer must stamp the origin, or the gate cannot see it"
    );

    // The sale's own deduction already happened locally.
    let after_checkout = inventory_qty(&store, "COFFEE");
    // THE SAME CALL the complete_sale arm itself makes (queue.rs apply_remote:
    // `store.adjust_stock(&line.sku, -line.qty)`). Using the arm's own
    // deduction is what makes the assertion meaningful: if the pull were
    // applied, it would land an identical second deduction and the count
    // below would be short by 2.
    store.adjust_stock("COFFEE", -2).unwrap();
    assert_eq!(inventory_qty(&store, "COFFEE"), after_checkout - 2);

    // 2. That item comes back on a pull.
    let remote = OfflineQueueItem {
        id: pushed[0].id.clone(),
        action: "complete_sale".into(),
        payload: pushed[0].payload.clone(),
        origin_terminal_id: Some("term-this".into()),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    // 3. It must NOT be applied, and the skip must be receipted.
    assert!(
        !queue.apply_remote_atomic(&store, &remote).unwrap(),
        "a terminal must not re-apply the sale it pushed"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        after_checkout - 2,
        "stock must have moved exactly once for this sale"
    );
    assert!(
        store.is_remote_item_applied(&remote.id).unwrap(),
        "the skip must be receipted, or every page re-attempts it"
    );
}

/// The delivery receipt still short-circuits on its own, with the origin gate
/// deliberately out of the way (a DIFFERENT terminal's item, re-pulled).
#[test]
fn already_receipted_item_still_short_circuits() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    Settings::set(store.conn(), "sync_terminal_id", "term-this").unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem {
        id: "remote-sale-repull".into(),
        action: "complete_sale".into(),
        payload: r#"{"sale_id":"sale-repull","line_items":[{"sku":"COFFEE","qty":2}]}"#.into(),
        origin_terminal_id: Some("term-other".into()),
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);
    assert!(!queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);
}

// ── C3 S4: the complete_sale arm's SECONDARY guard (sales.terminal_id) ──

/// The origin column is NULL for every row written before the schema slice and
/// for any producer that did not stamp it, so the pre-transaction gate cannot
/// see those. The sale's own durable row names the terminal that settled it —
/// and this arm never creates a sales row, so a local row naming THIS terminal
/// proves the deduction already happened on this inventory.
#[test]
fn complete_sale_arm_skips_a_sale_already_settled_here() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    Settings::set(store.conn(), "sync_terminal_id", "term-this").unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                tendered_minor, discount_percent, discount_label, user_id,
                                created_at, updated_at, subtotal_minor, tax_total_minor,
                                terminal_id, tenant_id, version)
             VALUES ('sale-settled-here', 1000, 'USD', 1, 'completed', 'CASH', 1000, 0, NULL,
                     'user-1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0,
                     'term-this', 'default', 1)",
            [],
        )
        .unwrap();
    let queue = SyncQueue::new();

    // NO origin on the item — exactly the row the primary gate misses.
    let remote = OfflineQueueItem {
        id: "remote-sale-settled".into(),
        action: "complete_sale".into(),
        payload: r#"{"sale_id":"sale-settled-here","line_items":[{"sku":"COFFEE","qty":2}]}"#
            .into(),
        origin_terminal_id: None,
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    queue.apply_remote_atomic(&store, &remote).unwrap();
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "the sale's own row names this terminal, so the deduction already happened here"
    );
}

/// The secondary guard is conservative in the same direction as the primary
/// one: a sale settled by ANOTHER terminal is a deduction this terminal still
/// owes, and it must land.
#[test]
fn complete_sale_arm_applies_a_sale_settled_elsewhere() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    Settings::set(store.conn(), "sync_terminal_id", "term-this").unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                tendered_minor, discount_percent, discount_label, user_id,
                                created_at, updated_at, subtotal_minor, tax_total_minor,
                                terminal_id, tenant_id, version)
             VALUES ('sale-settled-there', 1000, 'USD', 1, 'completed', 'CASH', 1000, 0, NULL,
                     'user-1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0,
                     'term-other', 'default', 1)",
            [],
        )
        .unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem {
        id: "remote-sale-settled-there".into(),
        action: "complete_sale".into(),
        payload: r#"{"sale_id":"sale-settled-there","line_items":[{"sku":"COFFEE","qty":2}]}"#
            .into(),
        origin_terminal_id: None,
        ..OfflineQueueItem::new("complete_sale", "{}")
    };

    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);
}

/// A remote refund is money the receiving terminal credits. The originator
/// refuses (a) a currency other than the sale's and (b) a cumulative total
/// above the sale; this arm used to insert the payload unchecked, so a peer
/// shipping 5,000 against a 1,000 sale was applied — stock credited, loyalty
/// reversed, analytics netted past zero — and the originator's own per-currency
/// cap could no longer refuse an honest second refund (measured 2026-12-22,
/// REMOTE-REFUND-NO-PARITY-01). Both guards are re-checked on the wire.
#[test]
fn a_remote_refund_above_the_sale_or_in_another_currency_is_refused() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-parity-1", 1);
    deduct_one_coffee(&store);
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    let queue = SyncQueue::new();

    let over = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-over-1", "sale-parity-1", 5000),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &over)
        .expect_err("an over-refund must be refused, not applied");
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "total"),
        other => panic!("expected the cumulative cap to refuse, got {other:?}"),
    }
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund must not credit stock"
    );
    assert_eq!(refunds_row_count(&store, "refund-over-1"), 0);

    // The currency guard: a refund in EUR against a USD sale.
    let absent = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-eur-1", "sale-parity-1").replace(
            "\"currency\":\"USD\",\"reason\"",
            "\"currency\":\"EUR\",\"reason\"",
        ),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &absent)
        .expect_err("a foreign-currency refund must be refused");
    assert!(
        matches!(err, CoreError::CurrencyMismatch(ref expected, ref got) if expected == "USD" && got == "EUR"),
        "expected CurrencyMismatch(USD, EUR), got {err:?}"
    );
    assert_eq!(refunds_row_count(&store, "refund-eur-1"), 0);

    // An honest partial refund still applies, and its own cap still binds.
    let partial = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-ok-1", "sale-parity-1", 400),
    );
    assert!(
        queue
            .apply_remote_atomic_full(&store, &partial)
            .expect("an in-bounds refund must apply")
            .applied
    );
    assert_eq!(refunds_row_count(&store, "refund-ok-1"), 1);
    let second = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-over-2", "sale-parity-1", 700),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &second)
        .expect_err("400 + 700 exceeds the 1,000 sale");
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "total"));
}

/// A NEGATIVE refund total is refused by neither bound that should catch
/// it. The cumulative cap only asks whether SUM(total_minor) stays under
/// the sale total, and a negative total lowers that sum. On the
/// sale-present path the only thing that stops it is the schema CHECK
/// (`refunds.total_minor >= 0`), surfacing as a Db error — which
/// `CoreError::is_permanent` classifies as TRANSIENT, so the poison item
/// burns its retry budget instead of quarantining on first failure like
/// every other malformed payload. On the absent-sale path there is no
/// row to check at all: the lines credit stock and the delivery is
/// receipted as applied, for a refund worth less than nothing. No
/// producer mints a negative refund total; the originator's own spend
/// reversal already treats one as corrupt
/// (`reverse_customer_spend_on_refund` clamps it rather than crediting
/// the customer). Refuse it as permanent Validation on BOTH paths,
/// before any row or stock moves.
#[test]
fn a_remote_refund_with_a_negative_total_is_refused_on_both_paths() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-neg-1", 1);
    deduct_one_coffee(&store);
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    let queue = SyncQueue::new();

    // Absent-sale first: no refund row is written there, but the lines
    // still credit stock, and nothing refuses a negative total.
    let absent = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-neg-2", "sale-not-here", -500),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &absent)
        .expect_err("a negative refund total must be refused without the sale too");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "total"),
        "expected Validation on total, got {err:?}"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused absent-sale refund must not credit stock"
    );

    // Then the sale-present path: refused as permanent Validation,
    // not as a transient Db CHECK failure.
    let negative = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-neg-1", "sale-neg-1", -500),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &negative)
        .expect_err("a negative refund total must be refused, not applied");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "total"),
        "expected Validation on total, got {err:?}"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund must not credit stock"
    );
    assert_eq!(refunds_row_count(&store, "refund-neg-1"), 0);
}

/// The two refund paths disagreed about a non-positive line quantity.
/// Sale-present refuses it (`refund_line.qty` Validation, and the schema
/// CHECK `qty > 0` behind it). Absent-sale silently SKIPPED the line:
/// a refund carrying one good line and one qty-0 line credited the good
/// line, receipted the delivery as applied, and recorded the effect —
/// so the lost line could never be re-delivered, because the effect
/// ledger now suppresses the same refund id. A partial effect receipted
/// as a whole one is the silent-loss shape every other arm refuses.
/// No producer emits a non-positive refund qty (the originator's
/// `create_refund` bounds it), so refuse it on the absent-sale path too,
/// before any line credits.
#[test]
fn an_absent_sale_refund_with_a_non_positive_line_qty_is_refused_not_partially_applied() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    deduct_one_coffee(&store);
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    let queue = SyncQueue::new();

    // One good line (qty 1) and one drifted line (qty 0), same sku.
    let payload = refund_payload("refund-qty0-1", "sale-not-here").replace(
        "\"created_at\":\"2026-01-02T00:00:00.000Z\"}]}",
        "\"created_at\":\"2026-01-02T00:00:00.000Z\"},{\"id\":\"rl-2\",\"sale_line_id\":\"sl-2\",\"sku\":\"COFFEE\",\"qty\":0,\"unit_minor\":350,\"line_minor\":0,\"currency\":\"USD\",\"created_at\":\"2026-01-02T00:00:00.000Z\"}]}",
    );
    let item = OfflineQueueItem::new("refund_sale", payload);
    let err = queue
        .apply_remote_atomic_full(&store, &item)
        .expect_err("a non-positive refund line qty must refuse, not partially apply");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.qty"),
        "expected Validation on refund_line.qty, got {err:?}"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund must not credit even its good line"
    );
}

/// The money cap never bounded UNITS. Two remote refunds of one unit each on
/// a ONE-unit sale line each stayed under the sale total (400 + 400 < 1,000),
/// so both applied and stock went 49 → 51 — one unit more than was ever sold
/// (measured 2026-12-22, REMOTE-REFUND-QUANTITY-NO-CAP-01). The originator's
/// `create_refund` refuses that second unit; this arm now does too.
#[test]
fn a_remote_refund_cannot_exceed_the_units_sold() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-qty-1", 1);
    deduct_one_coffee(&store);
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    let queue = SyncQueue::new();

    let first = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-q1", "sale-qty-1", 400),
    );
    assert!(
        queue
            .apply_remote_atomic_full(&store, &first)
            .unwrap()
            .applied
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);

    let second = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-q2", "sale-qty-1", 400).replace("rl-1", "rl-2"),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &second)
        .expect_err("the second unit does not exist to refund");
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "refund_line.qty");
            assert!(message.contains("exceeds the 1 sold"), "{message}");
        }
        other => panic!("expected the quantity cap to refuse, got {other:?}"),
    }
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "a refused refund must not credit stock"
    );
    let rows: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM refunds WHERE sale_id = 'sale-qty-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1, "only the in-bounds refund is recorded");

    // A non-positive unit count is refused at the same door (the wire is not
    // a validator; a negative qty would DEBIT stock).
    let negative = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-q3", "sale-qty-1", 100)
            .replace("rl-1", "rl-3")
            .replace("\"qty\":1", "\"qty\":-1"),
    );
    assert!(matches!(
        queue.apply_remote_atomic_full(&store, &negative),
        Err(CoreError::Validation { field, .. }) if field == "refund_line.qty"
    ));
}

/// SYNC-PAYMENT-UNVALIDATED-01: the `payment.recorded` arm wrote the payload's
/// `amount_minor` and `currency` straight into `payments`, while every local
/// tender door goes through `validate_payment_splits_cover_total`
/// (`crates/kasirmu-core/src/db/sales.rs:329`, non-negative per split) and
/// `create_payments` takes a parsed `Currency`. The schema has no CHECK on either
/// column (`20260813_init.sql:364-371`), and the amount is READ BACK by the shift
/// close (`shifts.rs:476`), so a negative tender silently lowers the day's takings.
#[test]
fn apply_remote_atomic_payment_refuses_a_negative_amount_or_an_unparseable_currency() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-pay-bad", "completed");

    let negative = OfflineQueueItem::new(
        "payment.recorded",
        r#"{"id":"pay-neg","sale_id":"sale-pay-bad","method":"CASH","amount_minor":-1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z"}"#,
    );
    let err = queue
        .apply_remote_atomic(&store, &negative)
        .expect_err("a negative tender must be refused");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "amount_minor"),
        "expected Validation on amount_minor, got {err:?}"
    );

    let bad_currency = OfflineQueueItem::new(
        "payment.recorded",
        r#"{"id":"pay-cur","sale_id":"sale-pay-bad","method":"CASH","amount_minor":1000,"currency":"","created_at":"2026-01-01T00:00:00Z"}"#,
    );
    let err = queue
        .apply_remote_atomic(&store, &bad_currency)
        .expect_err("an empty tender currency must be refused");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "currency"),
        "expected Validation on currency, got {err:?}"
    );

    assert_eq!(
        payments_row_count(&store),
        0,
        "a refused tender writes no payments row"
    );
}

/// SYNC-REFUND-SKU-MISMATCH-01: a replicated refund credits stock for the SKU the
/// PAYLOAD names, not the SKU the sale line actually sold. The local door compares
/// the two and refuses the mismatch (`crates/kasirmu-core/src/db/refunds.rs:230-248`:
/// "refund TEA's line claiming GOLD and the quantity ceiling becomes units of any
/// product"), and the quantity ceiling in this arm keys on `sale_line_id` only, so a
/// payload can refund COFFEE's line while crediting GOLD.
#[test]
fn apply_remote_atomic_refund_refuses_a_sku_that_disagrees_with_the_sale_line() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-sku-1", 1);
    deduct_one_coffee(&store);
    let queue = SyncQueue::new();

    // Same sale line id and qty as the seeded line, but claims another product.
    let payload = r#"{"id":"refund-sku-1","sale_id":"sale-sku-1","total_minor":350,"currency":"USD","reason":"damaged","note":"","processed_by":"user-1","created_at":"2026-01-02T00:00:00.000Z","lines":[{"id":"rl-sku-1","sale_line_id":"sl-1","sku":"GOLD","qty":1,"unit_minor":350,"line_minor":350,"currency":"USD","created_at":"2026-01-02T00:00:00.000Z"}]}"#;
    let remote = OfflineQueueItem::new("refund_sale", payload);
    let err = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect_err("a refund line claiming a different SKU must be refused");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "refund_line.sku"),
        "expected Validation on refund_line.sku, got {err:?}"
    );
    assert_eq!(
        refunds_row_count(&store, "refund-sku-1"),
        0,
        "nothing written"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund credits no stock"
    );
}

/// SYNC-SNAPSHOT-SERDE-DEFAULTS-01: `RefundLinePayload.qty` used to carry
/// `#[serde(default)]`, the exact "a key omitted becomes zero" shape the
/// sale-line fix removed (`SaleLinePayload.qty` is required — see
/// `a_complete_sale_line_that_omits_qty_is_refused`), and this pin relied on
/// the arm's downstream non-positive-qty guard to catch it. The 2026-12-25
/// plausible-default audit removed the default itself, so the refusal now
/// happens at deserialization, before any guard has to see a fabricated 0;
/// the downstream guard still refuses an explicitly non-positive qty.
#[test]
fn a_refund_line_that_omits_qty_is_refused_not_applied_as_zero_units() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-noqty-1", 1);
    deduct_one_coffee(&store);
    let queue = SyncQueue::new();

    // Same payload as `refund_payload`, minus the line's `qty` key.
    let payload = concat!(
        "{\"id\":\"refund-noqty-1\",\"sale_id\":\"sale-noqty-1\",\"total_minor\":1000,",
        "\"currency\":\"USD\",\"reason\":\"damaged\",\"note\":\"\",\"processed_by\":\"user-1\",",
        "\"created_at\":\"2026-01-02T00:00:00.000Z\",\"lines\":[{\"id\":\"rl-noqty-1\",",
        "\"sale_line_id\":\"sl-1\",\"sku\":\"COFFEE\",\"unit_minor\":350,",
        "\"line_minor\":350,\"currency\":\"USD\",",
        "\"created_at\":\"2026-01-02T00:00:00.000Z\"}]}"
    )
    .to_owned();
    let remote = OfflineQueueItem::new("refund_sale", payload);
    let err = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect_err("a refund line without qty must be refused");
    assert!(
        err.to_string().contains("missing field `qty`"),
        "the refusal must name the missing qty, got: {err}"
    );
    assert_eq!(
        refunds_row_count(&store, "refund-noqty-1"),
        0,
        "no refund row may be written for a refused payload"
    );
    let lines: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM refund_lines WHERE refund_id = 'refund-noqty-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(lines, 0, "and no refund line may be written");
}

/// `SYNC-REMOTE-WINS-DROPS-THE-WINNER-01`: when the server's row wins a conflict the
/// terminal used to record "remote won" and change nothing, keeping the losing value
/// until a snapshot happened to overwrite it. The winner is now applied locally.
#[test]
fn a_remote_won_conflict_applies_the_winning_row_locally() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let local = queue
        .enqueue(
            &store,
            "product.created",
            r#"{"sku":"TEA","name":"Tea","price_minor":100,"currency":"USD","initial_stock":0}"#,
        )
        .unwrap();
    let payload = serde_json::json!({
        "sku": "TEA",
        "name": "Tea",
        "price_minor": 999,
        "currency": "USD",
        "initial_stock": 0,
    })
    .to_string();
    let remote = OfflineQueueItem::new("product.created", &payload);

    queue
        .apply_resolution(
            &store,
            &ResolvedItem {
                local: Some(local),
                remote: Some(remote.clone()),
                winner: remote.clone(),
            },
        )
        .expect("a remote-won resolution must apply, not just record a tag");

    let product = store
        .get_product("TEA")
        .unwrap()
        .expect("the winning remote row must exist locally");
    assert_eq!(
        product.product.price.minor_units, 999,
        "the winner's price must be the local price, not the losing 100"
    );
}

/// Same-id twin of the remote-won apply: the server row can carry
/// the SAME item id as the local row (the echoed item, with the
/// server's newer version of the payload). Winner classification
/// keyed on the id alone read that as "local won" — the ids match
/// the local side first — so the winning remote row was never
/// applied and the local row was marked synced behind it, keeping
/// the losing price forever.
#[test]
fn a_same_id_remote_won_conflict_applies_the_winning_row() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let local = queue
        .enqueue(
            &store,
            "product.created",
            r#"{"sku":"TEA","name":"Tea","price_minor":100,"currency":"USD","initial_stock":0,"version":1}"#,
        )
        .unwrap();
    let mut server_item = OfflineQueueItem::new(
        "product.created",
        r#"{"sku":"TEA","name":"Tea","price_minor":999,"currency":"USD","initial_stock":0,"version":2}"#,
    );
    server_item.id = local.id.clone();
    server_item.created_at = local.created_at.clone();

    queue
        .apply_push_conflict(&store, &local, &server_item)
        .unwrap();

    let product = store
        .get_product("TEA")
        .unwrap()
        .expect("the winning same-id remote row must exist locally");
    assert_eq!(
        product.product.price.minor_units, 999,
        "the same-id winner's price must land, not the losing 100"
    );
    let all = store.list_all_offline().unwrap();
    assert!(
        all[0]
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("resolved: conflict (remote won)"),
        "a same-id remote win must be tagged remote won, got: {:?}",
        all[0].last_error
    );
}

/// Replay twin of the remote-won winner apply: a winner whose effect
/// already landed through the pull lane (receipted under
/// `sale:<id>:deduct`) must not deduct a second time when a push
/// conflict later presents the same sale as the remote winner under a
/// fresh item id. The pull lane recognises the effect receipt; the
/// resolution lane applied the winner unconditionally, so stock was
/// deducted twice for one sale.
#[test]
fn a_remote_won_winner_already_receipted_does_not_deduct_twice() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let payload = r#"{"sale_id":"sale-winner-replay","line_items":[{"sku":"COFFEE","qty":2}]}"#;

    // The sale lands through the pull lane first: 50 -> 48, receipted.
    let pulled = OfflineQueueItem::new("complete_sale", payload);
    assert!(queue.apply_remote_atomic(&store, &pulled).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);

    // A push conflict then presents the same sale as the remote winner
    // under a fresh item id. The effect is already receipted, so the
    // resolution must record the delivery without deducting again.
    let local = queue.enqueue(&store, "complete_sale", payload).unwrap();
    let remote = OfflineQueueItem::new("complete_sale", payload);
    assert_ne!(remote.id, pulled.id);
    queue
        .apply_resolution(
            &store,
            &ResolvedItem {
                local: Some(local),
                remote: Some(remote.clone()),
                winner: remote.clone(),
            },
        )
        .unwrap();
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        48,
        "one sale deducts exactly once however it is presented"
    );
    assert!(
        store.is_remote_item_applied(&remote.id).unwrap(),
        "the skipped winner delivery is still receipted"
    );
}

/// Effectless twin: a flat `stock.adjusted` winner names no effect
/// key, so its only replay guard is the item-id receipt. Presenting
/// the same winner item to a second resolution must not apply the
/// delta again, while the first resolution still lands it.
#[test]
fn a_remote_won_effectless_winner_replayed_by_item_id_applies_once() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let payload = r#"{"sku":"COFFEE","delta":5}"#;
    let mut remote = OfflineQueueItem::new("stock.adjusted", payload);
    remote.id = "remote-winner-adj-1".into();

    let local = queue.enqueue(&store, "stock.adjusted", payload).unwrap();
    queue
        .apply_resolution(
            &store,
            &ResolvedItem {
                local: Some(local),
                remote: Some(remote.clone()),
                winner: remote.clone(),
            },
        )
        .unwrap();
    assert_eq!(inventory_qty(&store, "COFFEE"), 55, "the winner lands once");

    let local = queue.enqueue(&store, "stock.adjusted", payload).unwrap();
    queue
        .apply_resolution(
            &store,
            &ResolvedItem {
                local: Some(local),
                remote: Some(remote.clone()),
                winner: remote,
            },
        )
        .unwrap();
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        55,
        "the same winner item replayed must not re-apply its delta"
    );
}

/// The other half: a winning action with no applier in this build must not turn the
/// resolution into an error — it is logged and left to the snapshot pull.
#[test]
fn a_remote_won_conflict_without_a_local_applier_is_a_warning_not_an_error() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let local = queue
        .enqueue(
            &store,
            "product.updated",
            r#"{"sku":"TEA","price_minor":100}"#,
        )
        .unwrap();
    let remote = OfflineQueueItem::new("product.updated", r#"{"sku":"TEA","price_minor":999}"#);

    queue
        .apply_resolution(
            &store,
            &ResolvedItem {
                local: Some(local),
                remote: Some(remote.clone()),
                winner: remote.clone(),
            },
        )
        .expect("an unappliable winner must not fail the resolution");

    assert!(
        !store.is_remote_item_applied(&remote.id).unwrap(),
        "nothing was applied, so no receipt may claim it was"
    );
}

/// `SYNC-DELETE-NEVER-PROPAGATES-01`: nothing produced a delete action, so a
/// product deleted on one terminal stayed sellable on every other. The
/// `product.deleted` arm now removes it locally, and a terminal that never had
/// the row treats the delete as already satisfied.
#[test]
fn a_remote_product_deletion_removes_the_row_and_tolerates_an_absent_one() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    store
        .conn()
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at,
                                      product_type, version)
                 VALUES ('prod-tea', 'TEA', 'Tea', 500, 'USD',
                         '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail', 1)",
            [],
        )
        .unwrap();

    let remote = OfflineQueueItem::new("product.deleted", r#"{"sku":"TEA"}"#);
    assert!(
        queue.apply_remote_atomic(&store, &remote).unwrap(),
        "the deletion must apply"
    );
    assert!(
        store.get_product("TEA").unwrap().is_none(),
        "the product must be gone on this terminal too"
    );

    // A receiver that never had the row: the delete is already satisfied.
    let absent = OfflineQueueItem::new("product.deleted", r#"{"sku":"NEVER-HERE"}"#);
    assert!(
        queue.apply_remote_atomic(&store, &absent).unwrap(),
        "an absent product must not fail the pull"
    );
}

/// Wave 3 erasure propagation: the `customer.erased` tombstone scrubs
/// the same customer on a receiving terminal (identity gone, ledger
/// kept), tolerates a terminal that never had the row, refuses a
/// payload that names nobody, and does not echo a new tombstone into
/// the receiver's own outbox.
#[test]
fn a_remote_customer_erasure_scrubs_locally_and_tolerates_an_absent_one() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    store
        .conn()
        .execute_batch(
            "INSERT INTO customers (id, name, email, phone, notes, total_spent_minor,
                                    created_at, updated_at)
             VALUES ('cust-1', 'Alice', 'alice@example.com', '+1-555-0101', 'Regular', 2500,
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id,
                                created_at, updated_at, subtotal_minor, tax_total_minor)
             VALUES ('s-1', 2500, 'USD', 1, 'completed', 'cust-1',
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 2500, 0);
             INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, created_at, updated_at)
             VALUES ('la-1', 'cust-1', 40, 90,
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();

    let remote = OfflineQueueItem::new(
        "customer.erased",
        r#"{"customer_id":"cust-1","erased_at":"2026-12-26T00:00:00.000Z"}"#,
    );
    assert!(
        queue.apply_remote_atomic(&store, &remote).unwrap(),
        "the erasure must apply"
    );
    let tombstone = store.get_customer("cust-1").unwrap().unwrap();
    assert_eq!(tombstone.name, "Erased customer");
    assert!(tombstone.email.is_none() && tombstone.phone.is_none());
    assert_eq!(tombstone.total_spent_minor, 2500, "the ledger is preserved");
    // The tombstone carries the loyalty forfeit (ruling 2026-12-26):
    // the receiver runs the same scrub, so points zero here too.
    let points: i64 = store
        .conn()
        .query_row(
            "SELECT points FROM loyalty_accounts WHERE customer_id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(points, 0, "receiver forfeits the points balance");
    assert!(store.list_customers().unwrap().is_empty());
    let echoed: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE action = 'customer.erased'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(echoed, 0, "applying a tombstone must not re-enqueue it");

    // A receiver that never had the row: already satisfied.
    let absent = OfflineQueueItem::new(
        "customer.erased",
        r#"{"customer_id":"never-here","erased_at":"2026-12-26T00:00:00.000Z"}"#,
    );
    assert!(
        queue.apply_remote_atomic(&store, &absent).unwrap(),
        "an absent customer must not fail the pull"
    );

    // A payload naming nobody is drift, not a satisfied erasure.
    let malformed = OfflineQueueItem::new("customer.erased", r#"{"customer_id":""}"#);
    assert!(
        queue.apply_remote_atomic(&store, &malformed).is_err(),
        "an empty customer_id must refuse, not receipt"
    );
}

/// A whitespace-padded tombstone identity names a row that does not
/// exist under that spelling, and both tombstone arms tolerate an
/// absent row as already satisfied — so ` cust-1 ` / ` TEA ` used to
/// receipt as applied while the customer stayed unscrubbed and the
/// product stayed sellable, with no trace. Padding is payload drift
/// (the producer sends the stored identity verbatim), so it refuses
/// permanently like the empty shape, and the clean spelling still
/// applies afterwards. A garbage or far-future `erased_at` likewise
/// landed verbatim as the row's `erased_at`/`updated_at`; a missing
/// stamp falls back to the item's own enqueue instant.
#[test]
fn padded_tombstone_identities_and_garbage_erasure_stamps_refuse() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    store
        .conn()
        .execute_batch(
            "INSERT INTO customers (id, name, email, phone, notes, total_spent_minor,
                                    created_at, updated_at)
             VALUES ('cust-1', 'Alice', 'alice@example.com', '+1-555-0101', 'Regular', 2500,
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at,
                                   product_type, version)
             VALUES ('prod-tea', 'TEA', 'Tea', 500, 'USD',
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail', 1);",
        )
        .unwrap();

    for payload in [
        r#"{"customer_id":" cust-1 ","erased_at":"2026-12-26T00:00:00.000Z"}"#,
        r#"{"customer_id":"cust-1","erased_at":"not-a-date"}"#,
        r#"{"customer_id":"cust-1","erased_at":"2999-01-01T00:00:00.000Z"}"#,
        r#"{"customer_id":"cust-1","erased_at":42}"#,
        r#"{"customer_id":"cust-1","erased_at":"  "}"#,
    ] {
        let item = OfflineQueueItem::new("customer.erased", payload);
        let err = queue
            .apply_remote_atomic(&store, &item)
            .expect_err("a drifted erasure payload must refuse, not receipt");
        assert!(
            matches!(err, CoreError::Validation { .. }),
            "payload {payload} must refuse as permanent Validation, got {err:?}"
        );
        assert!(
            store.is_remote_failure_dead_lettered(&item.id).unwrap(),
            "payload {payload} must dead-letter on first failure"
        );
        let name: String = store
            .conn()
            .query_row("SELECT name FROM customers WHERE id = 'cust-1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(name, "Alice", "a refused tombstone must scrub nothing");
    }

    for payload in [r#"{"sku":" TEA "}"#, r#"{"sku":"   "}"#] {
        let item = OfflineQueueItem::new("product.deleted", payload);
        let err = queue
            .apply_remote_atomic(&store, &item)
            .expect_err("a padded sku must refuse, not receipt as absent");
        assert!(
            matches!(err, CoreError::Validation { .. }),
            "payload {payload} must refuse as permanent Validation, got {err:?}"
        );
        assert!(store.is_remote_failure_dead_lettered(&item.id).unwrap());
        assert!(
            store.get_product("TEA").unwrap().is_some(),
            "a refused deletion must remove nothing"
        );
    }

    // Missing stamp: the item's own enqueue instant is the fallback,
    // and the refusals above must not block the clean tombstone.
    let mut unstamped = OfflineQueueItem::new("customer.erased", r#"{"customer_id":"cust-1"}"#);
    unstamped.created_at = "2026-12-26T01:02:03.000Z".to_string();
    assert!(
        queue.apply_remote_atomic(&store, &unstamped).unwrap(),
        "the clean unstamped tombstone must apply"
    );
    let erased_at: Option<String> = store
        .conn()
        .query_row(
            "SELECT erased_at FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        erased_at.as_deref(),
        Some("2026-12-26T01:02:03.000Z"),
        "a missing erased_at falls back to the item instant"
    );

    let clean = OfflineQueueItem::new("product.deleted", r#"{"sku":"TEA"}"#);
    assert!(queue.apply_remote_atomic(&store, &clean).unwrap());
    assert!(store.get_product("TEA").unwrap().is_none());
}

/// SETTINGS-SYNC-LAST-WRITE-LOST-01: successive remote updates to the
/// SAME key are distinct effects, not repeats of the first. Keying the
/// effect receipt by setting name made the pull apply only the first
/// value and silently drop every later one — including a change back
/// to an earlier value, which is a third effect.
#[test]
fn successive_remote_settings_updates_all_land() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    for (id, value) in [
        ("remote-setting-a", "First"),
        ("remote-setting-b", "Second"),
        ("remote-setting-c", "First"),
    ] {
        let mut item = OfflineQueueItem::new(
            "settings.update",
            format!(r#"{{"key":"store.name","value":"{value}","terminal_id":"term-remote"}}"#),
        );
        item.id = id.into();
        assert!(
            queue.apply_remote_atomic(&store, &item).unwrap(),
            "update {id} ({value}) must apply, not be deduped as a repeat"
        );
        assert_eq!(
            kasirmu_core::settings::Settings::get(store.conn(), "store.name")
                .unwrap()
                .as_deref(),
            Some(value),
            "the newest value must be the one that landed"
        );
    }
}

/// A CRDT envelope with a null side and a duplicated delta applies each
/// real delta once: the null must not abort the envelope and the repeat
/// must not double-count.
#[test]
fn stock_envelope_skips_null_and_duplicate_deltas() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":3},"remote":null,"extra":[{"sku":"COFFEE","delta":3},{"sku":"BAGEL","delta":-2}]}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &remote).unwrap());
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        53,
        "duplicate delta applied once"
    );
    assert_eq!(inventory_qty(&store, "BAGEL"), 28);
}

/// A remote settings update naming a peer-named hazard key
/// (sync_server_url) is refused on arrival and must not be reported as
/// a change: reporting it would make the UI refetch a value the ingest
/// gate deliberately did not write.
#[test]
fn remote_settings_hazard_key_is_refused_and_unreported() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let mut item = OfflineQueueItem::new(
        "settings.update",
        r#"{"key":"sync_server_url","value":"https://evil.example","terminal_id":"term-remote"}"#,
    );
    item.id = "remote-setting-hazard".into();
    let outcome = queue.apply_remote_atomic_full(&store, &item).unwrap();
    assert!(
        outcome.settings_change.is_none(),
        "refused key must not be reported"
    );
    assert_ne!(
        kasirmu_core::settings::Settings::get(store.conn(), "sync_server_url")
            .unwrap()
            .as_deref(),
        Some("https://evil.example"),
        "the hazard value must not land"
    );
}

/// mark_failed is the retry-budget input: each failure increments
/// retry_count and records the newest error, so dead-lettering and the
/// status summary see the real attempt history.
#[test]
fn mark_failed_increments_retry_and_records_latest_error() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item = queue.enqueue(&store, "test", "{}").unwrap();
    queue.mark_failed(&store, &item.id, "first").unwrap();
    queue.mark_failed(&store, &item.id, "second").unwrap();
    let all = queue.list_all(&store).unwrap();
    assert_eq!(all[0].retry_count, 2);
    assert_eq!(all[0].last_error.as_deref(), Some("second"));
    assert_eq!(all[0].status, OfflineQueueStatus::Failed);
}

/// An empty synced-batch is a no-op, not an error or a blanket update:
/// the push-outcome applier calls it whenever any item synced, and an
/// all-rejected batch must leave every row untouched.
#[test]
fn mark_synced_batch_empty_is_a_noop() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item = queue.enqueue(&store, "test", "{}").unwrap();
    queue.mark_synced_batch(&store, &[]).unwrap();
    let pending = queue.list_pending(&store).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, item.id);
}

/// Push-outcome application must converge regardless of the order two
/// cycles' verdicts land in. A genuine rejection landing after an
/// acceptance is absorbed (the synced row stands); the reverse order
/// must converge too — an acceptance (or duplicate-id replay, which
/// routes to the same mark) landing after a rejection proves the
/// server holds the item, so leaving the row `failed` strands a
/// landed mutation behind a terminal marker with no requeue path,
/// purely because of which cycle applied first.
#[test]
fn mark_synced_and_mark_failed_converge_in_either_order() {
    for synced_first in [true, false] {
        let store_conn = migrations::fresh_db();
        let store = setup_store(&store_conn);
        let queue = SyncQueue::new();
        let item = queue.enqueue(&store, "test", "{}").unwrap();
        if synced_first {
            queue.mark_synced(&store, &item.id).unwrap();
            queue
                .mark_failed(&store, &item.id, "stale rejection")
                .unwrap();
        } else {
            queue
                .mark_failed(&store, &item.id, "genuine rejection")
                .unwrap();
            queue.mark_synced(&store, &item.id).unwrap();
        }
        let all = queue.list_all(&store).unwrap();
        assert_eq!(
            all[0].status,
            OfflineQueueStatus::Synced,
            "synced_first={synced_first}: a server-held row must end synced"
        );
        assert!(all[0].synced_at.is_some(), "synced_first={synced_first}");
    }
}

/// The batch door the outcome appliers actually call carries the same
/// convergence: a batch mixing pending, failed and already-synced
/// rows lands every row synced, and an unknown id still errors
/// without half-applying the batch.
#[test]
fn mark_synced_batch_converges_mixed_states_and_rolls_back_unknown() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let pending = queue.enqueue(&store, "test", "{}").unwrap();
    let failed = queue.enqueue(&store, "test", "{}").unwrap();
    queue
        .mark_failed(&store, &failed.id, "genuine rejection")
        .unwrap();
    let synced = queue.enqueue(&store, "test", "{}").unwrap();
    queue.mark_synced(&store, &synced.id).unwrap();

    queue
        .mark_synced_batch(
            &store,
            &[pending.id.clone(), failed.id.clone(), synced.id.clone()],
        )
        .unwrap();
    let all = queue.list_all(&store).unwrap();
    assert!(
        all.iter()
            .all(|item| item.status == OfflineQueueStatus::Synced),
        "every row in the batch must converge to synced: {all:?}"
    );

    let late = queue.enqueue(&store, "test", "{}").unwrap();
    let err = queue
        .mark_synced_batch(&store, &[late.id.clone(), "no-such-id".to_string()])
        .unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { .. }),
        "unknown id keeps the core door's NotFound contract: {err:?}"
    );
    let all = queue.list_all(&store).unwrap();
    let late_row = all.iter().find(|item| item.id == late.id).unwrap();
    assert_eq!(
        late_row.status,
        OfflineQueueStatus::Pending,
        "a batch that errors must not half-apply"
    );
}

/// A conflict resolution is the third server-held verdict: landing
/// after a genuine rejection it must still mark the local row
/// resolved/synced, exactly as a rejection landing after the
/// resolution is absorbed. Otherwise the winner applies while the
/// local row stays terminally `failed` behind it.
#[test]
fn apply_resolution_after_mark_failed_converges_to_synced() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let local = queue.enqueue(&store, "test", "{}").unwrap();
    queue
        .mark_failed(&store, &local.id, "genuine rejection")
        .unwrap();

    let resolved = ResolvedItem {
        local: Some(local.clone()),
        remote: None,
        winner: local.clone(),
    };
    queue.apply_resolution(&store, &resolved).unwrap();

    let all = store.list_all_offline().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0].status,
        OfflineQueueStatus::Synced,
        "a resolution landing after a rejection must converge to synced"
    );
    assert_eq!(
        all[0].last_error.as_deref(),
        Some("resolved: conflict (local won)"),
        "the resolution marker replaces the stale rejection"
    );
}

/// A product.created payload with an unparseable currency refuses and
/// creates nothing: defaulting the currency would misprice the product
/// on every terminal that pulls it.
#[test]
fn product_created_with_bad_currency_refuses_and_creates_nothing() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new(
        "product.created",
        r#"{"sku":"NEW-1","name":"New","price_minor":100,"currency":"US"}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert!(
        store.product_id_by_sku("NEW-1").unwrap().is_none(),
        "no product may be created from a refused payload"
    );
}

/// A product.created payload without `initial_stock` refuses and creates
/// nothing: the producer event always carries it, so absence is payload
/// drift. Defaulting it to 0 is a plausible value no downstream guard can
/// distinguish from data — the product would land here with silently wrong
/// stock and the delivery would be receipted as applied.
#[test]
fn product_created_without_initial_stock_refuses_and_creates_nothing() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new(
        "product.created",
        r#"{"sku":"NEW-2","name":"New","price_minor":100,"currency":"USD"}"#,
    );
    let err = queue
        .apply_remote_atomic(&store, &remote)
        .expect_err("a product.created without initial_stock must refuse");
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "payload"),
        other => panic!("expected a Validation error, got {other:?}"),
    }
    assert!(
        store.product_id_by_sku("NEW-2").unwrap().is_none(),
        "no product may be created from a refused payload"
    );
    assert!(
        !store.is_remote_item_applied(&remote.id).unwrap(),
        "a refused item must not carry an applied receipt"
    );
}

/// A product.created payload whose optional `barcode` is present but not a
/// string refuses: the producer sends a string or null, so a number is
/// drift. Reading it as absent would create the product without its
/// barcode and receipt the loss as success.
#[test]
fn product_created_with_non_string_barcode_refuses_and_creates_nothing() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new(
        "product.created",
        r#"{"sku":"NEW-3","name":"New","price_minor":100,"currency":"USD","initial_stock":5,"barcode":12345}"#,
    );
    let err = queue
        .apply_remote_atomic(&store, &remote)
        .expect_err("a product.created with a non-string barcode must refuse");
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "payload"),
        other => panic!("expected a Validation error, got {other:?}"),
    }
    assert!(
        store.product_id_by_sku("NEW-3").unwrap().is_none(),
        "no product may be created from a refused payload"
    );
}

/// An unknown action refuses as a validation error on the action field
/// (dead-letter for an operator), never a silent skip that receipts the
/// item as applied.
#[test]
fn unknown_remote_action_refuses_instead_of_silent_skip() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new("mystery.action", "{}");
    let err = queue
        .apply_remote_atomic(&store, &remote)
        .expect_err("unknown action must refuse");
    assert!(
        format!("{err:?}").contains("action"),
        "the refusal must name the action field, got: {err:?}"
    );
    assert!(
        !store.is_remote_item_applied(&remote.id).unwrap(),
        "a refused item must not carry an applied receipt"
    );
}

/// A void for a sale this terminal never had is consumed, not an error:
/// the effect is impossible here, and dead-lettering it would wedge the
/// queue behind a sale that will never arrive.
#[test]
fn void_of_absent_sale_is_consumed() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-not-here"}"#);
    let applied = queue.apply_remote_atomic(&store, &remote).unwrap();
    assert!(applied);
    assert_eq!(sales_row_count(&store), 0, "no sale row may be fabricated");
}

/// A void of a PENDING sale conflicts like a completed one: only active
/// sales void, everything else surfaces instead of silently consuming.
#[test]
fn void_of_pending_sale_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_sale_row(&store, "sale-pending-1", "pending");
    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-pending-1"}"#);
    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert_eq!(sale_status(&store, "sale-pending-1"), "pending");
}

/// REFUND-DOES-NOT-REDUCE-KASBON-01 sync half: a remote refund against a
/// credit sale shrinks the receivable to paid and settles the credit
/// payment, so the receiving terminal stops charging for returned goods.
#[test]
fn remote_refund_shrinks_receivable_and_settles_credit_payment() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-kasbon-1", 1);
    deduct_one_coffee(&store);
    store
        .conn()
        .execute(
            "INSERT INTO receivables (id, tenant_id, customer_id, sale_id, amount_minor,
                                      paid_minor, currency, status)
             VALUES ('recv-1', 'default', 'cust-1', 'sale-kasbon-1', 1000, 0, 'USD', 'open')",
            [],
        )
        .unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
             VALUES ('pay-kasbon-1', 'sale-kasbon-1', 'credit', 1000, 'USD',
                     '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();

    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-kasbon-1", "sale-kasbon-1"),
    );
    queue.apply_remote_atomic(&store, &remote).unwrap();

    let (amount, status): (i64, String) = store
        .conn()
        .query_row(
            "SELECT amount_minor, status FROM receivables WHERE id = 'recv-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(amount, 0, "full refund zeroes the receivable");
    assert_eq!(status, "paid");
    let settled: Option<String> = store
        .conn()
        .query_row(
            "SELECT settled_at FROM payments WHERE id = 'pay-kasbon-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(settled.is_some(), "credit payment must be settled");
}

/// A partial remote refund leaves the receivable open at the reduced
/// amount and does not settle the credit payment early.
#[test]
fn remote_partial_refund_keeps_receivable_open() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-kasbon-2", 1);
    deduct_one_coffee(&store);
    store
        .conn()
        .execute(
            "INSERT INTO receivables (id, tenant_id, customer_id, sale_id, amount_minor,
                                      paid_minor, currency, status)
             VALUES ('recv-2', 'default', 'cust-1', 'sale-kasbon-2', 1000, 0, 'USD', 'open')",
            [],
        )
        .unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
             VALUES ('pay-kasbon-2', 'sale-kasbon-2', 'credit', 1000, 'USD',
                     '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();

    let queue = SyncQueue::new();
    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-kasbon-2", "sale-kasbon-2", 400),
    );
    queue.apply_remote_atomic(&store, &remote).unwrap();

    let (amount, status): (i64, String) = store
        .conn()
        .query_row(
            "SELECT amount_minor, status FROM receivables WHERE id = 'recv-2'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(amount, 600);
    assert_eq!(status, "open");
    let settled: Option<String> = store
        .conn()
        .query_row(
            "SELECT settled_at FROM payments WHERE id = 'pay-kasbon-2'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(settled.is_none(), "partial refund must not settle credit");
}

/// KDS-SYNC-NEVER-CANCELLED-01: when every line comes back, the remote
/// refund cancels the kitchen ticket; a partial-quantity refund leaves
/// the kitchen cooking.
#[test]
fn remote_full_refund_cancels_kds_ticket_partial_does_not() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-kds-1", 2);
    deduct_one_coffee(&store);
    store
        .conn()
        .execute(
            "INSERT INTO kds_orders (id, sale_id, status) VALUES ('kds-1', 'sale-kds-1', 'preparing')",
            [],
        )
        .unwrap();

    let queue = SyncQueue::new();
    // Refund 1 of 2 units: kitchen keeps cooking.
    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-kds-1", "sale-kds-1", 350),
    );
    queue.apply_remote_atomic(&store, &remote).unwrap();
    let status: String = store
        .conn()
        .query_row(
            "SELECT status FROM kds_orders WHERE id = 'kds-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "preparing", "partial return must not cancel KDS");

    // Refund the second unit (new refund + line ids): ticket cancels.
    let payload2 =
        refund_payload_with_total("refund-kds-2", "sale-kds-1", 350).replace("rl-1", "rl-2");
    let remote2 = OfflineQueueItem::new("refund_sale", payload2);
    queue.apply_remote_atomic(&store, &remote2).unwrap();
    let status: String = store
        .conn()
        .query_row(
            "SELECT status FROM kds_orders WHERE id = 'kds-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "cancelled", "full return must cancel KDS");
}

/// SYNC-REMOTE-WINS-DROPS-THE-WINNER-01: when the server row wins a
/// conflict, its value must land locally, not just be marked resolved.
#[test]
fn apply_resolution_remote_winner_value_lands_locally() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let local = queue
        .enqueue(
            &store,
            "settings.update",
            r#"{"key":"store.name","value":"Local","terminal_id":"term-local"}"#,
        )
        .unwrap();
    let mut remote = OfflineQueueItem::new(
        "settings.update",
        r#"{"key":"store.name","value":"Server","terminal_id":"term-remote"}"#,
    );
    remote.id = "remote-winner-1".into();
    let resolved = ResolvedItem {
        local: Some(local),
        remote: Some(remote.clone()),
        winner: remote,
    };
    queue.apply_resolution(&store, &resolved).unwrap();
    let value: String = store
        .conn()
        .query_row(
            "SELECT value FROM settings WHERE key = 'store.name'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(value, "Server", "the winning remote value must land");
    assert!(
        store.is_remote_item_applied("remote-winner-1").unwrap(),
        "the winner carries an applied receipt"
    );
}

/// The third outcome of applying a remote winner locally: the applier
/// exists but REFUSES (here a same-SKU product whose data disagrees with
/// the local row). Unlike the no-applier case above, that is not a
/// warning — the error must propagate so the caller knows the winner did
/// not land, the transaction must roll back, and no receipt may claim
/// the item was applied. Swallowing it would mark the conflict resolved
/// while the terminal silently keeps the losing value forever, which is
/// the exact defect SYNC-REMOTE-WINS-DROPS-THE-WINNER-01 fixed for the
/// success path.
#[test]
fn a_remote_won_conflict_whose_applier_refuses_propagates_and_rolls_back() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    store
        .conn()
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at,
                                      product_type, version)
                 VALUES ('prod-tea', 'TEA', 'Tea', 100, 'USD',
                         '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail', 1)",
            [],
        )
        .unwrap();
    let local = queue
        .enqueue(
            &store,
            "product.created",
            r#"{"sku":"TEA","name":"Tea","price_minor":100,"currency":"USD","initial_stock":0}"#,
        )
        .unwrap();
    let payload = serde_json::json!({
        "sku": "TEA",
        "name": "Different Tea",
        "price_minor": 999,
        "currency": "USD",
        "initial_stock": 0,
        "product_type": "retail",
    })
    .to_string();
    let mut remote = OfflineQueueItem::new("product.created", &payload);
    remote.id = "remote-winner-refused".into();

    let result = queue.apply_resolution(
        &store,
        &ResolvedItem {
            local: Some(local),
            remote: Some(remote.clone()),
            winner: remote,
        },
    );

    assert!(
        matches!(result, Err(CoreError::Conflict { .. })),
        "an applier refusal must propagate, not be logged away: {result:?}"
    );
    assert!(
        !store
            .is_remote_item_applied("remote-winner-refused")
            .unwrap(),
        "nothing landed, so no receipt may claim it did"
    );
    let product = store
        .get_product("TEA")
        .unwrap()
        .expect("the local row must survive the refused winner");
    assert_eq!(
        product.product.price.minor_units, 100,
        "the refused winner must not overwrite the local price"
    );
    assert_eq!(product.product.name, "Tea");
}

/// A `product.deleted` item that does not name a product is malformed,
/// not "already satisfied": the producer always sends `sku`
/// (`platform/startup` event handlers), so a missing, empty, or
/// non-string sku means the payload drifted. Consuming it silently
/// receipts the delivery and leaves the product sellable on this
/// terminal with no dead-letter trace — the same fail-open shape the
/// `product.created` arm refuses via its invalid sentinels. A sku that
/// names a product this terminal never had stays a benign no-op (see
/// `a_remote_product_deletion_removes_the_row_and_tolerates_an_absent_one`);
/// a payload that names nothing must refuse.
#[test]
fn a_product_deletion_without_a_sku_refuses_instead_of_silent_success() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    store
        .conn()
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at,
                                      product_type, version)
                 VALUES ('prod-tea', 'TEA', 'Tea', 500, 'USD',
                         '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail', 1)",
            [],
        )
        .unwrap();

    for (id, payload) in [
        ("delete-no-sku", "{}"),
        ("delete-empty-sku", r#"{"sku":""}"#),
        ("delete-numeric-sku", r#"{"sku":123}"#),
    ] {
        let mut remote = OfflineQueueItem::new("product.deleted", payload);
        remote.id = id.into();
        let result = queue.apply_remote_atomic(&store, &remote);
        assert!(
            matches!(
                result,
                Err(CoreError::Validation {
                    field: "payload",
                    ..
                })
            ),
            "payload {payload} must refuse as malformed, got {result:?}"
        );
        assert!(
            !store.is_remote_item_applied(id).unwrap(),
            "a refused deletion must not be receipted as applied"
        );
    }
    assert!(
        store.get_product("TEA").unwrap().is_some(),
        "no malformed deletion may remove a product"
    );
}

/// A `crdt_delta` envelope whose `extra` is present but not an array is
/// payload drift: the only producer (`resolve_stock_crdt`) writes `extra`
/// as an array of surplus deltas. Reading a non-array `extra` as "no
/// surplus" silently drops whatever fact it carried and receipts the
/// delivery as applied — the same fail-open shape as the sku-less
/// deletion. The whole envelope must refuse as permanent Validation,
/// before any side lands, so the item quarantines visibly instead of
/// losing a stock movement.
#[test]
fn a_crdt_envelope_with_a_non_array_extra_refuses_instead_of_dropping_it() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let base = inventory_qty(&store, "COFFEE");

    for (id, extra) in [
        (
            "extra-object",
            serde_json::json!({"sku": "COFFEE", "delta": 3}),
        ),
        ("extra-string", serde_json::json!("COFFEE:+3")),
        ("extra-number", serde_json::json!(3)),
    ] {
        let merged = serde_json::json!({
            "local": {"sku": "COFFEE", "delta": 4},
            "remote": serde_json::Value::Null,
            "extra": extra,
            "merge_type": "crdt_delta"
        })
        .to_string();
        let mut remote = OfflineQueueItem::new("stock.adjusted", &merged);
        remote.id = id.into();
        let result = queue.apply_remote_atomic(&store, &remote);
        assert!(
            matches!(
                result,
                Err(CoreError::Validation {
                    field: "payload",
                    ..
                })
            ),
            "non-array extra {extra} must refuse as malformed, got {result:?}"
        );
        assert!(
            !store.is_remote_item_applied(id).unwrap(),
            "a refused envelope must not be receipted as applied"
        );
    }
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        base,
        "no side of a refused envelope may land"
    );
}

/// Twin of the conflict-side residual rule (3d082ec13) on the direct
/// pull path: a hybrid envelope carrying its own `{sku, delta}` beside
/// `local`/`remote` is carrying a further stock fact. The applier walk
/// read only the known slots, so that delta was dropped and the
/// delivery receipted as applied — silent stock loss with no merge
/// ever involved. The residual fields must reach the arm as one side,
/// exactly as the merge preserves them.
#[test]
fn a_crdt_envelope_hybrid_own_delta_applies_on_pull() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let hybrid = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":4},"remote":null,"sku":"COFFEE","delta":3}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &hybrid).unwrap());
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        57,
        "50 + local 4 + the envelope's own hybrid delta 3"
    );
}

/// Legacy `local_extra`/`remote_extra` slots (rows written before the
/// `extra` array existed) are preserved by the conflict walk, but the
/// applier walk never read them: pulled directly, those deltas were
/// dropped and receipted. They are stock facts and must apply.
#[test]
fn a_crdt_envelope_legacy_extra_deltas_apply_on_pull() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let legacy = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":1},"remote":null,"local_extra":{"sku":"COFFEE","delta":2},"remote_extra":{"sku":"COFFEE","delta":3}}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &legacy).unwrap());
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        56,
        "50 + local 1 + local_extra 2 + remote_extra 3"
    );
}

/// An unknown top-level field from a newer client may carry facts this
/// build cannot read. Dropping it applied the known sides and
/// receipted the delivery, losing whatever it carried. Preserved as a
/// residual side it reaches the arm's deserialiser, which refuses the
/// whole envelope as permanent Validation: no side lands, nothing is
/// receipted, and the item quarantines visibly instead.
#[test]
fn a_crdt_envelope_unknown_fields_refuse_on_pull_instead_of_dropping() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let mut unknown = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":10},"remote":null,"future_deltas":[{"sku":"COFFEE","delta":3}]}"#,
    );
    unknown.id = "envelope-unknown-fields".into();
    let result = queue.apply_remote_atomic(&store, &unknown);
    assert!(
        matches!(
            result,
            Err(CoreError::Validation {
                field: "payload",
                ..
            })
        ),
        "unknown envelope fields must refuse as malformed, got {result:?}"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "no side of a refused envelope may land"
    );
    assert!(
        !store
            .is_remote_item_applied("envelope-unknown-fields")
            .unwrap(),
        "a refused envelope must not be receipted as applied"
    );
}

/// A NESTED envelope side (an old row from before the conflict depth
/// guard, or a peer that wrapped a merge twice) must flatten on pull
/// exactly as `resolve_stock_crdt` flattens it on re-merge. The applier
/// walk pushed the side verbatim, so a nested HYBRID side -- inner
/// `local`/`remote` plus its own `{sku, delta}` -- deserialised as just
/// that own delta (unknown fields ignored): the inner deltas were
/// silently dropped while the delivery receipted as applied, and a
/// plain nested side quarantined whole, losing its valid sibling too.
/// Flattening also names the same ADR-78 effect as the flattened
/// redelivery of the same union, so replay cannot double-apply it.
#[test]
fn a_nested_crdt_envelope_side_flattens_on_pull_and_replay_dedupes() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let nested = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":4},"remote":{"sku":"COFFEE","delta":5},"sku":"COFFEE","delta":3},"remote":null}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &nested).unwrap());
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        62,
        "50 + inner local 4 + inner remote 5 + the nested envelope's own delta 3"
    );

    // The same union redelivered flattened (what a re-merge produces)
    // under a fresh id is the same effect: deduped, not re-applied.
    let flattened = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":4},"remote":{"sku":"COFFEE","delta":5},"extra":[{"sku":"COFFEE","delta":3}]}"#,
    );
    assert_ne!(flattened.id, nested.id);
    assert!(
        !queue.apply_remote_atomic(&store, &flattened).unwrap(),
        "flattened redelivery of a nested union must dedupe by effect"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 62);
}

/// Negative refund LINE money (`unit_minor` / `line_minor`) had the same
/// classification hole the negative total had. Sale-present, the schema
/// CHECKs (`unit_minor >= 0`, `line_minor >= 0`) stop the row only as a
/// Db error — transient under `CoreError::is_permanent`, so the poison
/// item burns its retry budget instead of quarantining. Absent-sale,
/// there is no row to check: the line credits stock and the delivery is
/// receipted for a refund line worth less than nothing. No producer
/// mints negative line money (the originator derives both from the sale
/// line it refunds); zero stays legitimate (a free or fully-overridden
/// line). Refuse as permanent Validation on BOTH paths, before any row
/// or stock moves.
#[test]
fn a_remote_refund_with_negative_line_money_is_refused_on_both_paths() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-negline-1", 1);
    deduct_one_coffee(&store);
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    let queue = SyncQueue::new();

    for (field, from, to) in [
        (
            "refund_line.unit_minor",
            "\"unit_minor\":350",
            "\"unit_minor\":-350",
        ),
        (
            "refund_line.line_minor",
            "\"line_minor\":350",
            "\"line_minor\":-350",
        ),
    ] {
        // Absent-sale first: stock must not credit.
        let absent = OfflineQueueItem::new(
            "refund_sale",
            refund_payload("refund-negline-absent", "sale-not-here").replace(from, to),
        );
        let err = queue
            .apply_remote_atomic_full(&store, &absent)
            .expect_err("negative refund line money must be refused without the sale too");
        assert!(
            matches!(err, CoreError::Validation { field: f, .. } if f == field),
            "expected Validation on {field}, got {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            49,
            "a refused absent-sale refund must not credit stock"
        );

        // Then sale-present: permanent Validation, not a transient Db
        // CHECK failure, and no refund row.
        let present = OfflineQueueItem::new(
            "refund_sale",
            refund_payload("refund-negline-present", "sale-negline-1").replace(from, to),
        );
        let err = queue
            .apply_remote_atomic_full(&store, &present)
            .expect_err("negative refund line money must be refused, not applied");
        assert!(
            matches!(err, CoreError::Validation { field: f, .. } if f == field),
            "expected Validation on {field}, got {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            49,
            "a refused refund must not credit stock"
        );
        assert_eq!(refunds_row_count(&store, "refund-negline-present"), 0);
    }
}

/// A `stock.movement` whose identity fields are empty strings is drift,
/// not a movement. The producer always mints `id`/`item_id`/`store_id`;
/// an empty `id` is worse than malformed — `remote_effect_key` keys the
/// receipt on it, so every empty-id movement shares the effect key
/// `stock_movement:` and the SECOND distinct movement is suppressed as
/// an already-applied redelivery, silently losing its delta. Refuse
/// empty identity fields as permanent Validation before any ledger row
/// or receipt is written.
#[test]
fn a_stock_movement_with_empty_identity_fields_refuses_instead_of_sharing_a_receipt() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    for (id, field) in [
        ("movement-empty-id", "id"),
        ("movement-empty-item", "item_id"),
        ("movement-empty-store", "store_id"),
    ] {
        let mut payload = serde_json::json!({
            "id": "sm-identity-1",
            "item_id": "prod-coffee",
            "delta": 10,
            "reason": "cross-store-transfer",
            "source_terminal_id": "term-store-b",
            "source_user_id": "user-store-b",
            "store_id": "store-b",
            "created_at": "2026-01-15T00:00:00Z"
        });
        payload[field] = serde_json::json!("");
        let mut remote = OfflineQueueItem::new("stock.movement", payload.to_string());
        remote.id = id.into();
        let result = queue.apply_remote_atomic(&store, &remote);
        assert!(
            matches!(
                result,
                Err(CoreError::Validation {
                    field: "payload",
                    ..
                })
            ),
            "empty {field} must refuse as malformed, got {result:?}"
        );
        assert!(
            !store.is_remote_item_applied(id).unwrap(),
            "a refused movement must not be receipted as applied"
        );
    }
    assert!(
        store
            .list_stock_movements("prod-coffee", 10, 0)
            .unwrap()
            .iter()
            .all(|m| m.id != "sm-identity-1" && !m.id.is_empty()),
        "no refused movement may reach the ledger"
    );
}

/// Numeric-bounds audit (2026-12-25): the atomic `complete_sale` arm
/// refuses a non-positive line qty, but the legacy `apply_remote` mirror
/// still negated it unchecked — qty -5 CREDITED five units, qty 0 was a
/// silent no-op success, and qty `i64::MIN` panicked on negation
/// (overflow-checks are on in release too). The mirror must refuse the
/// same payloads the live arm refuses, before any stock moves.
#[test]
fn legacy_complete_sale_refuses_non_positive_and_min_qty() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    for qty in [-5_i64, 0, i64::MIN] {
        let remote = OfflineQueueItem::new(
            "complete_sale",
            format!(r#"{{"line_items":[{{"sku":"COFFEE","qty":{qty}}}]}}"#),
        );
        let err = queue
            .apply_remote(&store, &remote)
            .expect_err("a non-positive sale line qty must refuse on the legacy arm too");
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "qty"),
            "qty {qty}: expected Validation on qty, got {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            50,
            "qty {qty}: a refused sale line must not move stock"
        );
    }
}

/// Numeric-bounds audit (2026-12-25): refund lines for one sale line are
/// aggregated with unchecked `+=`, so two lines of qty `i64::MAX` wrapped
/// in dev and failed as a transient Db "integer overflow" (and panic
/// under the release profile's overflow-checks) instead of quarantining
/// as a permanent Validation.
/// The aggregate and the already-refunded sum must be checked.
#[test]
fn a_remote_refund_with_overflowing_line_quantities_refuses_not_panics() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-qty-overflow", 1);
    deduct_one_coffee(&store);
    let queue = SyncQueue::new();

    let payload = format!(
        concat!(
            "{{\"id\":\"refund-qty-overflow\",\"sale_id\":\"sale-qty-overflow\",",
            "\"total_minor\":0,\"currency\":\"USD\",\"reason\":\"damaged\",\"note\":\"\",",
            "\"processed_by\":\"user-1\",\"created_at\":\"2026-01-02T00:00:00.000Z\",",
            "\"lines\":[",
            "{{\"id\":\"rl-overflow-a\",\"sale_line_id\":\"sl-1\",\"sku\":\"COFFEE\",",
            "\"qty\":{max},\"unit_minor\":0,\"line_minor\":0,\"currency\":\"USD\",",
            "\"created_at\":\"2026-01-02T00:00:00.000Z\"}},",
            "{{\"id\":\"rl-overflow-b\",\"sale_line_id\":\"sl-1\",\"sku\":\"COFFEE\",",
            "\"qty\":{max},\"unit_minor\":0,\"line_minor\":0,\"currency\":\"USD\",",
            "\"created_at\":\"2026-01-02T00:00:00.000Z\"}}]}}"
        ),
        max = i64::MAX
    );
    let remote = OfflineQueueItem::new("refund_sale", payload);
    let err = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect_err("overflowing refund quantities must refuse, not panic or apply");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.qty"),
        "expected Validation on refund_line.qty, got {err:?}"
    );
    assert_eq!(refunds_row_count(&store, "refund-qty-overflow"), 0);
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund must not credit stock"
    );
}

/// Numeric-bounds audit (2026-12-25): the sale-level money cap bounds a
/// refund's TOTAL, never its booked line money. A refund totalling 350
/// whose line claims `line_minor = i64::MAX` was inserted verbatim, while
/// the originator (`create_refund`) refuses claimed line money above the
/// pro-rata ceiling of the sold line (+1 minor unit of rounding slack).
/// Mirror that ceiling when the sale line is present here.
#[test]
fn a_remote_refund_line_money_above_the_sold_line_ceiling_is_refused() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    // Sold line: qty 1, line_minor 1000, so the ceiling is 1001.
    seed_refundable_sale(&store, "sale-line-ceiling", 1);
    deduct_one_coffee(&store);
    let queue = SyncQueue::new();

    let payload = refund_payload_with_total("refund-line-ceiling", "sale-line-ceiling", 350)
        .replace(
            "\"line_minor\":350",
            &format!("\"line_minor\":{}", i64::MAX),
        );
    let remote = OfflineQueueItem::new("refund_sale", payload);
    let err = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect_err("line money above the sold line's ceiling must refuse");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.line_minor"),
        "expected Validation on refund_line.line_minor, got {err:?}"
    );
    assert_eq!(refunds_row_count(&store, "refund-line-ceiling"), 0);
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund must not credit stock"
    );
}

/// Twin of the originator cumulative line-value conservation
/// (`foundation::money::refund_line_claim_ceiling`, core split-refund
/// fix): the +1 minor unit of rounding tolerance belongs to the whole
/// refund sequence, not to each split. The sale line booked 1000 over
/// 10 units, so each one-unit split may claim 101 under the per-refund
/// pro-rata ceiling while its header total stays 100 — ten splits
/// would book 1010 of line value against 1000 sold, and neither the
/// cumulative header cap (1000 of 1000) nor the quantity cap (10 of
/// 10) ever fires. The tenth split must refuse: only 92 of tolerance
/// remains after nine claims of 101.
#[test]
fn split_remote_refunds_cannot_harvest_the_line_tolerance_per_split() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-split-line-value", 10);
    deduct_one_coffee(&store);
    let queue = SyncQueue::new();

    let split_payload = |n: i64| {
        format!(
            concat!(
                "{{\"id\":\"refund-split-{n}\",\"sale_id\":\"sale-split-line-value\",",
                "\"total_minor\":100,\"currency\":\"USD\",\"reason\":\"damaged\",",
                "\"note\":\"\",\"processed_by\":\"user-1\",",
                "\"created_at\":\"2026-01-02T00:00:00.000Z\",\"lines\":[",
                "{{\"id\":\"rl-split-{n}\",\"sale_line_id\":\"sl-1\",",
                "\"sku\":\"COFFEE\",\"qty\":1,\"unit_minor\":101,",
                "\"line_minor\":101,\"currency\":\"USD\",",
                "\"created_at\":\"2026-01-02T00:00:00.000Z\"}}]}}"
            ),
            n = n
        )
    };
    for n in 1..=9 {
        let remote = OfflineQueueItem::new("refund_sale", split_payload(n));
        queue
            .apply_remote_atomic_full(&store, &remote)
            .unwrap_or_else(|e| panic!("split refund {n} within tolerance must apply: {e:?}"));
    }
    let remote = OfflineQueueItem::new("refund_sale", split_payload(10));
    let err = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect_err("the tenth split harvests the tolerance again and must refuse");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.line_minor"),
        "expected Validation on refund_line.line_minor, got {err:?}"
    );
    assert_eq!(refunds_row_count(&store, "refund-split-10"), 0);
    let claimed: i64 = store
        .conn()
        .query_row(
            "SELECT COALESCE(SUM(line_minor), 0) FROM refund_lines",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        claimed, 909,
        "only the nine in-tolerance splits book line value"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        58,
        "a refused split must not credit stock (49 after sale, +9 splits)"
    );
}

/// Overflow audit (2026-12-27): the cumulative money cap adds the new
/// refund total to the already-refunded SUM. A prior row near
/// `i64::MAX` (a corrupt or divergent writer's row) plus any positive
/// total must quarantine as a permanent Validation, never wrap past
/// the cap and apply.
#[test]
fn a_remote_refund_total_overflowing_the_cumulative_cap_refuses() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-total-overflow", 1);
    deduct_one_coffee(&store);
    store
        .conn()
        .execute(
            "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note,
                                  processed_by, created_at, tenant_id)
             VALUES ('refund-prior-huge', 'sale-total-overflow', ?1, 'USD', 'damaged', '',
                     'user-1', '2026-01-01T00:00:00.000Z', 'default')",
            rusqlite::params![i64::MAX - 5],
        )
        .unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-total-overflow", "sale-total-overflow", 10),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect_err("a cumulative refund total past i64::MAX must refuse, not wrap");
    assert!(
        matches!(&err, CoreError::Validation { field, message }
            if *field == "total" && message.contains("overflow")),
        "expected Validation overflow on total, got {err:?}"
    );
    assert_eq!(refunds_row_count(&store, "refund-total-overflow"), 0);
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund must not credit stock"
    );
}

/// Overflow audit (2026-12-27): claimed line money is aggregated per
/// sale line before the pro-rata ceiling check. Two lines each
/// claiming `i64::MAX` must quarantine as a permanent Validation;
/// a wrapped (negative) aggregate would slip under the ceiling and
/// the poison lines would be inserted verbatim.
#[test]
fn a_remote_refund_with_overflowing_line_money_refuses() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-line-money-overflow", 2);
    deduct_one_coffee(&store);
    let queue = SyncQueue::new();

    let payload = format!(
        concat!(
            "{{\"id\":\"refund-line-money-overflow\",\"sale_id\":\"sale-line-money-overflow\",",
            "\"total_minor\":0,\"currency\":\"USD\",\"reason\":\"damaged\",\"note\":\"\",",
            "\"processed_by\":\"user-1\",\"created_at\":\"2026-01-02T00:00:00.000Z\",",
            "\"lines\":[",
            "{{\"id\":\"rl-money-a\",\"sale_line_id\":\"sl-1\",\"sku\":\"COFFEE\",",
            "\"qty\":1,\"unit_minor\":0,\"line_minor\":{max},\"currency\":\"USD\",",
            "\"created_at\":\"2026-01-02T00:00:00.000Z\"}},",
            "{{\"id\":\"rl-money-b\",\"sale_line_id\":\"sl-1\",\"sku\":\"COFFEE\",",
            "\"qty\":1,\"unit_minor\":0,\"line_minor\":{max},\"currency\":\"USD\",",
            "\"created_at\":\"2026-01-02T00:00:00.000Z\"}}]}}"
        ),
        max = i64::MAX
    );
    let remote = OfflineQueueItem::new("refund_sale", payload);
    let err = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect_err("overflowing claimed line money must refuse, not wrap under the ceiling");
    assert!(
        matches!(&err, CoreError::Validation { field, message }
            if *field == "refund_line.line_minor" && message.contains("overflow")),
        "expected Validation overflow on refund_line.line_minor, got {err:?}"
    );
    assert_eq!(refunds_row_count(&store, "refund-line-money-overflow"), 0);
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund must not credit stock"
    );
}

/// Overflow audit (2026-12-27): the per-line quantity cap adds the
/// requested units to the already-refunded SUM. A prior refund line
/// carrying `i64::MAX` units plus one more requested unit must
/// quarantine as a permanent Validation, never wrap negative and
/// pass under the sold quantity.
#[test]
fn a_remote_refund_qty_overflowing_the_already_refunded_sum_refuses() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-qty-sum-overflow", 1);
    deduct_one_coffee(&store);
    store
        .conn()
        .execute(
            "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note,
                                  processed_by, created_at, tenant_id)
             VALUES ('refund-prior-qty', 'sale-qty-sum-overflow', 0, 'USD', 'damaged', '',
                     'user-1', '2026-01-01T00:00:00.000Z', 'default')",
            [],
        )
        .unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty,
                                       unit_minor, line_minor, currency, created_at)
             VALUES ('rl-prior-qty', 'refund-prior-qty', 'sl-1', 'COFFEE', ?1,
                     0, 0, 'USD', '2026-01-01T00:00:00.000Z')",
            rusqlite::params![i64::MAX],
        )
        .unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-qty-sum-overflow", "sale-qty-sum-overflow", 0),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect_err("already-refunded qty plus one more must refuse, not wrap");
    assert!(
        matches!(&err, CoreError::Validation { field, message }
            if *field == "refund_line.qty" && message.contains("overflow")),
        "expected Validation overflow on refund_line.qty, got {err:?}"
    );
    assert_eq!(refunds_row_count(&store, "refund-qty-sum-overflow"), 0);
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund must not credit stock"
    );
}

/// Numeric-bounds audit (2026-12-25): a replicated non-cash tender above
/// the sale total was inserted verbatim (up to `i64::MAX`), while the
/// originator's split validation refuses any non-cash overage — only cash
/// change may exceed the bill. A single non-cash split can therefore
/// never exceed the total it was minted against. Cash overage stays
/// legitimate, and a tender in another currency than the sale's is not
/// comparable money at all.
#[test]
fn a_remote_non_cash_payment_above_the_sale_total_is_refused() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-pay-bound", "completed");

    for (id, amount) in [("pay-card-over", 1001_i64), ("pay-card-max", i64::MAX)] {
        let remote = OfflineQueueItem::new(
            "payment.recorded",
            format!(
                r#"{{"id":"{id}","sale_id":"sale-pay-bound","method":"CARD","amount_minor":{amount},"currency":"USD","created_at":"2026-01-01T00:00:00Z"}}"#
            ),
        );
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("a non-cash tender above the sale total must refuse");
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "amount_minor"),
            "amount {amount}: expected Validation on amount_minor, got {err:?}"
        );
    }

    let foreign = OfflineQueueItem::new(
        "payment.recorded",
        r#"{"id":"pay-eur","sale_id":"sale-pay-bound","method":"CARD","amount_minor":1000,"currency":"EUR","created_at":"2026-01-01T00:00:00Z"}"#,
    );
    assert!(
        matches!(
            queue.apply_remote_atomic(&store, &foreign),
            Err(CoreError::CurrencyMismatch(..))
        ),
        "a tender denominated unlike the sale must refuse"
    );
    assert_eq!(
        payments_row_count(&store),
        0,
        "refused tenders write no row"
    );

    // Cash change is the one legitimate overage.
    let cash = OfflineQueueItem::new(
        "payment.recorded",
        r#"{"id":"pay-cash-over","sale_id":"sale-pay-bound","method":"CASH","amount_minor":1500,"currency":"USD","created_at":"2026-01-01T00:00:00Z"}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &cash).unwrap());
    assert_eq!(payments_row_count(&store), 1);
}

/// Pin (already correct): extreme stock deltas refuse through the
/// checked writers — `i64::MAX` on top of 50 would overflow the quantity,
/// `i64::MIN` would drive it negative. Neither may land or be receipted.
#[test]
fn extreme_stock_deltas_refuse_and_move_nothing() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    for delta in [i64::MAX, i64::MIN] {
        let remote = OfflineQueueItem::new(
            "stock.adjusted",
            format!(r#"{{"sku":"COFFEE","delta":{delta}}}"#),
        );
        assert!(
            queue.apply_remote_atomic(&store, &remote).is_err(),
            "delta {delta} must refuse"
        );
        assert!(
            !store.is_remote_item_applied(&remote.id).unwrap(),
            "delta {delta}: a refused delta must not be receipted as applied"
        );
        assert_eq!(inventory_qty(&store, "COFFEE"), 50);
    }
}

/// Pin (already correct): a `complete_sale` line of qty `i64::MAX`
/// refuses as insufficient stock instead of wrapping the deduction.
#[test]
fn a_complete_sale_line_of_max_qty_refuses_and_deducts_nothing() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new(
        "complete_sale",
        format!(
            r#"{{"line_items":[{{"sku":"COFFEE","qty":{}}}]}}"#,
            i64::MAX
        ),
    );
    assert!(queue.apply_remote_atomic(&store, &remote).is_err());
    assert!(!store.is_remote_item_applied(&remote.id).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
}

/// Pin (already correct): `product.created` with a negative price or a
/// negative initial stock refuses at the store boundary and creates
/// nothing (the live arm's `-1` price sentinel rides the same guard).
#[test]
fn product_created_with_negative_price_or_initial_stock_refuses() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    for (sku, payload) in [
        (
            "NEG-PRICE",
            r#"{"sku":"NEG-PRICE","name":"New","price_minor":-5,"currency":"USD","initial_stock":5}"#,
        ),
        (
            "NEG-STOCK",
            r#"{"sku":"NEG-STOCK","name":"New","price_minor":100,"currency":"USD","initial_stock":-5}"#,
        ),
    ] {
        let remote = OfflineQueueItem::new("product.created", payload);
        assert!(
            queue.apply_remote_atomic(&store, &remote).is_err(),
            "{sku} must refuse"
        );
        assert!(
            store.product_id_by_sku(sku).unwrap().is_none(),
            "{sku}: no product may be created from a refused payload"
        );
        assert!(!store.is_remote_item_applied(&remote.id).unwrap());
    }
}

/// A remote-won resolution whose applier REFUSES must not consume the
/// local item. `apply_resolution` used to mark the local row resolved
/// (status `synced`, "remote won" marker) BEFORE applying the winner, so
/// a refusal propagated an error while the local row was already gone
/// from the pending set: the conflict could never be re-presented, the
/// winner never landed, and the marker claimed the opposite. The whole
/// resolution — marker, winner application, receipt — is one outcome
/// and must commit or roll back together, leaving the local item
/// pending for the next cycle on refusal.
#[test]
fn apply_resolution_refusal_leaves_the_local_item_pending() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    store
        .conn()
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at,
                                      product_type, version)
                 VALUES ('prod-tea', 'TEA', 'Tea', 100, 'USD',
                         '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail', 1)",
            [],
        )
        .unwrap();
    let local = queue
        .enqueue(
            &store,
            "product.created",
            r#"{"sku":"TEA","name":"Tea","price_minor":100,"currency":"USD","initial_stock":0}"#,
        )
        .unwrap();
    let payload = serde_json::json!({
        "sku": "TEA",
        "name": "Different Tea",
        "price_minor": 999,
        "currency": "USD",
        "initial_stock": 0,
        "product_type": "retail",
    })
    .to_string();
    let mut remote = OfflineQueueItem::new("product.created", &payload);
    remote.id = "remote-winner-refused-pending".into();

    let result = queue.apply_resolution(
        &store,
        &ResolvedItem {
            local: Some(local.clone()),
            remote: Some(remote.clone()),
            winner: remote,
        },
    );

    assert!(
        matches!(result, Err(CoreError::Conflict { .. })),
        "an applier refusal must propagate: {result:?}"
    );
    let row = store
        .list_all_offline()
        .unwrap()
        .into_iter()
        .find(|item| item.id == local.id)
        .expect("the local row must still exist");
    assert_eq!(
        row.status,
        OfflineQueueStatus::Pending,
        "a refused winner must leave the local item pending so the          conflict is re-presented, not mark it resolved"
    );
    assert!(
        row.last_error.is_none(),
        "no resolution marker may claim a resolution that did not land: {:?}",
        row.last_error
    );
}

/// The CRDT arm of the same atomicity rule: if enqueueing the merged
/// winner fails (here its id collides with an existing queue row), the
/// local item must not already be marked resolved — that ordering lost
/// the merged delta silently, because a synced local row is never
/// re-pushed and the merge is never recomputed.
#[test]
fn apply_resolution_failed_merge_enqueue_leaves_the_local_item_pending() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let local = queue
        .enqueue(&store, "stock.adjusted", r#"{"sku":"COFFEE","delta":5}"#)
        .unwrap();
    let squatter = queue.enqueue(&store, "test", "{}").unwrap();
    let remote = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","delta":-3}"#);
    let mut winner = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":5},"remote":{"sku":"COFFEE","delta":-3}}"#,
    );
    winner.id = squatter.id.clone();

    let result = queue.apply_resolution(
        &store,
        &ResolvedItem {
            local: Some(local.clone()),
            remote: Some(remote),
            winner,
        },
    );

    assert!(
        result.is_err(),
        "a merged winner that cannot be enqueued must surface: {result:?}"
    );
    let row = store
        .list_all_offline()
        .unwrap()
        .into_iter()
        .find(|item| item.id == local.id)
        .expect("the local row must still exist");
    assert_eq!(
        row.status,
        OfflineQueueStatus::Pending,
        "a failed merge enqueue must leave the local item pending,          not mark it resolved and drop the merged delta"
    );
    assert_eq!(
        store.list_all_offline().unwrap().len(),
        2,
        "no partial winner row may be left behind"
    );
}

/// Numeric-residuals audit (2026-12-25): the single-tender bound refuses a
/// non-cash split above the sale total, but tenders arrive one item at a
/// time, so two individually legal card splits (600 + 500 against a 1000
/// sale) cumulatively took money twice. The originator validates the
/// WHOLE split set (`validate_payment_splits_cover_total`): excess over
/// the bill may not exceed the cash leg, which is exactly "cumulative
/// non-cash <= total". At ingest the tender that would push cumulative
/// non-cash past the total refuses; a cash tender never does, because
/// its overage is the change handed back.
#[test]
fn cumulative_non_cash_tenders_above_the_sale_total_are_refused() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-pay-cumulative", "completed");
    let tender = |id: &str, sale: &str, method: &str, amount: i64| {
        OfflineQueueItem::new(
            "payment.recorded",
            format!(
                r#"{{"id":"{id}","sale_id":"{sale}","method":"{method}","amount_minor":{amount},"currency":"USD","created_at":"2026-01-01T00:00:00Z"}}"#
            ),
        )
    };

    // 600 + 400 lands exactly on the 1000 total: both legal.
    assert!(
        queue
            .apply_remote_atomic(
                &store,
                &tender("pay-card-a", "sale-pay-cumulative", "CARD", 600)
            )
            .unwrap()
    );
    assert!(
        queue
            .apply_remote_atomic(
                &store,
                &tender("pay-card-b", "sale-pay-cumulative", "card", 400)
            )
            .unwrap()
    );

    // One more non-cash minor unit is money taken twice.
    let over = tender("pay-card-c", "sale-pay-cumulative", "CARD", 1);
    let err = queue
        .apply_remote_atomic(&store, &over)
        .expect_err("cumulative non-cash above the sale total must refuse");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "amount_minor"),
        "expected Validation on amount_minor, got {err:?}"
    );
    assert_eq!(
        payments_row_count(&store),
        2,
        "the refused tender writes no row"
    );
    assert!(
        !store.is_remote_item_applied(&over.id).unwrap(),
        "a refused tender must not be receipted as applied"
    );

    // Cash overage after a fully card-paid bill is still change, not a
    // second taking: the originator allows excess up to the cash leg.
    assert!(
        queue
            .apply_remote_atomic(
                &store,
                &tender("pay-cash-change", "sale-pay-cumulative", "CASH", 1500)
            )
            .unwrap()
    );

    // Cash first does not raise the non-cash ceiling: 2000 cash + 600
    // card + 500 card is excess 2100 against a 2000 cash leg, which the
    // originator refuses. The legacy mirror shares the applier and must
    // refuse the same tender.
    seed_sale_row(&store, "sale-pay-cash-first", "completed");
    assert!(
        queue
            .apply_remote_atomic(
                &store,
                &tender("pay-cash-first", "sale-pay-cash-first", "CASH", 2000)
            )
            .unwrap()
    );
    assert!(
        queue
            .apply_remote_atomic(
                &store,
                &tender("pay-card-d", "sale-pay-cash-first", "CARD", 600)
            )
            .unwrap()
    );
    let err = queue
        .apply_remote(
            &store,
            &tender("pay-card-e", "sale-pay-cash-first", "CARD", 500),
        )
        .expect_err("the legacy arm must refuse cumulative non-cash overage too");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "amount_minor"),
        "expected Validation on amount_minor, got {err:?}"
    );
    assert_eq!(payments_row_count(&store), 5);
}

/// Numeric-residuals audit (2026-12-25): `stock.movement` inserted its
/// delta verbatim into the ledger. An extreme delta is a poison row the
/// daemon's rebuild then wedges on: `SUM(delta)` overflows SQLite's
/// i64, and the heal step's `inventory.qty - SUM(delta)` overflows for a
/// sufficiently negative sum (`i64::MIN` always) — every later tick
/// re-runs the same failing rebuild. The originator mints a movement
/// only through checked `current_qty + delta`, so ingest refuses a
/// delta whose resulting ledger sums (or the heal subtraction) cannot
/// be represented, as a permanent Validation, before any row lands.
#[test]
fn extreme_stock_movement_deltas_refuse_instead_of_poisoning_the_ledger() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let movement = |id: &str, delta: i64| {
        OfflineQueueItem::new(
            "stock.movement",
            format!(
                r#"{{"id":"{id}","item_id":"prod-coffee","delta":{delta},"reason":null,"source_terminal_id":null,"source_user_id":null,"store_id":"store-b","created_at":"2026-01-15T00:00:00Z"}}"#
            ),
        )
    };
    let ledger_rows = |store: &Store<'_>| -> i64 {
        store
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM stock_movements WHERE item_id = 'prod-coffee'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };

    // Inventory holds 50 unbacked units, so +MAX cannot be represented
    // as a resulting quantity; MIN and -MAX overflow the rebuild heal
    // subtraction (50 - delta_sum) even though each fits i64 alone.
    for (id, delta) in [
        ("sm-max", i64::MAX),
        ("sm-min", i64::MIN),
        ("sm-neg-max", -i64::MAX),
    ] {
        let remote = movement(id, delta);
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("an extreme stock.movement delta must refuse at ingest");
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "delta"),
            "delta {delta}: expected Validation on delta, got {err:?}"
        );
        assert!(
            !store.is_remote_item_applied(&remote.id).unwrap(),
            "delta {delta}: a refused movement must not be receipted"
        );
    }
    assert_eq!(
        ledger_rows(&store),
        0,
        "no refused movement may reach the ledger"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);

    // The legacy mirror refuses the same extreme instead of inserting it.
    let err = queue
        .apply_remote(&store, &movement("sm-legacy-min", i64::MIN))
        .expect_err("the legacy arm must refuse an extreme delta too");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "delta"),
        "expected Validation on delta, got {err:?}"
    );
    assert_eq!(ledger_rows(&store), 0);

    // Cumulative inside one CRDT envelope: each delta is checked against
    // the ledger the earlier envelope rows just wrote, and the refusal
    // rolls the whole item back — the first row must not survive alone.
    let side = |id: &str, delta: i64| {
        serde_json::json!({
            "id": id, "item_id": "prod-coffee", "delta": delta,
            "reason": null, "source_terminal_id": null,
            "source_user_id": null, "store_id": "store-b",
            "created_at": "2026-01-15T00:00:00Z"
        })
    };
    let merged = serde_json::json!({
        "local": side("sm-env-a", i64::MAX - 60),
        "remote": side("sm-env-b", 100),
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.movement", &merged);
    assert!(
        queue.apply_remote_atomic(&store, &remote).is_err(),
        "envelope deltas that cumulatively overflow must refuse"
    );
    assert_eq!(
        ledger_rows(&store),
        0,
        "a refused envelope leaves no partial ledger rows"
    );

    // A large but representable delta still applies.
    assert!(
        queue
            .apply_remote_atomic(&store, &movement("sm-large", 1_000_000))
            .unwrap()
    );
    assert_eq!(ledger_rows(&store), 1);

    // Boundary: exactly filling the quantity to i64::MAX is the
    // originator's checked_add succeeding, so it applies.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    assert!(
        queue
            .apply_remote_atomic(&store, &movement("sm-boundary", i64::MAX - 50))
            .unwrap()
    );
    assert_eq!(ledger_rows(&store), 1);
}

/// Versioned-delete contract (2026-12-25): when the producer chain
/// learns to carry `version` on `product.deleted` (today it emits
/// `{"sku": …}` alone — see the conflict-matrix pin), the applier must
/// accept the versioned shape on both dispatchers: the extra field is
/// conflict metadata, not payload drift, and must not dead-letter the
/// deletion or leave the product sellable here.
#[test]
fn a_versioned_product_deleted_payload_applies_on_both_arms() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    for (id, sku) in [("prod-tea", "TEA"), ("prod-coffee", "COFFEE")] {
        store
            .conn()
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at,
                                          product_type, version)
                     VALUES (?1, ?2, ?2, 500, 'USD',
                             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail', 3)",
                rusqlite::params![id, sku],
            )
            .unwrap();
    }

    let atomic = OfflineQueueItem::new("product.deleted", r#"{"sku":"TEA","version":4}"#);
    assert!(
        queue.apply_remote_atomic(&store, &atomic).unwrap(),
        "a versioned deletion must apply on the atomic arm"
    );
    assert!(store.get_product("TEA").unwrap().is_none());

    let legacy = OfflineQueueItem::new("product.deleted", r#"{"sku":"COFFEE","version":4}"#);
    queue
        .apply_remote(&store, &legacy)
        .expect("a versioned deletion must apply on the legacy arm");
    assert!(store.get_product("COFFEE").unwrap().is_none());
}

/// Out-of-order delivery sweep (2026-12-25): a pull item whose
/// prerequisite has not landed yet must land correctly once it does,
/// refuse permanently, or defer retryably — never silently wrong.
///
/// The stock arms were the silently-wrong class: `stock.adjusted` and
/// `complete_sale` for a sku whose `product.created` had not arrived
/// yet failed `NotFound`, which `is_permanent` quarantined on the
/// FIRST attempt — so the create landing one item later could never
/// rescue the delta, and stock silently diverged. An absent product
/// is a causal-ordering fact, not poison bytes: the identical item
/// succeeds after the create, so it must keep its retry budget.
#[test]
fn out_of_order_stock_arms_defer_until_product_created_lands() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let adjust = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"TEA","delta":5}"#);
    assert!(queue.apply_remote_atomic(&store, &adjust).is_err());
    assert!(
        !store.is_remote_failure_dead_lettered(&adjust.id).unwrap(),
        "adjust-before-create must defer, not quarantine on first failure"
    );

    let sale = OfflineQueueItem::new(
        "complete_sale",
        r#"{"sale_id":"sale-ooo-1","line_items":[{"sku":"TEA","qty":2}]}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &sale).is_err());
    assert!(
        !store.is_remote_failure_dead_lettered(&sale.id).unwrap(),
        "sale-before-create must defer, not quarantine on first failure"
    );

    // The prerequisite lands; both deferred items now apply on replay.
    let create = OfflineQueueItem::new(
        "product.created",
        r#"{"sku":"TEA","name":"Tea","price_minor":500,"currency":"USD","initial_stock":10}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &create).unwrap());
    assert!(queue.apply_remote_atomic(&store, &adjust).unwrap());
    assert!(queue.apply_remote_atomic(&store, &sale).unwrap());
    assert_eq!(
        inventory_qty(&store, "TEA"),
        13,
        "10 initial + 5 adjustment - 2 sold, in causal order at last"
    );
}

/// The sale-scoped arms before their sale exists are the documented
/// topology case, pinned here as one sweep: consumed, nothing
/// fabricated. A sale row never arrives through these arms (snapshot
/// import owns it), so deferring would only dead-letter behind a row
/// this terminal may legitimately never hold. The refund arm is the
/// exception that still moves stock, so refund-before-sale followed
/// by the sale's deduction nets to the in-order quantity.
#[test]
fn out_of_order_sale_arms_consume_without_fabricating() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    for (action, payload) in [
        ("void_sale", r#"{"sale_id":"sale-ooo-2"}"#.to_string()),
        ("finalize_sale", r#"{"sale_id":"sale-ooo-2"}"#.to_string()),
        (
            "payment.recorded",
            r#"{"id":"pay-ooo-1","sale_id":"sale-ooo-2","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z"}"#
                .to_string(),
        ),
    ] {
        let item = OfflineQueueItem::new(action, &payload);
        assert!(
            queue.apply_remote_atomic(&store, &item).unwrap(),
            "{action} before its sale is consumed, not an error"
        );
    }
    assert_eq!(sales_row_count(&store), 0, "no sale row may be fabricated");
    assert_eq!(
        payments_row_count(&store),
        0,
        "no payment row without its sale"
    );

    // Refund before sale credits stock now; the sale deduction landing
    // later nets to the in-order quantity (50 - 1 sold + 1 refunded).
    let refund = OfflineQueueItem::new("refund_sale", refund_payload("refund-ooo-1", "sale-ooo-3"));
    assert!(queue.apply_remote_atomic(&store, &refund).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 51);
    let sale = OfflineQueueItem::new(
        "complete_sale",
        r#"{"sale_id":"sale-ooo-3","line_items":[{"sku":"COFFEE","qty":1}]}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &sale).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
}

/// Delete-before-create and update-before-create, pinned as the
/// current contract: the delete is consumed as already-satisfied and
/// a later create lands (no tombstone exists, and the delete payload
/// carries no version to distinguish a stale delete from a legitimate
/// recreate — the versioned-delete producer follow-up owns that);
/// `product.updated` is not an action this build implements and
/// refuses permanently instead of silently dropping the update.
#[test]
fn out_of_order_delete_and_update_before_create_pin_contract() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let delete = OfflineQueueItem::new("product.deleted", r#"{"sku":"TEA"}"#);
    assert!(queue.apply_remote_atomic(&store, &delete).unwrap());
    let create = OfflineQueueItem::new(
        "product.created",
        r#"{"sku":"TEA","name":"Tea","price_minor":500,"currency":"USD","initial_stock":3}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &create).unwrap());
    assert!(
        store.get_product("TEA").unwrap().is_some(),
        "create after delete lands: no tombstone distinguishes stale delete from recreate"
    );

    let update = OfflineQueueItem::new(
        "product.updated",
        r#"{"sku":"TEA","name":"Tea v2","price_minor":600,"currency":"USD","initial_stock":3}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &update).is_err());
    assert!(
        store.is_remote_failure_dead_lettered(&update.id).unwrap(),
        "an unimplemented action quarantines visibly, never silently drops"
    );
}

/// Currency/locale audit (2026-12-25): the refund HEADER was checked
/// against the sale, but a refund LINE's currency was never read — a
/// USD refund whose line claimed EUR (or garbage) inserted that line
/// verbatim, and its `line_minor` was measured against the USD
/// per-line ceiling as if the units were comparable. The producer
/// cannot mint this: the bridge folds every line's parsed currency
/// into the sale-currency total (`checked_add` refuses a mismatch)
/// and the outbox carries those same bytes for header and lines.
/// Refuse a foreign or unparseable line currency on BOTH paths —
/// absent-sale there is no row to constrain, only stock to credit,
/// and a corrupt payload must not credit it. A garbage HEADER
/// currency on the absent-sale path refuses for the same reason
/// (sale-present it already mismatches the sale).
#[test]
fn a_remote_refund_line_in_another_currency_is_refused_on_both_paths() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-line-cur-1", 1);
    deduct_one_coffee(&store);
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    let queue = SyncQueue::new();

    // Sale-present: header USD matches the sale, the line claims EUR.
    let foreign_line = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-line-eur", "sale-line-cur-1").replace(
            "\"line_minor\":350,\"currency\":\"USD\"",
            "\"line_minor\":350,\"currency\":\"EUR\"",
        ),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &foreign_line)
        .expect_err("a refund line denominated unlike the sale must refuse");
    assert!(
        matches!(err, CoreError::CurrencyMismatch(ref expected, ref got) if expected == "USD" && got == "EUR"),
        "expected CurrencyMismatch(USD, EUR), got {err:?}"
    );
    assert_eq!(refunds_row_count(&store, "refund-line-eur"), 0);
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "a refused refund must not credit stock"
    );

    // Absent-sale: an unparseable line currency must not credit stock.
    let garbage_line = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-line-garbage", "sale-not-here").replace(
            "\"line_minor\":350,\"currency\":\"USD\"",
            "\"line_minor\":350,\"currency\":\"U1D\"",
        ),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &garbage_line)
        .expect_err("an unparseable refund line currency must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "refund_line.currency"),
        "expected Validation on refund_line.currency, got {err:?}"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);

    // Absent-sale: a garbage header currency refuses too, even when
    // the lines agree with it.
    let garbage_header = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-header-garbage", "sale-not-here")
            .replace("\"currency\":\"USD\"", "\"currency\":\"U1D\""),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &garbage_header)
        .expect_err("an unparseable refund currency must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "currency"),
        "expected Validation on currency, got {err:?}"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
}

/// Currency/locale audit (2026-12-25): the payment arm already
/// compares currencies trim/case-insensitively (a local sale row
/// spelled `usd` must not quarantine a tender the originator minted
/// as `USD`), but the refund arm compared exact bytes — the same
/// spelling divergence dead-lettered a legitimate refund. Accept the
/// spelling variants the payment arm accepts, and STORE the
/// canonical code: exact-match SQL downstream (the cumulative
/// refund SUM, the receivable shrink) reads these rows back, so a
/// verbatim ` usd ` row would escape both.
#[test]
fn a_remote_refund_in_lowercase_applies_and_stores_the_canonical_currency() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-lower-1", 1);
    deduct_one_coffee(&store);
    // The receivable itself carries the lowercase spelling a
    // divergent writer left behind; the shrink must still find it.
    store
        .conn()
        .execute(
            "INSERT INTO receivables (id, tenant_id, customer_id, sale_id, amount_minor,
                                      paid_minor, currency, status)
             VALUES ('recv-lower-1', 'default', 'cust-1', 'sale-lower-1', 1000, 0, 'usd', 'open')",
            [],
        )
        .unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-lower-1", "sale-lower-1")
            .replace(
                "\"currency\":\"USD\",\"reason\"",
                "\"currency\":\" usd \",\"reason\"",
            )
            .replace(
                "\"line_minor\":350,\"currency\":\"USD\"",
                "\"line_minor\":350,\"currency\":\"usd\"",
            ),
    );
    assert!(
        queue
            .apply_remote_atomic_full(&store, &remote)
            .expect("a lowercase-spelled refund in the sale currency must apply")
            .applied
    );
    let (header_currency, line_currency): (String, String) = store
        .conn()
        .query_row(
            "SELECT r.currency, rl.currency FROM refunds r
             JOIN refund_lines rl ON rl.refund_id = r.id WHERE r.id = 'refund-lower-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        header_currency, "USD",
        "the header stores the canonical code"
    );
    assert_eq!(line_currency, "USD", "the line stores the canonical code");
    let (amount, status): (i64, String) = store
        .conn()
        .query_row(
            "SELECT amount_minor, status FROM receivables WHERE id = 'recv-lower-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(amount, 0, "the receivable shrink finds the lowercase row");
    assert_eq!(status, "paid");
}

/// Currency/locale audit (2026-12-25): the cumulative money cap sums
/// prior refunds with an exact `currency = ?` match, so a prior row
/// stored lowercase (written before canonical storage, or by a
/// divergent writer) was invisible to the cap — 700 already refunded
/// plus a new 400 against a 1,000 sale applied. The cap must count
/// every spelling of the sale currency.
#[test]
fn the_refund_cap_counts_a_prior_refund_stored_in_lowercase() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-cap-lower-1", 1);
    deduct_one_coffee(&store);
    store
        .conn()
        .execute(
            "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note,
                                  processed_by, created_at, tenant_id)
             VALUES ('refund-prior-lower', 'sale-cap-lower-1', 700, 'usd', 'damaged', '',
                     'user-1', '2026-01-01T00:00:00.000Z', 'default')",
            [],
        )
        .unwrap();
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-cap-lower-1", "sale-cap-lower-1", 400),
    );
    let err = queue
        .apply_remote_atomic_full(&store, &remote)
        .expect_err("700 already refunded + 400 exceeds the 1,000 sale");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "total"),
        "expected the cumulative cap to refuse, got {err:?}"
    );
    assert_eq!(refunds_row_count(&store, "refund-cap-lower-1"), 0);
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
}

/// Currency/locale audit (2026-12-25): the payment arm validates the
/// currency by parsing a TRIMMED copy and compares trim/case-
/// insensitively, but then inserted the payload bytes verbatim — a
/// ` usd ` tender landed as a ` usd ` row that exact-match SQL
/// downstream (the originator's uncollected-tender SUM, shift-close
/// grouping) cannot see. Store the canonical code the parse already
/// produced. The IDR half pins the minor-unit scale: IDR is a
/// 0-exponent currency, so 15,000 minor IS Rp15,000 and must land
/// unscaled, exactly as a USD amount lands in cents.
#[test]
fn a_remote_payment_stores_the_canonical_currency_and_unscaled_minor_units() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_sale_row(&store, "sale-pay-lower-1", "completed");
    store
        .conn()
        .execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                tendered_minor, discount_percent, discount_label, user_id,
                                created_at, updated_at, subtotal_minor, tax_total_minor, version)
             VALUES ('sale-pay-idr-1', 15000, 'IDR', 1, 'completed', 'CASH', 15000, 0, NULL,
                     'user-1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 15000, 0, 1)",
            [],
        )
        .unwrap();
    let queue = SyncQueue::new();

    let padded = OfflineQueueItem::new(
        "payment.recorded",
        r#"{"id":"pay-padded-1","sale_id":"sale-pay-lower-1","method":"CARD","amount_minor":1000,"currency":" usd ","created_at":"2026-01-01T00:00:00Z"}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &padded).unwrap());
    let stored: String = store
        .conn()
        .query_row(
            "SELECT currency FROM payments WHERE id = 'pay-padded-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, "USD", "the tender stores the canonical code");

    let idr = OfflineQueueItem::new(
        "payment.recorded",
        r#"{"id":"pay-idr-1","sale_id":"sale-pay-idr-1","method":"CASH","amount_minor":15000,"currency":"IDR","created_at":"2026-01-01T00:00:00Z"}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &idr).unwrap());
    let (amount, currency): (i64, String) = store
        .conn()
        .query_row(
            "SELECT amount_minor, currency FROM payments WHERE id = 'pay-idr-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(amount, 15000, "IDR minor units land unscaled (0 exponent)");
    assert_eq!(currency, "IDR");
}

/// Currency/locale audit (2026-12-25): a payment whose sale is absent
/// here is consumed without a row — a topology fact. But its
/// currency was only validated inside the insert, so a GARBAGE
/// currency was receipted as applied on both dispatchers, exactly
/// the silent acceptance the garbage-`created_at` refusal already
/// rejects for this arm. No producer mints an unparseable currency
/// (the outbox carries the sale's typed `Currency` bytes), so
/// refusing cannot quarantine legitimate sync.
#[test]
fn a_remote_payment_with_a_garbage_currency_is_refused_without_its_sale() {
    for legacy in [false, true] {
        let store_conn = migrations::fresh_db();
        let store = setup_store(&store_conn);
        let queue = SyncQueue::new();
        let remote = OfflineQueueItem::new(
            "payment.recorded",
            r#"{"id":"pay-garbage-1","sale_id":"sale-not-here","method":"CARD","amount_minor":1000,"currency":"U1D","created_at":"2026-01-01T00:00:00Z"}"#,
        );
        let result = if legacy {
            #[allow(deprecated)]
            queue.apply_remote(&store, &remote).map(|_| ())
        } else {
            queue.apply_remote_atomic(&store, &remote).map(|_| ())
        };
        assert!(
            matches!(&result, Err(CoreError::Validation { field, .. }) if *field == "currency"),
            "legacy={legacy}: expected Validation on currency, got {result:?}"
        );
        assert_eq!(payments_row_count(&store), 0);
    }
}

/// Currency/locale audit (2026-12-25): both `complete_sale`
/// producers carry the sale's `currency` (the settlement outbox and
/// `SaleSyncEnqueuer`), but the arm never read it — a payload
/// denominated unlike the local sale row, or carrying garbage,
/// deducted stock and was receipted as applied, while the payment
/// and refund arms refuse the same divergence as not-comparable
/// money. Parity: a PRESENT currency must parse and, where the sale
/// row exists here, match it (spelling variants accepted, as the
/// payment arm accepts them). An ABSENT currency still applies —
/// payloads minted before the field existed deduct exactly as
/// today, and the arm writes no money either way.
#[test]
fn a_remote_complete_sale_in_another_currency_is_refused() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_sale_row(&store, "sale-complete-cur-1", "completed");
    let queue = SyncQueue::new();

    let foreign = OfflineQueueItem::new(
        "complete_sale",
        r#"{"sale_id":"sale-complete-cur-1","total_minor":1000,"currency":"EUR","line_items":[{"sku":"COFFEE","qty":1}]}"#,
    );
    let err = queue
        .apply_remote_atomic(&store, &foreign)
        .expect_err("a complete_sale denominated unlike the local sale must refuse");
    assert!(
        matches!(err, CoreError::CurrencyMismatch(ref expected, ref got) if expected == "USD" && got == "EUR"),
        "expected CurrencyMismatch(USD, EUR), got {err:?}"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "a refused complete_sale must not deduct stock"
    );

    let garbage = OfflineQueueItem::new(
        "complete_sale",
        r#"{"sale_id":"sale-complete-cur-1","currency":"U1D","line_items":[{"sku":"COFFEE","qty":1}]}"#,
    );
    let err = queue
        .apply_remote_atomic(&store, &garbage)
        .expect_err("an unparseable complete_sale currency must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "currency"),
        "expected Validation on currency, got {err:?}"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);

    // The same currency spelled lowercase is the same money and
    // deducts; no currency at all (a pre-field payload) deducts too.
    let lowercase = OfflineQueueItem::new(
        "complete_sale",
        r#"{"sale_id":"sale-complete-cur-1","currency":"usd","line_items":[{"sku":"COFFEE","qty":1}]}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &lowercase).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    // A different sale id: the same id would dedupe on the
    // `sale:<id>:deduct` effect key before reaching the arm.
    let absent = OfflineQueueItem::new(
        "complete_sale",
        r#"{"sale_id":"sale-complete-cur-2","line_items":[{"sku":"COFFEE","qty":1}]}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &absent).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);
}

/// Pin (already correct): the `product.created` producer clones the
/// caller's raw currency string into the event after parse-validating
/// it, so a lowercase `idr` is a LEGITIMATE payload — the arm parses
/// it into the typed `Currency`, which normalizes to `IDR`, and the
/// 0-exponent price lands unscaled. A product priced in a currency
/// other than the store default is likewise legitimate catalog data,
/// not a mismatch: there is no sale here to be unlike.
#[test]
fn product_created_lowercase_currency_normalizes_and_minor_units_land_unscaled() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let idr = OfflineQueueItem::new(
        "product.created",
        r#"{"sku":"KOPI-1","name":"Kopi","price_minor":15000,"currency":"idr","initial_stock":3}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &idr).unwrap());
    let (price, currency): (i64, String) = store
        .conn()
        .query_row(
            "SELECT price_minor, currency FROM products WHERE sku = 'KOPI-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(price, 15000, "IDR minor units land unscaled (0 exponent)");
    assert_eq!(currency, "IDR", "the stored code is canonical");

    let eur = OfflineQueueItem::new(
        "product.created",
        r#"{"sku":"TEH-1","name":"Tea","price_minor":100,"currency":"EUR","initial_stock":0}"#,
    );
    assert!(
        queue.apply_remote_atomic(&store, &eur).unwrap(),
        "a foreign-currency product is catalog data, not a mismatch"
    );
}

// ── Push-side enqueue audit (2026-12-25) ──────────────────────────

/// A garbage item accepted into the push queue is not harmless: it
/// rides to the server, is rejected there, and lands in push-side
/// `failed`, which has no requeue path — a terminal row for an effect
/// that never happened, discovered only at sync time. The enqueue
/// door must refuse what no applier could ever consume: an empty or
/// whitespace-padded action (the dispatcher matches verbatim, so
/// `" complete_sale "` is an unknown action), and a payload that is
/// not a JSON object (every producer and every pull arm speaks
/// object payloads; a scalar/array/garbage payload is drift).
/// Refusal must queue NOTHING, on both doors.
#[test]
fn enqueue_refuses_garbage_action_and_payload_and_queues_nothing() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    for action in [
        "",
        "   ",
        " complete_sale",
        "complete_sale ",
        "complete sale",
        "!!!",
    ] {
        let err = queue.enqueue(&store, action, "{}").unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "action",
                    ..
                }
            ),
            "action {action:?} must refuse as Validation on action, got {err:?}"
        );
        let err = queue.enqueue_dedup(&store, action, "{}").unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "action",
                    ..
                }
            ),
            "dedup action {action:?} must refuse as Validation on action, got {err:?}"
        );
    }
    for payload in [
        "", "   ", "not json", "{", "[]", "[1,2]", "42", "\"sale\"", "null", "true",
    ] {
        let err = queue.enqueue(&store, "complete_sale", payload).unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "payload",
                    ..
                }
            ),
            "payload {payload:?} must refuse as Validation on payload, got {err:?}"
        );
        let err = queue
            .enqueue_dedup(&store, "complete_sale", payload)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "payload",
                    ..
                }
            ),
            "dedup payload {payload:?} must refuse as Validation on payload, got {err:?}"
        );
    }
    assert_eq!(
        queue.pending_count(&store).unwrap(),
        0,
        "a refused enqueue must queue nothing"
    );
    assert!(queue.list_all(&store).unwrap().is_empty());
}

/// Dedup keyed on payload BYTES misses the same effect re-serialised:
/// key order, whitespace and unicode escapes are not identity. A
/// retry that rebuilds the payload (another terminal, a JSON
/// round-trip) must still dedup, or the same sale pushes twice and
/// only the server's effect ledger saves the stock.
#[test]
fn enqueue_dedup_matches_semantically_identical_payloads() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let first = queue
        .enqueue_dedup(
            &store,
            "complete_sale",
            r#"{"sale_id":"s-1","total_minor":100,"line_items":[{"sku":"COFFEE","qty":2}]}"#,
        )
        .unwrap();
    assert!(first.is_some());

    for variant in [
        // key order + whitespace
        r#"{ "total_minor" : 100, "line_items" : [ { "qty" : 2, "sku" : "COFFEE" } ], "sale_id" : "s-1" }"#,
        // unicode escape spelling of the same string
        r#"{"sale_id":"s-1","total_minor":100,"line_items":[{"sku":"COFF\u0045E","qty":2}]}"#,
    ] {
        let again = queue
            .enqueue_dedup(&store, "complete_sale", variant)
            .unwrap();
        assert!(
            again.is_none(),
            "semantically identical payload must dedup: {variant}"
        );
    }
    assert_eq!(queue.pending_count(&store).unwrap(), 1);

    // A genuinely different effect still enqueues: array order is
    // meaning, and a different total is a different sale.
    let different = queue
        .enqueue_dedup(
            &store,
            "complete_sale",
            r#"{"sale_id":"s-1","total_minor":101,"line_items":[{"sku":"COFFEE","qty":2}]}"#,
        )
        .unwrap();
    assert!(
        different.is_some(),
        "a different payload is not a duplicate"
    );
    assert_eq!(queue.pending_count(&store).unwrap(), 2);
}

/// Dead-letter semantics, push side: `mark_failed` is the terminal
/// transition for a rejected push, but a stale outcome applier must
/// not flip a row that already SYNCED into `failed` — the server
/// holds that item, and a `failed` row has no requeue path, so the
/// flip strands a landed mutation behind a failure marker. The
/// sibling transitions (`mark_synced`, `mark_resolved`) are already
/// compare-and-set on `pending`; this is the same guard. Re-marking
/// a `failed` row still increments (the retry-budget pin above).
#[test]
fn mark_failed_never_flips_a_synced_row() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let item = queue.enqueue(&store, "complete_sale", "{}").unwrap();
    queue.mark_synced(&store, &item.id).unwrap();

    queue
        .mark_failed(&store, &item.id, "stale rejection")
        .unwrap();

    let all = queue.list_all(&store).unwrap();
    assert_eq!(
        all[0].status,
        OfflineQueueStatus::Synced,
        "a synced row must stay synced under a stale mark_failed"
    );
    assert_eq!(all[0].retry_count, 0, "no failure may be recorded");
    assert!(all[0].last_error.is_none());
    assert!(all[0].synced_at.is_some());
}

/// Pin: a `failed` (dead-lettered) row does not block re-enqueue of
/// the same effect through the dedup door — that fresh pending row
/// IS the push-side recovery path, since `failed` rows themselves
/// are never re-pushed. The failed row stays as the audit record.
#[test]
fn enqueue_dedup_after_failure_requeues_as_a_fresh_pending_row() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let payload = r#"{"sale_id":"s-failed"}"#;

    let first = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap()
        .unwrap();
    queue.mark_failed(&store, &first.id, "rejected").unwrap();
    assert_eq!(queue.pending_count(&store).unwrap(), 0);

    let second = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap();
    assert!(
        second.is_some(),
        "a dead-lettered effect must be re-enqueueable, not deduped away"
    );
    assert_ne!(second.unwrap().id, first.id, "recovery is a fresh row");
    assert_eq!(queue.pending_count(&store).unwrap(), 1);
    let summary = queue.status_summary(&store).unwrap();
    assert_eq!(summary.failed_count, 1, "the failed row remains the record");
}

/// Pin: enqueue order is push order for the pending list — a rapid
/// burst (same-millisecond `created_at` ties are the common case)
/// lists in the order it was enqueued, so a causal chain
/// (create → adjust → sale) cannot be reordered by the listing.
#[test]
fn list_pending_preserves_enqueue_sequence_in_a_rapid_burst() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let mut ids = Vec::new();
    for n in 0..20 {
        let item = queue
            .enqueue(&store, "stock.adjusted", &format!(r#"{{"seq":{n}}}"#))
            .unwrap();
        ids.push(item.id);
    }
    let pending = queue.list_pending(&store).unwrap();
    let listed: Vec<String> = pending.into_iter().map(|i| i.id).collect();
    assert_eq!(listed, ids, "pending list must preserve enqueue sequence");
}
/// Tenant stamping: the plain doors stamp `default`, the tenant
/// doors stamp the caller's tenant, an empty/whitespace tenant
/// refuses (a row under tenant `""` is listed by no tenant push and
/// strands silently), and dedup must not cross tenants — a pending
/// store-a row must never suppress the same effect for store-b or
/// for `default`.
#[test]
fn enqueue_tenant_stamping_and_dedup_never_crosses_tenants() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let payload = r#"{"sale_id":"s-tenant"}"#;

    let a = queue
        .enqueue_dedup_for_tenant(&store, "complete_sale", payload, "store-a")
        .unwrap()
        .expect("first store-a enqueue lands");
    assert_eq!(
        a.tenant_id, "store-a",
        "the row carries the caller's tenant"
    );

    let b = queue
        .enqueue_dedup_for_tenant(&store, "complete_sale", payload, "store-b")
        .unwrap();
    assert!(
        b.is_some(),
        "store-a's pending row must not suppress store-b's same effect"
    );

    let d = queue
        .enqueue_dedup(&store, "complete_sale", payload)
        .unwrap();
    assert!(
        d.is_some(),
        "a tenant row must not suppress the default tenant's same effect"
    );
    assert_eq!(d.unwrap().tenant_id, "default");

    let a_again = queue
        .enqueue_dedup_for_tenant(&store, "complete_sale", payload, "store-a")
        .unwrap();
    assert!(a_again.is_none(), "same tenant + same effect still dedups");
    assert_eq!(queue.pending_count(&store).unwrap(), 3);

    for tenant in ["", "   ", " store-a", "store-a "] {
        let err = queue
            .enqueue_for_tenant(&store, "complete_sale", payload, tenant)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "tenant_id",
                    ..
                }
            ),
            "tenant {tenant:?} must refuse as Validation on tenant_id, got {err:?}"
        );
        let err = queue
            .enqueue_dedup_for_tenant(&store, "complete_sale", payload, tenant)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "tenant_id",
                    ..
                }
            ),
            "dedup tenant {tenant:?} must refuse, got {err:?}"
        );
    }
    assert_eq!(
        queue.pending_count(&store).unwrap(),
        3,
        "a refused tenant enqueue must queue nothing"
    );
}

/// Settings-value audit: money-typed keys must not land garbage from a
/// peer. `currency.default` readers re-parse the stored string, so a
/// planted `rp`/empty code re-denominates the store into a code nothing
/// round-trips; the local store-settings door already parses and
/// canonicalises, the sync door stored verbatim. Both dispatchers.
#[test]
fn remote_settings_refuse_garbage_currency_and_canonicalise_spelling() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    Settings::set(store.conn(), "currency.default", "IDR").unwrap();

    for (n, key, value) in [
        ("a", "currency.default", "rp"),
        ("b", "currency.default", ""),
        ("c", "store.default_currency", "US"),
        ("d", "rate_sync.base_currency", "dollar"),
    ] {
        let err = queue
            .apply_remote_atomic(&store, &remote_settings_kv(&format!("cur-{n}"), key, value))
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field: "value", .. }),
            "{key}={value:?} must refuse as Validation on value, got {err:?}"
        );
        let err = queue
            .apply_remote(
                &store,
                &remote_settings_kv(&format!("cur-l-{n}"), key, value),
            )
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field: "value", .. }),
            "legacy {key}={value:?} must refuse, got {err:?}"
        );
    }
    assert_eq!(
        Settings::get(store.conn(), "currency.default")
            .unwrap()
            .as_deref(),
        Some("IDR"),
        "a refused currency must keep the local value"
    );

    queue
        .apply_remote_atomic(
            &store,
            &remote_settings_kv("cur-ok", "currency.default", " usd "),
        )
        .unwrap();
    assert_eq!(
        Settings::get(store.conn(), "currency.default")
            .unwrap()
            .as_deref(),
        Some("USD"),
        "a spelling variant lands canonicalised, never verbatim"
    );
}

/// `credit.max_limit` negative reads as NO ceiling at checkout
/// (`> 0` gate), so a peer planting -1 silently unlimits store credit;
/// garbage makes the getter error and blocks credit checkout. The
/// typed producer emits a non-negative integer string.
#[test]
fn remote_settings_refuse_negative_or_garbage_credit_limit() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    Settings::set(store.conn(), "credit.max_limit", "5000").unwrap();

    for (n, value) in [("a", "-1"), ("b", "5,000"), ("c", ""), ("d", "unlimited")] {
        for legacy in [false, true] {
            let item = remote_settings_kv(&format!("cred-{n}-{legacy}"), "credit.max_limit", value);
            // credit.* is a peer-named hazard family: refused at the
            // policy gate and consumed, whatever the value shape.
            if legacy {
                queue.apply_remote(&store, &item).unwrap();
            } else {
                queue.apply_remote_atomic(&store, &item).unwrap();
            }
        }
    }
    assert_eq!(
        Settings::get(store.conn(), "credit.max_limit")
            .unwrap()
            .as_deref(),
        Some("5000")
    );
    // Wave 1 hazard families: credit.* is peer-refused outright, so
    // even a well-formed peer ceiling no longer lands (canonicalisation
    // of padded integers remains a local-door behaviour).
    queue
        .apply_remote_atomic(
            &store,
            &remote_settings_kv("cred-ok", "credit.max_limit", " 7500 "),
        )
        .unwrap();
    assert_eq!(
        Settings::get(store.conn(), "credit.max_limit")
            .unwrap()
            .as_deref(),
        Some("5000"),
        "a peer-named credit ceiling is refused, well-formed or not"
    );
}

/// `tax.rounding_mode` has a validating local setter (half_up/truncate
/// only); a peer value outside the enum silently fell back at read
/// time, changing tax rounding store-wide with no trace.
#[test]
fn remote_settings_refuse_unknown_tax_rounding_mode() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    Settings::set(store.conn(), "tax.rounding_mode", "half_up").unwrap();

    for legacy in [false, true] {
        let item = remote_settings_kv(&format!("tax-{legacy}"), "tax.rounding_mode", "bankers");
        let err = if legacy {
            queue.apply_remote(&store, &item).unwrap_err()
        } else {
            queue.apply_remote_atomic(&store, &item).unwrap_err()
        };
        assert!(
            matches!(err, CoreError::Validation { field: "value", .. }),
            "unknown rounding mode legacy={legacy} must refuse, got {err:?}"
        );
    }
    assert_eq!(
        Settings::get(store.conn(), "tax.rounding_mode")
            .unwrap()
            .as_deref(),
        Some("half_up")
    );
    queue
        .apply_remote_atomic(
            &store,
            &remote_settings_kv("tax-ok", "tax.rounding_mode", "truncate"),
        )
        .unwrap();
    assert_eq!(
        Settings::get(store.conn(), "tax.rounding_mode")
            .unwrap()
            .as_deref(),
        Some("truncate")
    );
}

/// A whitespace-padded key writes a distinct row no reader ever reads,
/// receipted as applied with a change event; an empty terminal_id
/// stamps the delta ledger with no origin. Producers emit exact keys
/// and a real terminal. Unknown keys stay admitted: the namespace is
/// deliberately open (exclusion policy), pinned here so value
/// validation does not quietly become an allow-list.
#[test]
fn remote_settings_refuse_padded_key_and_empty_terminal_unknown_key_lands() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let err = queue
        .apply_remote_atomic(
            &store,
            &remote_settings_kv("pad-1", " store.name", "Planted"),
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field: "key", .. }),
        "padded key must refuse as Validation on key, got {err:?}"
    );
    assert_eq!(Settings::get(store.conn(), " store.name").unwrap(), None);

    let payload = serde_json::json!({
        "key": "store.name",
        "value": "Planted",
        "terminal_id": "  ",
    });
    let mut item = OfflineQueueItem::new("settings.update", payload.to_string());
    item.id = "term-1".into();
    let err = queue.apply_remote_atomic(&store, &item).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "terminal_id",
                ..
            }
        ),
        "empty terminal_id must refuse, got {err:?}"
    );

    queue
        .apply_remote_atomic(
            &store,
            &remote_settings_kv("unk-1", "future.feature_flag", "on"),
        )
        .unwrap();
    assert_eq!(
        Settings::get(store.conn(), "future.feature_flag")
            .unwrap()
            .as_deref(),
        Some("on"),
        "unknown keys remain admitted under the open-namespace policy"
    );
}

// ── Conflict matrix: same identity, different content ──────────
//
// A redelivery carrying the SAME identity (movement id, refund id,
// payment id/key) but DIFFERENT content (delta, total, amount) used
// to keep-first silently: the effect-receipt skip ran before any
// comparison, and the arm probes (`refund_already_applied`,
// `payment_already_applied`, stock insert ON CONFLICT DO NOTHING)
// treated existence as identity. The originator mints each identity
// once, so differing content under one identity is divergence, not a
// replay: it must Conflict (permanent, dead-lettered) with the first
// row standing. Identical redelivery stays a benign skip. Where no
// domain row exists to compare (absent-sale refund/payment), the
// receipt is all there is — that hazard is pinned below, named for
// the payload-hash follow-up (Phase 0 G1 5A territory, not landed).

fn stock_movement_item(id: &str, delta: i64) -> OfflineQueueItem {
    OfflineQueueItem::new(
        "stock.movement",
        format!(
            r#"{{"id":"{id}","item_id":"prod-coffee","delta":{delta},"reason":null,"source_terminal_id":null,"source_user_id":null,"store_id":"store-b","created_at":"2026-01-15T00:00:00Z"}}"#
        ),
    )
}

#[test]
fn stock_movement_same_id_different_delta_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    assert!(
        queue
            .apply_remote_atomic(&store, &stock_movement_item("sm-conflict-1", 5))
            .unwrap()
    );
    // Identical redelivery under a fresh item id: benign skip.
    assert!(
        !queue
            .apply_remote_atomic(&store, &stock_movement_item("sm-conflict-1", 5))
            .unwrap()
    );
    // Same movement id, different delta: divergence, not a replay.
    let differing = stock_movement_item("sm-conflict-1", 7);
    let err = queue
        .apply_remote_atomic(&store, &differing)
        .expect_err("same movement id with a different delta must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered(&differing.id)
            .unwrap()
    );
    let (rows, delta): (i64, i64) = store
        .conn()
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(delta), 0) FROM stock_movements \
             WHERE id = 'sm-conflict-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((rows, delta), (1, 5), "the first movement stands");

    // Legacy parity: ON CONFLICT DO NOTHING must not keep-first either.
    let err = queue
        .apply_remote(&store, &stock_movement_item("sm-conflict-1", 9))
        .expect_err("legacy same-id different-delta must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
}

/// The delta cell above is pinned; the item/store cells of the same
/// probe were not. Same movement id and delta but a different item
/// (stock credited to the wrong product) or a different store is
/// the same divergence: Conflict before the receipt skip, first
/// ledger row stands, identical redelivery stays a benign skip.
/// The payload carries no location, so item/store/delta are the
/// whole comparable content.
#[test]
fn stock_movement_same_id_different_item_or_store_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let movement = |item_id: &str, store_id: &str| {
        OfflineQueueItem::new(
            "stock.movement",
            format!(
                r#"{{"id":"sm-item-store-1","item_id":"{item_id}","delta":5,"reason":null,"source_terminal_id":null,"source_user_id":null,"store_id":"{store_id}","created_at":"2026-01-15T00:00:00Z"}}"#
            ),
        )
    };

    assert!(
        queue
            .apply_remote_atomic(&store, &movement("prod-coffee", "store-b"))
            .unwrap()
    );
    assert!(
        !queue
            .apply_remote_atomic(&store, &movement("prod-coffee", "store-b"))
            .unwrap(),
        "identical redelivery stays a benign skip"
    );

    let differing_item = movement("prod-bagel", "store-b");
    let err = queue
        .apply_remote_atomic(&store, &differing_item)
        .expect_err("same movement id with a different item must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered(&differing_item.id)
            .unwrap()
    );

    // Legacy parity on the store cell.
    let err = queue
        .apply_remote(&store, &movement("prod-coffee", "store-c"))
        .expect_err("legacy same-id different-store must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );

    let (rows, item_id, store_id): (i64, String, String) = store
        .conn()
        .query_row(
            "SELECT COUNT(*), MIN(item_id), MIN(store_id) FROM stock_movements \
             WHERE id = 'sm-item-store-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(rows, 1, "the first movement stands");
    assert_eq!(item_id, "prod-coffee");
    assert_eq!(store_id, "store-b");
}

#[test]
fn refund_same_id_different_total_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-refund-conflict", 1);
    deduct_one_coffee(&store);
    let queue = SyncQueue::new();

    let first = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-conflict-1", "sale-refund-conflict"),
    );
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);

    // Identical redelivery: benign skip, no second credit.
    let replay = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-conflict-1", "sale-refund-conflict"),
    );
    assert!(!queue.apply_remote_atomic(&store, &replay).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);

    // Same refund id, different total: divergence.
    let differing = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-conflict-1", "sale-refund-conflict", 500),
    );
    let err = queue
        .apply_remote_atomic(&store, &differing)
        .expect_err("same refund id with a different total must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered(&differing.id)
            .unwrap()
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50, "no second credit");
    let total: i64 = store
        .conn()
        .query_row(
            "SELECT total_minor FROM refunds WHERE id = 'refund-conflict-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(total, 1000, "the first refund stands");

    // Legacy parity.
    let err = queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new(
                "refund_sale",
                refund_payload_with_total("refund-conflict-1", "sale-refund-conflict", 500),
            ),
        )
        .expect_err("legacy same-id different-total must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
}

/// Same refund id and header total, DIFFERENT lines: the header probe
/// compared only sale/total/currency, so a redelivery whose lines
/// credit a different SKU (or claim different line money) was
/// suppressed as a benign replay even though the stored
/// `refund_lines` rows exist to compare against — no payload hash
/// needed for this cell. Aggregation, not row equality (the
/// complete_sale precedent): reordered or re-split lines aggregating
/// to the same sale-line/SKU quantity and line money are the same
/// refund; anything else under the minted id is divergence.
#[test]
fn refund_same_id_different_lines_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-refund-lines", 2);
    deduct_one_coffee(&store);
    deduct_one_coffee(&store);
    let queue = SyncQueue::new();
    let refund_with_lines = |lines: &str| {
        OfflineQueueItem::new(
            "refund_sale",
            format!(
                r#"{{"id":"refund-lines-1","sale_id":"sale-refund-lines","total_minor":1000,"currency":"USD","reason":"damaged","note":"","processed_by":"user-1","created_at":"2026-01-02T00:00:00.000Z","lines":{lines}}}"#
            ),
        )
    };
    let line = |id: &str, sku: &str, qty: i64, line_minor: i64| {
        format!(
            r#"{{"id":"{id}","sale_line_id":"sl-1","sku":"{sku}","qty":{qty},"unit_minor":350,"line_minor":{line_minor},"currency":"USD","created_at":"2026-01-02T00:00:00.000Z"}}"#
        )
    };

    let first = refund_with_lines(&format!(
        "[{},{}]",
        line("rl-1", "COFFEE", 1, 350),
        line("rl-2", "COFFEE", 1, 350)
    ));
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);

    // Re-split (merged) redelivery aggregating to the same quantity
    // and line money: benign skip, no second credit.
    let merged = refund_with_lines(&format!("[{}]", line("rl-merged", "COFFEE", 2, 700)));
    assert!(!queue.apply_remote_atomic(&store, &merged).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);

    // Same id, same header, lines crediting a different SKU:
    // divergence, not a replay.
    let differing = refund_with_lines(&format!("[{}]", line("rl-1", "BAGEL", 2, 700)));
    let err = queue
        .apply_remote_atomic(&store, &differing)
        .expect_err("same refund id with different lines must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered(&differing.id)
            .unwrap()
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50, "no second credit");
    assert_eq!(inventory_qty(&store, "BAGEL"), 30, "no foreign credit");
    let (rows, qty): (i64, i64) = store
        .conn()
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(qty), 0) FROM refund_lines \
             WHERE refund_id = 'refund-lines-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((rows, qty), (2, 2), "the first refund lines stand");

    // Legacy parity: same lines, different claimed line money.
    let err = queue
        .apply_remote(
            &store,
            &refund_with_lines(&format!("[{}]", line("rl-1", "COFFEE", 2, 701))),
        )
        .expect_err("legacy same-id different line money must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
}

#[test]
fn payment_same_id_or_key_different_amount_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-pay-conflict", "completed");
    let tender = |id: &str, amount: i64, key: Option<&str>| {
        let key_json = match key {
            Some(k) => format!(r#","idempotency_key":"{k}""#),
            None => String::default(),
        };
        OfflineQueueItem::new(
            "payment.recorded",
            format!(
                r#"{{"id":"{id}","sale_id":"sale-pay-conflict","method":"CARD","amount_minor":{amount},"currency":"USD","created_at":"2026-01-01T00:00:00Z"{key_json}}}"#
            ),
        )
    };

    assert!(
        queue
            .apply_remote_atomic(&store, &tender("pay-conflict-1", 1000, Some("idem-c1")))
            .unwrap()
    );
    // Same key, same amount, different row id: the stronger identity
    // still recognises the same tender (existing contract).
    assert!(
        queue
            .apply_remote_atomic(&store, &tender("pay-conflict-2", 1000, Some("idem-c1")))
            .unwrap()
    );
    assert_eq!(payments_row_count(&store), 1);

    // Same key, different amount: divergence.
    let differing_key = tender("pay-conflict-3", 900, Some("idem-c1"));
    let err = queue
        .apply_remote_atomic(&store, &differing_key)
        .expect_err("same idempotency key with a different amount must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered(&differing_key.id)
            .unwrap()
    );

    // Same payment id (no key), different amount: divergence. The
    // effect receipt (`payment:pay-conflict-1`) must not suppress the
    // comparison.
    let differing_id = tender("pay-conflict-1", 900, None);
    let err = queue
        .apply_remote_atomic(&store, &differing_id)
        .expect_err("same payment id with a different amount must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert_eq!(payments_row_count(&store), 1, "the first tender stands");

    // Legacy parity.
    let err = queue
        .apply_remote(&store, &tender("pay-conflict-1", 900, None))
        .expect_err("legacy same-id different-amount must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
}

/// Same payment id and amount, divergent gateway state: the probe
/// compared only sale/method/amount/currency/key, so a redelivery
/// claiming the tender FAILED (or naming a different gateway
/// transaction) under the minted id was receipt-suppressed while
/// this terminal kept reading the first row as settled money.
/// Gateway fields compare only when both sides carry them: the
/// producer sends the split's raw status (possibly absent) while a
/// locally minted row stores the derived effective status, and
/// legacy payloads omit the gateway fields entirely -- absent on
/// either side is not divergence, present-and-different is.
#[test]
fn payment_same_id_divergent_gateway_state_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-pay-gateway", "completed");
    let tender = |gateway: &str| {
        OfflineQueueItem::new(
            "payment.recorded",
            format!(
                r#"{{"id":"pay-gateway-1","sale_id":"sale-pay-gateway","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z"{gateway}}}"#
            ),
        )
    };
    let settled = tender(r#","gateway_reference":"gw-ref-1","gateway_status":"settled""#);
    assert!(queue.apply_remote_atomic(&store, &settled).unwrap());

    // Identical redelivery (status case variant: the arm stores it
    // lowercased): benign skip.
    let replay = tender(r#","gateway_reference":"gw-ref-1","gateway_status":"SETTLED""#);
    assert!(!queue.apply_remote_atomic(&store, &replay).unwrap());

    // Legacy shape with no gateway fields: absent is not divergence.
    assert!(!queue.apply_remote_atomic(&store, &tender("")).unwrap());
    assert_eq!(payments_row_count(&store), 1);

    // Same id, tender now claimed failed: divergence, not a replay.
    let failed = tender(r#","gateway_reference":"gw-ref-1","gateway_status":"failed""#);
    let err = queue
        .apply_remote_atomic(&store, &failed)
        .expect_err("same payment id with a divergent gateway status must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert!(store.is_remote_failure_dead_lettered(&failed.id).unwrap());

    // Legacy parity: same id and status, different gateway reference.
    let err = queue
        .apply_remote(
            &store,
            &tender(r#","gateway_reference":"gw-ref-2","gateway_status":"settled""#),
        )
        .expect_err("legacy same-id different gateway reference must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );

    let (reference, status): (Option<String>, Option<String>) = store
        .conn()
        .query_row(
            "SELECT gateway_reference, gateway_status FROM payments \
             WHERE id = 'pay-gateway-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        reference.as_deref(),
        Some("gw-ref-1"),
        "first tender stands"
    );
    assert_eq!(status.as_deref(), Some("settled"), "first tender stands");
}

/// HAZARD PIN (payload-hash follow-up): an absent-sale refund writes
/// no `refunds` row (FK), so a same-id redelivery with a different
/// total has no domain row to compare against — the effect receipt
/// suppresses it silently and the first total's stock credit stands.
/// Closing this needs the payload hash recorded with the receipt
/// (Phase 0 G1 5A / absent-sale payload-hash territory, not landed);
/// do not delete this test, flip it to Conflict when that lands.
#[test]
fn absent_sale_refund_same_id_different_total_is_silently_suppressed_hazard() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let first = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-absent-hazard", "sale-not-here"),
    );
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 51);

    let differing = OfflineQueueItem::new(
        "refund_sale",
        refund_payload_with_total("refund-absent-hazard", "sale-not-here", 500),
    );
    assert!(
        !queue.apply_remote_atomic(&store, &differing).unwrap(),
        "HAZARD: differing absent-sale refund is suppressed by the receipt"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 51, "first credit stands");
    assert_eq!(refunds_row_count(&store, "refund-absent-hazard"), 0);
}

/// HAZARD PIN (payload-hash follow-up): an absent-sale payment writes
/// no `payments` row, so a same-id redelivery with a different amount
/// is suppressed by the effect receipt with nothing to compare.
/// Flip to Conflict when the payload hash lands with the receipt.
#[test]
fn absent_sale_payment_same_id_different_amount_is_silently_suppressed_hazard() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let tender = |amount: i64| {
        OfflineQueueItem::new(
            "payment.recorded",
            format!(
                r#"{{"id":"pay-absent-hazard","sale_id":"sale-not-here","method":"CASH","amount_minor":{amount},"currency":"USD","created_at":"2026-01-01T00:00:00Z"}}"#
            ),
        )
    };

    assert!(queue.apply_remote_atomic(&store, &tender(1000)).unwrap());
    assert!(
        !queue.apply_remote_atomic(&store, &tender(900)).unwrap(),
        "HAZARD: differing absent-sale payment is suppressed by the receipt"
    );
    assert_eq!(payments_row_count(&store), 0);
}

/// Receipt-path completion of the finalize/void cells: a finalize or
/// void consumed while the sale was absent writes an effect receipt;
/// if the sale then lands in a conflicting status, a redelivery must
/// Conflict instead of being suppressed by that receipt.
#[test]
fn receipt_suppressed_finalize_and_void_conflict_when_sale_lands_conflicting() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let finalize = OfflineQueueItem::new("finalize_sale", r#"{"sale_id":"sale-receipt-finalize"}"#);
    assert!(queue.apply_remote_atomic(&store, &finalize).unwrap());
    seed_sale_row(&store, "sale-receipt-finalize", "voided");
    let redelivery =
        OfflineQueueItem::new("finalize_sale", r#"{"sale_id":"sale-receipt-finalize"}"#);
    let err = queue
        .apply_remote_atomic(&store, &redelivery)
        .expect_err("receipt must not suppress a finalize of a voided sale");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );

    let void = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-receipt-void"}"#);
    assert!(queue.apply_remote_atomic(&store, &void).unwrap());
    seed_sale_row(&store, "sale-receipt-void", "completed");
    let redelivery = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-receipt-void"}"#);
    let err = queue
        .apply_remote_atomic(&store, &redelivery)
        .expect_err("receipt must not suppress a void of a completed sale");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
}

/// The owed twin: a finalize/void consumed while absent, whose sale
/// then lands in the status the effect applies FROM, must still land
/// on redelivery — the receipt recorded a consumption, not the
/// effect, and status alone proves the effect is still owed.
#[test]
fn receipt_consumed_finalize_and_void_still_land_when_sale_arrives_applicable() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let finalize = OfflineQueueItem::new("finalize_sale", r#"{"sale_id":"sale-owed-finalize"}"#);
    assert!(queue.apply_remote_atomic(&store, &finalize).unwrap());
    seed_sale_row(&store, "sale-owed-finalize", "pending");
    let redelivery = OfflineQueueItem::new("finalize_sale", r#"{"sale_id":"sale-owed-finalize"}"#);
    assert!(
        queue.apply_remote_atomic(&store, &redelivery).unwrap(),
        "the owed finalize must apply despite the absent-consume receipt"
    );
    assert_eq!(sale_status(&store, "sale-owed-finalize"), "completed");

    let void = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-owed-void"}"#);
    assert!(queue.apply_remote_atomic(&store, &void).unwrap());
    seed_sale_row(&store, "sale-owed-void", "active");
    let redelivery = OfflineQueueItem::new("void_sale", r#"{"sale_id":"sale-owed-void"}"#);
    assert!(
        queue.apply_remote_atomic(&store, &redelivery).unwrap(),
        "the owed void must apply despite the absent-consume receipt"
    );
    assert_eq!(sale_status(&store, "sale-owed-void"), "voided");
}

// ── Conflict matrix: complete_sale same sale, different lines ──
//
// The effect key (`sale:<id>:deduct`) suppressed a redelivery
// carrying different lines with no comparison (~partial cell). The
// producer mints line_items from the sale's own lines
// (`enqueue_sale_outbox_in_tx`), so where this terminal holds those
// lines, a differing payload is divergence: Conflict, first
// deduction stands. Where it holds no lines (absent sale, or a
// header-only row), there is nothing to compare — hazard-pinned
// below for the payload-hash follow-up.

fn seed_sale_with_coffee_line(store: &Store<'_>, sale_id: &str, qty: i64) {
    seed_sale_row(store, sale_id, "completed");
    store
        .conn()
        .execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, \
                                     line_position, tax_minor, store_id) \
             VALUES (?1, ?2, 'COFFEE', ?3, 350, 700, 'USD', 1, 0, NULL)",
            rusqlite::params![format!("sl-{sale_id}"), sale_id, qty],
        )
        .unwrap();
}

fn complete_sale_item(sale_id: &str, line_items: &str) -> OfflineQueueItem {
    OfflineQueueItem::new(
        "complete_sale",
        format!(r#"{{"sale_id":"{sale_id}","line_items":{line_items}}}"#),
    )
}

#[test]
fn complete_sale_same_sale_different_lines_is_a_conflict() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_sale_with_coffee_line(&store, "sale-lines-conflict", 2);
    let queue = SyncQueue::new();

    // Split lines aggregating to the stored line are the same sale.
    let first = complete_sale_item(
        "sale-lines-conflict",
        r#"[{"sku":"COFFEE","qty":1},{"sku":"COFFEE","qty":1}]"#,
    );
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);

    // Identical redelivery: benign receipt skip.
    let replay = complete_sale_item("sale-lines-conflict", r#"[{"sku":"COFFEE","qty":2}]"#);
    assert!(!queue.apply_remote_atomic(&store, &replay).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);

    // Same sale, different lines: the receipt must not suppress the
    // comparison.
    let differing = complete_sale_item("sale-lines-conflict", r#"[{"sku":"COFFEE","qty":3}]"#);
    let err = queue
        .apply_remote_atomic(&store, &differing)
        .expect_err("same sale with different lines must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered(&differing.id)
            .unwrap()
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        48,
        "first deduction stands"
    );

    // Legacy parity.
    let err = queue
        .apply_remote(
            &store,
            &complete_sale_item("sale-lines-conflict", r#"[{"sku":"BAGEL","qty":1}]"#),
        )
        .expect_err("legacy same-sale different-lines must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert_eq!(
        inventory_qty(&store, "BAGEL"),
        30,
        "no deduction on conflict"
    );
}

#[test]
fn complete_sale_differing_from_local_lines_conflicts_before_deducting() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_sale_with_coffee_line(&store, "sale-lines-first", 2);
    let queue = SyncQueue::new();

    // No receipt yet: the local lines alone convict the payload.
    let differing = complete_sale_item("sale-lines-first", r#"[{"sku":"COFFEE","qty":5}]"#);
    let err = queue
        .apply_remote_atomic(&store, &differing)
        .expect_err("payload lines differing from the local sale must conflict");
    assert!(
        matches!(err, CoreError::Conflict { .. }),
        "expected Conflict, got {err:?}"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50, "nothing deducted");
}

/// HAZARD PIN (payload-hash follow-up): with no local sale lines —
/// absent sale here — a same-sale redelivery carrying different
/// lines is suppressed by the effect receipt with nothing to compare
/// against. Flip to Conflict when the payload hash lands with the
/// receipt. A header-only sale row (no lines) likewise cannot
/// convict a payload and applies as today.
#[test]
fn complete_sale_different_lines_without_local_lines_is_suppressed_hazard() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let first = complete_sale_item("sale-lines-absent", r#"[{"sku":"COFFEE","qty":2}]"#);
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);

    let differing = complete_sale_item("sale-lines-absent", r#"[{"sku":"COFFEE","qty":5}]"#);
    assert!(
        !queue.apply_remote_atomic(&store, &differing).unwrap(),
        "HAZARD: differing lines suppressed by the receipt, no local lines to compare"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        48,
        "first deduction stands"
    );

    seed_sale_row(&store, "sale-lines-header-only", "completed");
    let header_only = complete_sale_item("sale-lines-header-only", r#"[{"sku":"COFFEE","qty":1}]"#);
    assert!(
        queue.apply_remote_atomic(&store, &header_only).unwrap(),
        "a header-only sale cannot convict a payload; it applies as today"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 47);
}

/// HAZARD PIN (legacy-identity design decision needed): a
/// `complete_sale` minted before `sale_id` existed carries no sale
/// identity, so `remote_effect_key` names no effect and the receipt
/// is delivery-only. The same item redelivered is a benign skip,
/// but the same payload under a FRESH item id deducts a second
/// time — and nothing here can tell that apart from a second,
/// genuinely distinct legacy sale with identical lines, which is
/// why no content-hash key is invented in this arm: deduping on
/// content would swallow that distinct sale (silent stock
/// inflation), while refusing absent `sale_id` outright would
/// quarantine every pre-field payload still in flight. Both current
/// producers always send `sale_id`
/// (`Sale::complete_sale_sync_payload`), so the open decision is
/// when pre-field payloads are declared extinct and absent
/// `sale_id` becomes a permanent Validation refusal like the
/// present-but-empty shape already is. Flip this pin then; do not
/// delete it.
#[test]
fn legacy_complete_sale_without_sale_id_redelivery_double_deducts_hazard() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let payload = r#"{"line_items":[{"sku":"COFFEE","qty":2}]}"#;

    let first = OfflineQueueItem::new("complete_sale", payload.to_string());
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);

    // Same delivery redelivered: the item receipt dedupes it.
    assert!(
        !queue.apply_remote_atomic(&store, &first).unwrap(),
        "same item id must stay a benign receipt skip"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 48);

    // Same payload under a fresh item id: no sale identity means no
    // effect key, so the deduction lands again.
    let redelivery = OfflineQueueItem::new("complete_sale", payload.to_string());
    assert!(
        queue.apply_remote_atomic(&store, &redelivery).unwrap(),
        "HAZARD: absent sale_id names no effect, so a fresh-id redelivery re-applies"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        46,
        "HAZARD: legacy complete_sale without sale_id double-deducts on redelivery"
    );

    // Present-but-empty is NOT legacy: it already refuses on both
    // dispatchers and deducts nothing.
    let empty = OfflineQueueItem::new(
        "complete_sale",
        r#"{"sale_id":"","line_items":[{"sku":"COFFEE","qty":1}]}"#.to_string(),
    );
    let err = queue
        .apply_remote_atomic(&store, &empty)
        .expect_err("present-but-empty sale_id must refuse");
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "expected Validation, got {err:?}"
    );
    let empty_legacy = OfflineQueueItem::new(
        "complete_sale",
        r#"{"sale_id":"  ","line_items":[{"sku":"COFFEE","qty":1}]}"#.to_string(),
    );
    let err = queue
        .apply_remote(&store, &empty_legacy)
        .expect_err("legacy present-but-empty sale_id must refuse");
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "expected Validation, got {err:?}"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        46,
        "refusals deduct nothing"
    );
}

/// HAZARD PIN (tombstone design decision needed): `product.deleted`
/// is keyed `product:<sku>:delete` in the effect ledger, so a delete
/// lands ONCE EVER per sku on this terminal. Delete -> recreate ->
/// delete again: the second, legitimate delete is suppressed by the
/// first delete's receipt and the recreated product stays sellable.
/// The mirror hazard is already pinned
/// (`out_of_order_delete_and_update_before_create_pin_contract`:
/// delete-before-create resurrects, no tombstone distinguishes a
/// stale delete from a recreate).
///
/// Neither direction is fixable in this arm alone: the producer
/// emits `{"sku": …}` with no version (platform/startup
/// InventorySyncEnqueuer), there is no tombstone table, and simply
/// dropping the effect key would let a stale delete redelivery kill
/// a legitimate recreate. The decision needed (architecture lane):
/// versioned delete payload + tombstone/version comparison at
/// ingest — the conflict resolver already does version-LWW and a
/// versioned payload already applies on both arms
/// (`a_versioned_product_deleted_payload_applies_on_both_arms`).
/// Flip this pin when that lands; do not delete it.
#[test]
fn product_delete_recreate_delete_second_delete_is_suppressed_hazard() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let create = || {
        OfflineQueueItem::new(
            "product.created",
            r#"{"sku":"TEA","name":"Tea","price_minor":500,"currency":"USD","initial_stock":3}"#,
        )
    };
    let delete = || OfflineQueueItem::new("product.deleted", r#"{"sku":"TEA"}"#);

    assert!(queue.apply_remote_atomic(&store, &create()).unwrap());
    assert!(store.get_product("TEA").unwrap().is_some());
    assert!(queue.apply_remote_atomic(&store, &delete()).unwrap());
    assert!(store.get_product("TEA").unwrap().is_none());

    // Recreate under the same sku is suppressed too: the create
    // effect key (`product:TEA:create`) was claimed by the first
    // create, so a remote recreate never lands either.
    assert!(
        !queue.apply_remote_atomic(&store, &create()).unwrap(),
        "HAZARD: remote recreate suppressed by the first create's receipt"
    );
    assert!(store.get_product("TEA").unwrap().is_none());

    // The recreate therefore only exists if re-added locally, which
    // is the state a second remote delete then names.
    store
        .conn()
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) \
             VALUES ('prod-tea-2', 'TEA', 'Tea', 500, 'USD', \
                     '2026-01-02T00:00:00.000Z', '2026-01-02T00:00:00.000Z')",
            [],
        )
        .unwrap();
    assert!(store.get_product("TEA").unwrap().is_some());

    assert!(
        !queue.apply_remote_atomic(&store, &delete()).unwrap(),
        "HAZARD: second delete suppressed by the first delete's effect receipt"
    );
    assert!(
        store.get_product("TEA").unwrap().is_some(),
        "HAZARD: recreated product stays sellable; no tombstone/version distinguishes it"
    );
}

/// Legacy envelope atomicity: the deprecated dispatcher committed each
/// stock.adjusted delta in its OWN transaction, so an envelope whose
/// second delta refuses left the first delta landed — and because
/// adjust_stock is not idempotent, the retry after the refusal
/// re-applied the first delta a second time. One envelope is one item:
/// it lands whole or not at all, exactly as the atomic arm does.
#[test]
fn legacy_stock_adjusted_envelope_rolls_back_when_a_later_delta_refuses() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let base = inventory_qty(&store, "COFFEE");
    let movements_before: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |row| row.get(0))
        .unwrap();

    // First delta is valid, second names a product that has not landed:
    // the envelope refuses (deferred) as a whole.
    let merged = serde_json::json!({
        "local": {"sku": "COFFEE", "delta": 10},
        "remote": {"sku": "NOPE", "delta": 5},
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.adjusted", &merged);

    assert!(
        queue.apply_remote(&store, &remote).is_err(),
        "an envelope with a refusing delta must refuse"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        base,
        "the valid first delta must roll back with the envelope, not commit alone"
    );
    let movements_after: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        movements_after, movements_before,
        "no ledger row from a refused envelope may survive"
    );
}

/// Same atomicity for the legacy stock.movement envelope: rows inserted
/// by earlier deltas must not survive a later delta's refusal, or the
/// ledger carries half an item the queue believes never landed.
#[test]
fn legacy_stock_movement_envelope_rolls_back_when_a_later_delta_refuses() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let merged = serde_json::json!({
        "local": {
            "id": "sm-atomic-1", "item_id": "prod-coffee", "delta": 10,
            "reason": "merge-a", "source_terminal_id": null,
            "source_user_id": null, "store_id": "store-b",
            "created_at": "2026-01-15T00:00:00Z"
        },
        "remote": {
            "id": "", "item_id": "prod-bagel", "delta": -2,
            "reason": "merge-b", "source_terminal_id": null,
            "source_user_id": null, "store_id": "store-c",
            "created_at": "2026-01-15T00:00:01Z"
        },
        "merge_type": "crdt_delta"
    })
    .to_string();
    let remote = OfflineQueueItem::new("stock.movement", &merged);

    assert!(
        queue.apply_remote(&store, &remote).is_err(),
        "an envelope with an empty-identity delta must refuse"
    );
    let movements = store.list_stock_movements("prod-coffee", 10, 0).unwrap();
    assert!(
        !movements.iter().any(|m| m.id == "sm-atomic-1"),
        "the valid first movement must roll back with the envelope"
    );
}

/// Refund mid-arm rollback: the sale-present arm writes the refunds row,
/// its lines, and the receivable adjustment BEFORE crediting stock line
/// by line. A failure during the credit (here the second line names a
/// SKU this terminal does not have) must roll back every earlier write —
/// no refunds row, no lines, no stock credit, no receipt — so the same
/// refund id can land once the payload is corrected, instead of the
/// partial state suppressing or double-applying the retry.
#[test]
fn refund_mid_arm_failure_rolls_back_every_write_and_retry_lands() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    seed_refundable_sale(&store, "sale-midarm-1", 1);
    deduct_one_coffee(&store);
    assert_eq!(inventory_qty(&store, "COFFEE"), 49);
    let queue = SyncQueue::new();

    let line = |id: &str, sale_line: &str, sku: &str| {
        serde_json::json!({
            "id": id, "sale_line_id": sale_line, "sku": sku, "qty": 1,
            "unit_minor": 350, "line_minor": 350, "currency": "USD",
            "created_at": "2026-01-02T00:00:00.000Z"
        })
    };
    let payload = |total: i64, lines: serde_json::Value| {
        serde_json::json!({
            "id": "refund-midarm-1", "sale_id": "sale-midarm-1",
            "total_minor": total, "currency": "USD", "reason": "damaged",
            "note": "", "processed_by": "user-1",
            "created_at": "2026-01-02T00:00:00.000Z", "lines": lines
        })
        .to_string()
    };

    // First line credits COFFEE; second names an unknown SKU and refuses
    // mid-arm, after the refunds/refund_lines rows were written.
    let bad = OfflineQueueItem::new(
        "refund_sale",
        payload(
            700,
            serde_json::json!([line("rl-1", "sl-1", "COFFEE"), line("rl-2", "sl-2", "NOPE")]),
        ),
    );
    assert!(
        queue.apply_remote_atomic_full(&store, &bad).is_err(),
        "a refund line naming an unknown SKU must refuse"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        49,
        "the first line's stock credit must roll back with the arm"
    );
    assert_eq!(
        refunds_row_count(&store, "refund-midarm-1"),
        0,
        "no refunds row may survive a mid-arm failure"
    );
    let refund_lines: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM refund_lines WHERE refund_id = 'refund-midarm-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(refund_lines, 0, "no refund lines may survive either");
    let receipts: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE item_id = ?1",
            [&bad.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(receipts, 0, "a refused refund must not be receipted");

    // The corrected refund under the SAME id lands whole: the rollback
    // left nothing behind to suppress or double-apply it.
    let good = OfflineQueueItem::new(
        "refund_sale",
        payload(350, serde_json::json!([line("rl-1", "sl-1", "COFFEE")])),
    );
    assert!(
        queue
            .apply_remote_atomic_full(&store, &good)
            .expect("corrected refund must apply")
            .applied
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50, "credited exactly once");
    assert_eq!(refunds_row_count(&store, "refund-midarm-1"), 1);
}

/// A refused hazard key is warn-and-consume, never quarantine — the
/// value gate already honours that, but the origin-stamp gate did
/// not: `normalised_stamp` ran before the policy funnel, so a
/// `machine_id` item carrying a garbage or far-future `created_at`
/// dead-lettered instead of being consumed, holding the pull anchor
/// behind an item this build would never apply anyway. The stamp is
/// only load-bearing for a key the policy admits; for a refused key
/// it is never stored, so it must not be validated either. An
/// admitted key with the same garbage stamp still refuses.
#[test]
fn refused_settings_key_with_unusable_stamp_is_consumed_not_quarantined() {
    for (id, created_at) in [
        ("hazard-garbage-stamp", "not-a-timestamp"),
        ("hazard-future-stamp", "9999-12-31T23:59:59.999Z"),
    ] {
        let store_conn = migrations::fresh_db();
        let store = setup_store(&store_conn);
        let queue = SyncQueue::new();
        Settings::set(store.conn(), "machine_id", "own-machine").unwrap();
        let mut item = remote_settings_kv(id, "machine_id", "PLANTED");
        item.created_at = created_at.into();

        let outcome = queue
            .apply_remote_atomic_full(&store, &item)
            .unwrap_or_else(|e| {
                panic!("{created_at}: a refused key must be consumed, not refused: {e:?}")
            });
        assert!(
            outcome.settings_change.is_none(),
            "{created_at}: a refused key reports no change"
        );
        assert_eq!(
            Settings::get(store.conn(), "machine_id")
                .unwrap()
                .as_deref(),
            Some("own-machine"),
            "{created_at}: the hazard value must not land"
        );
        assert!(
            !store.is_remote_failure_dead_lettered(id).unwrap(),
            "{created_at}: a refused key must not quarantine"
        );
        let replay = queue.apply_remote_atomic_full(&store, &item).unwrap();
        assert!(!replay.applied, "{created_at}: the consume is receipted");
    }

    // The stamp gate still guards admitted keys: garbage refuses
    // permanently and quarantines, value untouched.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let mut item = remote_settings_kv("admitted-garbage-stamp", "store.name", "Nope");
    item.created_at = "not-a-timestamp".into();
    let err = queue
        .apply_remote_atomic_full(&store, &item)
        .expect_err("an admitted key with a garbage stamp must refuse");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "created_at"),
        "expected Validation on created_at, got {err:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered("admitted-garbage-stamp")
            .unwrap(),
        "the admitted garbage stamp quarantines on first failure"
    );
    assert_eq!(
        Settings::get(store.conn(), "store.name").unwrap(),
        None,
        "a refused stamp writes no value"
    );
}

/// G3.3 ordering across producer stamp shapes: an RFC 3339 stamp
/// with a numeric offset and the SQLite naive shape must compare by
/// the instant they name, not lexicographically as written. The
/// +07:00 winner is 2026-01-03T00:00Z; a naive 23:30 the previous
/// evening is stale and consumed without overwriting or reporting,
/// and a naive one second after the winner lands.
#[test]
fn settings_stamp_normalises_offset_and_naive_producer_shapes() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let mut winner = remote_settings_kv("stamp-winner", "store.name", "Winner");
    winner.created_at = "2026-01-03T07:00:00+07:00".into();
    let outcome = queue.apply_remote_atomic_full(&store, &winner).unwrap();
    assert_eq!(
        outcome.settings_change,
        Some(("store.name".to_string(), "term-remote".to_string())),
        "the offset-stamped write lands and reports"
    );

    let mut stale = remote_settings_kv("stamp-stale", "store.name", "Stale");
    stale.created_at = "2026-01-02 23:30:00.500".into();
    let outcome = queue.apply_remote_atomic_full(&store, &stale).unwrap();
    assert!(
        outcome.settings_change.is_none(),
        "a stale naive-stamped write reports no change"
    );
    assert_eq!(
        Settings::get(store.conn(), "store.name")
            .unwrap()
            .as_deref(),
        Some("Winner"),
        "the earlier instant must not overwrite, whatever its spelling"
    );

    let mut newer = remote_settings_kv("stamp-newer", "store.name", "Newer");
    newer.created_at = "2026-01-03 00:00:01".into();
    let outcome = queue.apply_remote_atomic_full(&store, &newer).unwrap();
    assert!(
        outcome.settings_change.is_some(),
        "a naive stamp one second after the winner lands and reports"
    );
    assert_eq!(
        Settings::get(store.conn(), "store.name")
            .unwrap()
            .as_deref(),
        Some("Newer")
    );
}

fn remote_location_payload(id: &str, name: &str, updated_at: &str) -> String {
    format!(
        r#"{{"id":"{id}","name":"{name}","address":"1 Main St","tax_id":"TAX-1","currency":"IDR","timezone":"Asia/Jakarta","is_primary":false,"created_at":"2025-06-01T10:00:00.000Z","updated_at":"{updated_at}"}}"#
    )
}

/// Locations-quota slice 2: `location.created` / `location.updated`
/// upsert the profile on both dispatchers. An update for a row this
/// terminal never saw is an upsert, not a dead-letter: the create
/// may have predated this terminal joining, and refusing would
/// strand the location (and its quota count) forever.
#[test]
fn remote_location_created_and_updated_upsert_on_both_arms() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let created = OfflineQueueItem::new(
        "location.created",
        remote_location_payload("loc-remote-1", "Remote One", "2025-06-01T10:00:00.000Z"),
    );
    assert!(queue.apply_remote_atomic(&store, &created).unwrap());
    let profile = store
        .get_location_profile("loc-remote-1")
        .unwrap()
        .expect("created location must land");
    assert_eq!(profile.name, "Remote One");
    assert_eq!(profile.currency, "IDR");
    assert_eq!(profile.timezone, "Asia/Jakarta");
    assert!(!profile.is_primary);

    let updated = OfflineQueueItem::new(
        "location.updated",
        remote_location_payload(
            "loc-remote-1",
            "Remote One Renamed",
            "2025-06-01T11:00:00.000Z",
        ),
    );
    assert!(queue.apply_remote_atomic(&store, &updated).unwrap());
    assert_eq!(
        store
            .get_location_profile("loc-remote-1")
            .unwrap()
            .expect("updated location must remain")
            .name,
        "Remote One Renamed"
    );

    // Absent-row update: upsert, never dead-letter.
    let absent_update = OfflineQueueItem::new(
        "location.updated",
        remote_location_payload("loc-remote-2", "Remote Two", "2025-06-01T10:00:00.000Z"),
    );
    assert!(
        queue.apply_remote_atomic(&store, &absent_update).unwrap(),
        "an update for an unseen location must upsert"
    );
    assert!(
        store
            .get_location_profile("loc-remote-2")
            .unwrap()
            .is_some()
    );
    assert!(
        !store
            .is_remote_failure_dead_lettered(&absent_update.id)
            .unwrap()
    );

    // Legacy mirror parity.
    let legacy_created = OfflineQueueItem::new(
        "location.created",
        remote_location_payload("loc-remote-3", "Remote Three", "2025-06-01T10:00:00.000Z"),
    );
    queue.apply_remote(&store, &legacy_created).unwrap();
    let legacy_updated = OfflineQueueItem::new(
        "location.updated",
        remote_location_payload(
            "loc-remote-3",
            "Remote Three Renamed",
            "2025-06-01T11:00:00.000Z",
        ),
    );
    queue.apply_remote(&store, &legacy_updated).unwrap();
    assert_eq!(
        store
            .get_location_profile("loc-remote-3")
            .unwrap()
            .expect("legacy location must land")
            .name,
        "Remote Three Renamed"
    );
}

/// `location.deleted` removes the row on both dispatchers; a delete
/// for a row this terminal never had is already satisfied.
#[test]
fn remote_location_deleted_removes_and_tolerates_absent_on_both_arms() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let created = OfflineQueueItem::new(
        "location.created",
        remote_location_payload("loc-del-1", "To Delete", "2025-06-01T10:00:00.000Z"),
    );
    assert!(queue.apply_remote_atomic(&store, &created).unwrap());
    let deleted = OfflineQueueItem::new("location.deleted", r#"{"id":"loc-del-1"}"#);
    assert!(queue.apply_remote_atomic(&store, &deleted).unwrap());
    assert!(store.get_location_profile("loc-del-1").unwrap().is_none());

    let absent = OfflineQueueItem::new("location.deleted", r#"{"id":"loc-never-here"}"#);
    assert!(
        queue.apply_remote_atomic(&store, &absent).unwrap(),
        "an absent location delete must not fail the pull"
    );

    let legacy_created = OfflineQueueItem::new(
        "location.created",
        remote_location_payload("loc-del-2", "Legacy To Delete", "2025-06-01T10:00:00.000Z"),
    );
    queue.apply_remote(&store, &legacy_created).unwrap();
    let legacy_deleted = OfflineQueueItem::new("location.deleted", r#"{"id":"loc-del-2"}"#);
    queue.apply_remote(&store, &legacy_deleted).unwrap();
    assert!(store.get_location_profile("loc-del-2").unwrap().is_none());
    let legacy_absent = OfflineQueueItem::new("location.deleted", r#"{"id":"loc-never-2"}"#);
    queue.apply_remote(&store, &legacy_absent).unwrap();
}

/// A malformed location payload — a missing required profile field
/// or an empty id — is permanent Validation: it quarantines on the
/// FIRST failure, is never receipted, and writes no row. The legacy
/// mirror refuses the same shapes.
#[test]
fn malformed_location_payloads_quarantine_on_first_failure() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    for (id, action, payload) in [
        (
            "loc-missing-name",
            "location.created",
            r#"{"id":"loc-bad-1","address":"1 Main St","tax_id":"T","currency":"IDR","timezone":"Asia/Jakarta","is_primary":false,"created_at":"2025-06-01T10:00:00.000Z","updated_at":"2025-06-01T10:00:00.000Z"}"#,
        ),
        (
            "loc-empty-id",
            "location.updated",
            r#"{"id":"","name":"No Id","address":"1 Main St","tax_id":"T","currency":"IDR","timezone":"Asia/Jakarta","is_primary":false,"created_at":"2025-06-01T10:00:00.000Z","updated_at":"2025-06-01T10:00:00.000Z"}"#,
        ),
        ("loc-delete-empty-id", "location.deleted", r#"{"id":"  "}"#),
        ("loc-delete-no-id", "location.deleted", r#"{}"#),
    ] {
        let mut remote = OfflineQueueItem::new(action, payload);
        remote.id = id.into();
        let result = queue.apply_remote_atomic(&store, &remote);
        assert!(
            matches!(result, Err(CoreError::Validation { .. })),
            "{action} payload {payload} must refuse as permanent Validation, got {result:?}"
        );
        assert!(
            store.is_remote_failure_dead_lettered(id).unwrap(),
            "{id} must quarantine on the first failure"
        );
        assert!(!store.is_remote_item_applied(id).unwrap());
        let legacy = OfflineQueueItem::new(action, payload);
        assert!(
            matches!(
                queue.apply_remote(&store, &legacy),
                Err(CoreError::Validation { .. })
            ),
            "legacy arm must refuse {action} payload {payload}"
        );
    }
    assert!(store.get_location_profile("loc-bad-1").unwrap().is_none());
}

/// A whitespace-padded location id names a row that does not exist:
/// a padded create/update lands verbatim as a distinct location no
/// delete, quota count, or stock row naming the real id can match
/// (and the real location never arrives, receipted as applied),
/// while a padded delete matches zero rows and reads as "already
/// satisfied", receipting a deletion that never happened. No
/// producer pads an identity it minted, so padding is payload drift:
/// permanent Validation on both dispatchers, quarantined on the
/// first failure, no row written, the real row untouched.
#[test]
fn padded_location_identities_refuse_instead_of_landing_verbatim() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    // The real row a padded delete must not silently miss.
    let created = OfflineQueueItem::new(
        "location.created",
        remote_location_payload("loc-real-1", "Real One", "2025-06-01T10:00:00.000Z"),
    );
    assert!(queue.apply_remote_atomic(&store, &created).unwrap());

    for (id, action, payload) in [
        (
            "loc-padded-create",
            "location.created",
            remote_location_payload(" loc-padded-1 ", "Padded", "2025-06-01T10:00:00.000Z"),
        ),
        (
            "loc-padded-update",
            "location.updated",
            remote_location_payload(" loc-real-1 ", "Renamed", "2025-06-01T11:00:00.000Z"),
        ),
        (
            "loc-padded-delete",
            "location.deleted",
            r#"{"id":" loc-real-1 "}"#.to_string(),
        ),
    ] {
        let mut remote = OfflineQueueItem::new(action, &payload);
        remote.id = id.into();
        let result = queue.apply_remote_atomic(&store, &remote);
        assert!(
            matches!(result, Err(CoreError::Validation { .. })),
            "{action} with a padded id must refuse as permanent Validation, got {result:?}"
        );
        assert!(
            store.is_remote_failure_dead_lettered(id).unwrap(),
            "{id} must quarantine on the first failure"
        );
        assert!(!store.is_remote_item_applied(id).unwrap());
        let legacy = OfflineQueueItem::new(action, &payload);
        assert!(
            matches!(
                queue.apply_remote(&store, &legacy),
                Err(CoreError::Validation { .. })
            ),
            "legacy arm must refuse {action} with a padded id"
        );
    }
    assert!(
        store
            .get_location_profile(" loc-padded-1 ")
            .unwrap()
            .is_none(),
        "no padded location row may land"
    );
    let real = store
        .get_location_profile("loc-real-1")
        .unwrap()
        .expect("the real row survives the padded update and delete");
    assert_eq!(real.name, "Real One", "padded update must not rename it");

    // A padded identity names no effect either, so no receipt can
    // be keyed on the padded spelling.
    assert_eq!(
        remote_effect_key(
            "location.created",
            &remote_location_payload(" loc-padded-1 ", "Padded", "2025-06-01T10:00:00.000Z")
        ),
        None
    );
    assert_eq!(
        remote_effect_key("location.deleted", r#"{"id":" loc-real-1 "}"#),
        None
    );

    // Control: the same delete unpadded applies, so the gate refuses
    // padding, not the deletion.
    let deleted = OfflineQueueItem::new("location.deleted", r#"{"id":"loc-real-1"}"#);
    assert!(queue.apply_remote_atomic(&store, &deleted).unwrap());
    assert!(store.get_location_profile("loc-real-1").unwrap().is_none());
}

/// Effect keys: a create and a delete each name one effect; an
/// update deliberately names none (the settings lesson — successive
/// updates to the same row are distinct effects, and keying by id
/// would silently drop every update after the first).
#[test]
fn location_effect_keys_name_create_and_delete_but_not_update() {
    let payload = remote_location_payload("loc-key-1", "Keyed", "2025-06-01T10:00:00.000Z");
    assert_eq!(
        remote_effect_key("location.created", &payload).as_deref(),
        Some("location:loc-key-1:create")
    );
    assert_eq!(remote_effect_key("location.updated", &payload), None);
    assert_eq!(
        remote_effect_key("location.deleted", r#"{"id":"loc-key-1"}"#).as_deref(),
        Some("location:loc-key-1:delete")
    );
    assert_eq!(
        remote_effect_key("location.created", r#"{"id":""}"#),
        None,
        "an empty id names no effect"
    );
}

/// Conflict-matrix cell for `location.created`: the effect receipt
/// (`location:<id>:create`) proves a create landed, not that THIS
/// delivery describes the same location. A same-id redelivery
/// carrying a different profile — two terminals created the id
/// independently (a different `created_at` incarnation), or the same
/// version stamp with different content — was suppressed by the
/// receipt before the arm could compare, so each terminal kept its
/// own currency/tax identity for the location and the divergence
/// never dead-lettered (the `product.created` cell, 3fd2ff8e3, one
/// family over). An identical redelivery stays a benign receipt
/// skip, and so does a stale replay of the same incarnation after a
/// `location.updated` renamed the row: its older stamp is history,
/// not divergence. `is_primary` is never compared — it describes
/// the origin terminal and is stored only when no local primary
/// exists.
#[test]
fn differing_location_created_redelivery_conflicts_despite_the_effect_receipt() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let create = |name: &str, currency: &str, created_at: &str, updated_at: &str| {
        OfflineQueueItem::new(
            "location.created",
            &serde_json::json!({
                "id": "loc-div-1",
                "name": name,
                "address": "1 Main St",
                "tax_id": "TAX-1",
                "currency": currency,
                "timezone": "Asia/Jakarta",
                "is_primary": false,
                "created_at": created_at,
                "updated_at": updated_at,
            })
            .to_string(),
        )
    };
    let born = "2025-06-01T10:00:00.000Z";

    assert!(
        queue
            .apply_remote_atomic(&store, &create("Branch One", "IDR", born, born))
            .unwrap()
    );
    // Identical redelivery under a fresh item id: benign receipt skip.
    assert!(
        !queue
            .apply_remote_atomic(&store, &create("Branch One", "IDR", born, born))
            .unwrap(),
        "an identical redelivery is absorbed by the effect receipt"
    );
    assert!(store.list_remote_failures().unwrap().is_empty());

    // A later update renames the row; replaying the original create
    // afterwards is a stale same-incarnation delivery, not divergence.
    let renamed = OfflineQueueItem::new(
        "location.updated",
        remote_location_payload(
            "loc-div-1",
            "Branch One Renamed",
            "2025-06-01T11:00:00.000Z",
        ),
    );
    assert!(queue.apply_remote_atomic(&store, &renamed).unwrap());
    assert!(
        !queue
            .apply_remote_atomic(&store, &create("Branch One", "IDR", born, born))
            .unwrap(),
        "a stale create replay after an update stays a benign skip"
    );

    // Same version stamp as the stored row, different content.
    let same_version = create("Other Branch", "USD", born, "2025-06-01T11:00:00.000Z");
    let error = queue
        .apply_remote_atomic(&store, &same_version)
        .expect_err("a same-version differing redelivery must not be receipt-suppressed");
    assert!(
        matches!(error, kasirmu_core::error::CoreError::Conflict { .. }),
        "divergence is a permanent Conflict, got {error:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered(&same_version.id)
            .unwrap(),
        "the divergence quarantines visibly for an operator"
    );

    // A different incarnation (minted independently on another
    // terminal) convicts even with a newer stamp, and each compared
    // field convicts on its own.
    for variant in [
        serde_json::json!({"id": "loc-div-1", "name": "Branch One Renamed",
            "address": "1 Main St", "tax_id": "TAX-1", "currency": "USD",
            "timezone": "Asia/Jakarta", "is_primary": false,
            "created_at": "2025-06-02T10:00:00.000Z",
            "updated_at": "2025-06-02T10:00:00.000Z"}),
        serde_json::json!({"id": "loc-div-1", "name": "Branch One Renamed",
            "address": "1 Main St", "tax_id": "TAX-2", "currency": "IDR",
            "timezone": "Asia/Jakarta", "is_primary": false,
            "created_at": "2025-06-02T10:00:00.000Z",
            "updated_at": "2025-06-02T10:00:00.000Z"}),
        serde_json::json!({"id": "loc-div-1", "name": "Branch One Renamed",
            "address": "9 Other St", "tax_id": "TAX-1", "currency": "IDR",
            "timezone": "Asia/Jakarta", "is_primary": false,
            "created_at": "2025-06-02T10:00:00.000Z",
            "updated_at": "2025-06-02T10:00:00.000Z"}),
        serde_json::json!({"id": "loc-div-1", "name": "Branch One Renamed",
            "address": "1 Main St", "tax_id": "TAX-1", "currency": "IDR",
            "timezone": "Asia/Makassar", "is_primary": false,
            "created_at": "2025-06-02T10:00:00.000Z",
            "updated_at": "2025-06-02T10:00:00.000Z"}),
    ] {
        let item = OfflineQueueItem::new("location.created", &variant.to_string());
        let error = queue
            .apply_remote_atomic(&store, &item)
            .expect_err("a single-field divergence must not be receipt-suppressed");
        assert!(
            matches!(error, kasirmu_core::error::CoreError::Conflict { .. }),
            "single-field divergence is a Conflict, got {error:?} for {variant}"
        );
    }

    // Same profile from another incarnation, differing only in
    // currency spelling and the origin's primary flag: benign.
    let twin = OfflineQueueItem::new(
        "location.created",
        &serde_json::json!({"id": "loc-div-1", "name": "Branch One Renamed",
            "address": "1 Main St", "tax_id": "TAX-1", "currency": "idr",
            "timezone": "Asia/Jakarta", "is_primary": true,
            "created_at": "2025-06-02T10:00:00.000Z",
            "updated_at": "2025-06-02T10:00:00.000Z"})
        .to_string(),
    );
    assert!(
        !queue.apply_remote_atomic(&store, &twin).unwrap(),
        "an identical-profile redelivery stays a benign skip"
    );

    let landed = store
        .get_location_profile("loc-div-1")
        .unwrap()
        .expect("landed location remains");
    assert_eq!(landed.name, "Branch One Renamed");
    assert_eq!(landed.currency, "IDR");
    assert_eq!(landed.tax_id, "TAX-1");

    // Legacy mirror parity: no receipt there, so the arm itself must
    // refuse the differing same-version create instead of the
    // upsert's silent keep-first.
    let legacy_born = remote_location_payload("loc-div-legacy", "Legacy One", born);
    queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new("location.created", &legacy_born),
        )
        .unwrap();
    let legacy_divergent = OfflineQueueItem::new(
        "location.created",
        &serde_json::json!({"id": "loc-div-legacy", "name": "Legacy One",
            "address": "1 Main St", "tax_id": "TAX-1", "currency": "USD",
            "timezone": "Asia/Jakarta", "is_primary": false,
            "created_at": born, "updated_at": born})
        .to_string(),
    );
    assert!(
        matches!(
            queue.apply_remote(&store, &legacy_divergent),
            Err(kasirmu_core::error::CoreError::Conflict { .. })
        ),
        "legacy arm must Conflict on a differing location.created"
    );
    assert_eq!(
        store
            .get_location_profile("loc-div-legacy")
            .unwrap()
            .expect("legacy location remains")
            .currency,
        "IDR"
    );
}

/// Twin of the `location.created` cell above, one verb over:
/// `location.updated` shares the upsert arm, but only the create
/// compared content before it. A same-version update carrying a
/// different profile fell into the upsert's monotonic guard, which
/// keep-firsts silently and receipts the delivery as applied, so
/// two terminals that edited the location in the same stamp (or a
/// second incarnation of the id updating with a newer stamp, which
/// the upsert overwrites wholesale) kept divergent currency/tax
/// identities with nothing dead-lettered. The update arm must
/// Conflict on the same terms as the create: divergent content
/// under the stored version stamp, or under a different
/// `created_at` incarnation at any stamp. A newer same-incarnation
/// update still applies, a stale one still no-ops, and an identical
/// same-version redelivery stays benign.
#[test]
fn differing_location_updated_conflicts_instead_of_silent_keep_first() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let born = "2025-06-01T10:00:00.000Z";
    let profile = |name: &str, currency: &str, created_at: &str, updated_at: &str| {
        serde_json::json!({
            "id": "loc-upd-1",
            "name": name,
            "address": "1 Main St",
            "tax_id": "TAX-1",
            "currency": currency,
            "timezone": "Asia/Jakarta",
            "is_primary": false,
            "created_at": created_at,
            "updated_at": updated_at,
        })
        .to_string()
    };

    assert!(
        queue
            .apply_remote_atomic(
                &store,
                &OfflineQueueItem::new(
                    "location.created",
                    &profile("Branch One", "IDR", born, born),
                ),
            )
            .unwrap()
    );

    // Identical same-version update: benign, still receipted.
    assert!(
        queue
            .apply_remote_atomic(
                &store,
                &OfflineQueueItem::new(
                    "location.updated",
                    &profile("Branch One", "IDR", born, born),
                ),
            )
            .unwrap(),
        "an identical same-version update stays benign"
    );

    // Same version stamp, different currency: divergence, not a
    // stale replay. The upsert alone would keep-first silently.
    let same_version = OfflineQueueItem::new(
        "location.updated",
        &profile("Branch One", "USD", born, born),
    );
    let error = queue
        .apply_remote_atomic(&store, &same_version)
        .expect_err("a same-version differing update must not be silently keep-firsted");
    assert!(
        matches!(error, kasirmu_core::error::CoreError::Conflict { .. }),
        "divergence is a permanent Conflict, got {error:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered(&same_version.id)
            .unwrap(),
        "the divergence quarantines visibly for an operator"
    );

    // A different incarnation updating with a NEWER stamp must not
    // overwrite the landed profile wholesale either.
    let other_incarnation = OfflineQueueItem::new(
        "location.updated",
        &profile(
            "Other Branch",
            "USD",
            "2025-06-02T10:00:00.000Z",
            "2025-06-02T11:00:00.000Z",
        ),
    );
    let error = queue
        .apply_remote_atomic(&store, &other_incarnation)
        .expect_err("a differing-incarnation update must not overwrite silently");
    assert!(
        matches!(error, kasirmu_core::error::CoreError::Conflict { .. }),
        "incarnation divergence is a permanent Conflict, got {error:?}"
    );
    let landed = store
        .get_location_profile("loc-upd-1")
        .unwrap()
        .expect("landed location remains");
    assert_eq!(landed.name, "Branch One");
    assert_eq!(landed.currency, "IDR");

    // A newer same-incarnation update still applies, and replaying
    // the original profile afterwards is a stale no-op, not a
    // conflict.
    assert!(
        queue
            .apply_remote_atomic(
                &store,
                &OfflineQueueItem::new(
                    "location.updated",
                    &profile(
                        "Branch One Renamed",
                        "IDR",
                        born,
                        "2025-06-01T11:00:00.000Z"
                    ),
                ),
            )
            .unwrap()
    );
    assert!(
        queue
            .apply_remote_atomic(
                &store,
                &OfflineQueueItem::new(
                    "location.updated",
                    &profile("Branch One", "IDR", born, born),
                ),
            )
            .unwrap(),
        "a stale same-incarnation update stays a benign no-op"
    );
    assert_eq!(
        store
            .get_location_profile("loc-upd-1")
            .unwrap()
            .expect("renamed location remains")
            .name,
        "Branch One Renamed"
    );

    // The delivery receipt must not suppress a divergent
    // redelivery of the same item id either: the update names no
    // effect key, so the item receipt is the only skip standing.
    let mut final_update = OfflineQueueItem::new(
        "location.updated",
        &profile("Branch One Final", "IDR", born, "2025-06-01T12:00:00.000Z"),
    );
    final_update.id = "loc-upd-item-1".into();
    assert!(queue.apply_remote_atomic(&store, &final_update).unwrap());
    let mut divergent_redelivery = OfflineQueueItem::new(
        "location.updated",
        &profile("Branch One Final", "USD", born, "2025-06-01T12:00:00.000Z"),
    );
    divergent_redelivery.id = "loc-upd-item-1".into();
    let error = queue
        .apply_remote_atomic(&store, &divergent_redelivery)
        .expect_err("a divergent redelivery must not hide behind its item receipt");
    assert!(
        matches!(error, kasirmu_core::error::CoreError::Conflict { .. }),
        "receipted divergence is a permanent Conflict, got {error:?}"
    );

    // Legacy mirror parity: the same-version differing update
    // Conflicts there too instead of the upsert's keep-first.
    let legacy_divergent = OfflineQueueItem::new(
        "location.updated",
        &profile("Branch One Final", "USD", born, "2025-06-01T12:00:00.000Z"),
    );
    assert!(
        matches!(
            queue.apply_remote(&store, &legacy_divergent),
            Err(kasirmu_core::error::CoreError::Conflict { .. })
        ),
        "legacy arm must Conflict on a differing same-version location.updated"
    );
    assert_eq!(
        store
            .get_location_profile("loc-upd-1")
            .unwrap()
            .expect("location remains after legacy refusal")
            .currency,
        "IDR"
    );
}

/// Old-client quarantine: an action this build does not implement
/// (a newer client's verb) is a permanent refusal on both
/// dispatchers — quarantined on the first failure, never receipted
/// as applied, so an operator can requeue it after upgrading.
#[test]
fn unknown_remote_action_quarantines_instead_of_silent_success() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();

    let mut remote = OfflineQueueItem::new("location.merged", r#"{"id":"loc-1"}"#);
    remote.id = "unknown-verb-item".into();
    let result = queue.apply_remote_atomic(&store, &remote);
    assert!(
        matches!(result, Err(CoreError::Validation { .. })),
        "an unimplemented action must refuse permanently, got {result:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered("unknown-verb-item")
            .unwrap(),
        "the unknown item must quarantine on the first failure"
    );
    assert!(!store.is_remote_item_applied("unknown-verb-item").unwrap());

    let legacy = OfflineQueueItem::new("warehouse.teleported", r#"{"id":"wh-1"}"#);
    assert!(matches!(
        queue.apply_remote(&store, &legacy),
        Err(CoreError::Validation { .. })
    ));
}

/// Older servers / relay terminals omit `terminal_id` from a
/// `settings.update` payload. The write must still land, and the delta
/// ledger + reported change must name the default `sync` origin —
/// never an empty terminal, which would mint a delta row no terminal
/// owns and report a change from nobody.
#[test]
fn apply_remote_atomic_settings_update_without_terminal_id_defaults_to_sync() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let mut remote = OfflineQueueItem::new(
        "settings.update",
        r#"{"key":"store.name","value":"Relayed Acme"}"#,
    );
    remote.id = "remote-setting-no-terminal".into();

    let outcome = queue.apply_remote_atomic_full(&store, &remote).unwrap();
    assert!(outcome.applied);
    assert_eq!(
        outcome.settings_change,
        Some(("store.name".to_string(), "sync".to_string())),
        "an omitted terminal_id must report the default sync origin"
    );
    assert_eq!(
        kasirmu_core::settings::Settings::get(store.conn(), "store.name")
            .unwrap()
            .as_deref(),
        Some("Relayed Acme")
    );
    assert_eq!(
        kasirmu_core::settings::Settings::get_version(store.conn(), "store.name", "sync").unwrap(),
        Some(1),
        "the delta row must be written under the default sync terminal"
    );
}

/// A payload that is not even the shape its action promises is
/// permanent drift, not a satisfied no-op: the absent-tolerant arms
/// (`product.deleted`, `customer.erased`) and the envelope
/// `stock.movement` delta must refuse as `Validation`, quarantine on
/// the first failure, and leave no applied receipt — otherwise the
/// delivery receipts as success while the delete/erasure/movement
/// never landed here.
#[test]
fn malformed_pull_payloads_quarantine_instead_of_receipting() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let cases = [
        ("product.deleted", "{not json", "malformed-delete"),
        ("customer.erased", "{", "malformed-erasure"),
        (
            "stock.movement",
            r#"{"merge_type":"crdt_delta","local":{"id":"sm-x"}}"#,
            "malformed-movement",
        ),
    ];
    for (action, payload, id) in cases {
        let mut remote = OfflineQueueItem::new(action, payload);
        remote.id = id.into();
        let result = queue.apply_remote_atomic(&store, &remote);
        assert!(
            matches!(result, Err(CoreError::Validation { .. })),
            "{action} with a malformed payload must refuse permanently, got {result:?}"
        );
        assert!(
            store.is_remote_failure_dead_lettered(id).unwrap(),
            "{action} malformed payload must quarantine on the first failure"
        );
        assert!(
            !store.is_remote_item_applied(id).unwrap(),
            "{action} malformed payload must not receipt as applied"
        );
    }
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "no malformed payload may mutate local stock"
    );
}

/// A `crdt_delta` envelope whose sides are both null and whose
/// `extra` is empty carries no fact: it applies as a no-op and names
/// NO effect, so a second empty envelope under a fresh id is not
/// suppressed as a redelivery of the first — an invented shared key
/// for emptiness would receipt-skip distinct deliveries.
#[test]
fn empty_crdt_envelope_applies_as_noop_and_names_no_effect() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let empty = r#"{"merge_type":"crdt_delta","local":null,"remote":null,"extra":[]}"#;

    let first = OfflineQueueItem::new("stock.adjusted", empty);
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    let second = OfflineQueueItem::new("stock.adjusted", empty);
    assert_ne!(second.id, first.id);
    assert!(
        queue.apply_remote_atomic(&store, &second).unwrap(),
        "an empty envelope names no effect, so the next one is not its redelivery"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "no delta, no stock move"
    );
    let keyed: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE effect_key IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(keyed, 0, "empty envelopes must record no effect key");
}

/// The merged-payload effect key canonicalises object key order but
/// NOT array order: the same union redelivered with keys reordered
/// dedupes, while a delta whose array field is reordered is a
/// different payload identity and applies. Collapsing arrays in the
/// canonical form would silently swallow the second union.
#[test]
fn merged_stock_effect_key_canonicalises_keys_not_array_order() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let first = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":5,"tags":["a","b"]},"remote":{"sku":"COFFEE","delta":1}}"#,
    );
    assert!(queue.apply_remote_atomic(&store, &first).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 56, "50 + 5 + 1");

    let rekeyed = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"remote":{"delta":1,"sku":"COFFEE"},"local":{"tags":["a","b"],"delta":5,"sku":"COFFEE"},"merge_type":"crdt_delta"}"#,
    );
    assert!(
        !queue.apply_remote_atomic(&store, &rekeyed).unwrap(),
        "key order is serialisation, not identity: same union must dedupe"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 56);

    let reordered_array = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"merge_type":"crdt_delta","local":{"sku":"COFFEE","delta":5,"tags":["b","a"]},"remote":{"sku":"COFFEE","delta":1}}"#,
    );
    assert!(
        queue.apply_remote_atomic(&store, &reordered_array).unwrap(),
        "array order is payload meaning: a reordered array is a different union"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 62, "56 + 5 + 1");
}

/// Legacy parity: the non-atomic `apply_remote` mirror runs the same
/// `customer.erased` scrub as the atomic arm — identity gone, ledger
/// kept, loyalty forfeited — tolerates a terminal that never had the
/// row, and refuses a payload that names nobody instead of receipting
/// an erasure that never happened.
#[test]
fn apply_remote_legacy_customer_erasure_scrubs_and_tolerates_absent() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    store
        .conn()
        .execute_batch(
            "INSERT INTO customers (id, name, email, phone, notes, total_spent_minor,
                                    created_at, updated_at)
             VALUES ('cust-legacy-1', 'Alice', 'alice@example.com', '+1-555-0101', 'Regular', 2500,
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, created_at, updated_at)
             VALUES ('la-legacy-1', 'cust-legacy-1', 40, 90,
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();

    queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new(
                "customer.erased",
                r#"{"customer_id":"cust-legacy-1","erased_at":"2026-12-26T00:00:00.000Z"}"#,
            ),
        )
        .unwrap();
    let tombstone = store.get_customer("cust-legacy-1").unwrap().unwrap();
    assert_eq!(tombstone.name, "Erased customer");
    assert!(tombstone.email.is_none() && tombstone.phone.is_none());
    assert_eq!(tombstone.total_spent_minor, 2500, "the ledger is preserved");
    let points: i64 = store
        .conn()
        .query_row(
            "SELECT points FROM loyalty_accounts WHERE customer_id = 'cust-legacy-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(points, 0, "receiver forfeits the points balance");

    // A receiver that never had the row: already satisfied.
    queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new(
                "customer.erased",
                r#"{"customer_id":"never-here","erased_at":"2026-12-26T00:00:00.000Z"}"#,
            ),
        )
        .unwrap();

    // A payload naming nobody is drift, not a satisfied erasure.
    assert!(
        queue
            .apply_remote(
                &store,
                &OfflineQueueItem::new("customer.erased", r#"{"customer_id":""}"#),
            )
            .is_err(),
        "an empty customer_id must refuse, not receipt"
    );
    // A payload that is not JSON at all refuses the same way.
    assert!(
        queue
            .apply_remote(
                &store,
                &OfflineQueueItem::new("customer.erased", "not json"),
            )
            .is_err(),
        "a garbled payload must refuse, not receipt"
    );
}

/// Legacy parity: a `refund_sale` whose sale this terminal never had
/// still credits the returned stock exactly once through the
/// non-atomic mirror. The effect receipt is the only thing standing
/// between a redelivery and a second credit, because the absent-sale
/// path writes no refunds row for the already-applied probe to find —
/// so the replay assertions are the behaviour, not decoration. No
/// sales or refunds row may be fabricated to make the effect fit.
#[test]
fn apply_remote_legacy_refund_without_the_sale_credits_once() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    let remote = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-legacy-orphan", "sale-not-here"),
    );
    queue.apply_remote(&store, &remote).unwrap();
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        51,
        "the effect lands even with no sale row"
    );
    assert_eq!(refunds_row_count(&store, "refund-legacy-orphan"), 0);
    assert_eq!(sales_row_count(&store), 0, "no sales row may be fabricated");

    // Redelivery of the same item, and the same refund under a fresh
    // item id, both recognise the recorded effect and credit nothing.
    queue.apply_remote(&store, &remote).unwrap();
    let rekeyed = OfflineQueueItem::new(
        "refund_sale",
        refund_payload("refund-legacy-orphan", "sale-not-here"),
    );
    queue.apply_remote(&store, &rekeyed).unwrap();
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        51,
        "a replayed absent-sale refund must not credit stock twice"
    );

    // A garbled payload refuses instead of crediting anything.
    assert!(
        queue
            .apply_remote(&store, &OfflineQueueItem::new("refund_sale", "not json"))
            .is_err(),
        "a garbled refund payload must refuse"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 51);
}

/// Legacy parity: `product.deleted` through the non-atomic mirror
/// removes the local product, a terminal that never had the sku reads
/// the delete as already satisfied, and a payload naming no product
/// (or a padded spelling of one) refuses instead of receipting a
/// deletion that never happened while the product stays sellable.
#[test]
fn apply_remote_legacy_product_deleted_removes_and_tolerates_absent() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    assert!(store.get_product("COFFEE").unwrap().is_some());

    // Padded and empty identities refuse before anything is deleted.
    for payload in [
        r#"{"sku":" COFFEE "}"#,
        r#"{"sku":""}"#,
        r#"{}"#,
        "not json",
    ] {
        assert!(
            queue
                .apply_remote(&store, &OfflineQueueItem::new("product.deleted", payload))
                .is_err(),
            "product.deleted payload {payload} must refuse"
        );
        assert!(
            store.get_product("COFFEE").unwrap().is_some(),
            "a refused delete must leave the product sellable-row intact"
        );
    }

    queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new("product.deleted", r#"{"sku":"COFFEE"}"#),
        )
        .unwrap();
    assert!(
        store.get_product("COFFEE").unwrap().is_none(),
        "the deleted product must be gone locally"
    );
    assert!(
        store.get_product("BAGEL").unwrap().is_some(),
        "only the named product is deleted"
    );

    // Redelivery, and a delete for a sku this terminal never had, are
    // both already satisfied.
    queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new("product.deleted", r#"{"sku":"COFFEE"}"#),
        )
        .unwrap();
    queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new("product.deleted", r#"{"sku":"NEVER-HERE"}"#),
        )
        .unwrap();
}

/// Legacy parity: `payment.recorded` through the non-atomic mirror
/// inserts one tender row, recognises a redelivery under the same
/// idempotency key (even carrying a different row id) as already
/// applied, and consumes a payment whose sale this terminal never had
/// without fabricating a sale or a payment row to make it fit.
#[test]
fn apply_remote_legacy_payment_inserts_once_and_absent_sale_is_noop() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    seed_sale_row(&store, "sale-legacy-pay", "completed");

    let payload = r#"{"id":"pay-legacy-1","sale_id":"sale-legacy-pay","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z","idempotency_key":"idem-legacy-1"}"#;
    queue
        .apply_remote(&store, &OfflineQueueItem::new("payment.recorded", payload))
        .unwrap();
    assert_eq!(payments_row_count(&store), 1);

    // Same key, different row id: the key is the stronger identity.
    let replay_payload = r#"{"id":"pay-legacy-2","sale_id":"sale-legacy-pay","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z","idempotency_key":"idem-legacy-1"}"#;
    queue
        .apply_remote(
            &store,
            &OfflineQueueItem::new("payment.recorded", replay_payload),
        )
        .unwrap();
    assert_eq!(
        payments_row_count(&store),
        1,
        "a replayed tender must not insert a second payments row"
    );

    // Absent sale: consumed, nothing fabricated.
    let orphan = r#"{"id":"pay-legacy-orphan","sale_id":"sale-not-here","method":"CASH","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z"}"#;
    queue
        .apply_remote(&store, &OfflineQueueItem::new("payment.recorded", orphan))
        .unwrap();
    assert_eq!(payments_row_count(&store), 1);
    assert_eq!(sales_row_count(&store), 1, "only the seeded sale exists");

    // A garbled payload refuses instead of inserting anything.
    assert!(
        queue
            .apply_remote(
                &store,
                &OfflineQueueItem::new("payment.recorded", "not json"),
            )
            .is_err(),
        "a garbled payment payload must refuse"
    );
    assert_eq!(payments_row_count(&store), 1);
}

#[test]
fn apply_remote_atomic_refuses_a_blank_or_padded_envelope_id() {
    // The envelope id keys BOTH the applied receipt and the
    // dead-letter row. A blank id therefore does not name this
    // delivery: the first blank-id item receipts under "", and a
    // second, distinct blank-id item is then read as its redelivery
    // and silently skipped while the anchor advances past it. A
    // padded id is the same drift one spelling over -- no producer
    // pads the id it minted. Refuse before either ledger is probed,
    // and record nothing under the unusable identity: a dead-letter
    // row keyed "" would poison every later blank-id item into a
    // silent skip. The refusal stays loud (the daemon retains its
    // anchor) until the corrupt remote row is fixed.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    for raw_id in ["", "   ", " remote-blank-id", "remote-blank-id "] {
        let remote = OfflineQueueItem {
            id: raw_id.into(),
            action: "stock.adjusted".into(),
            payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
            ..OfflineQueueItem::new("stock.adjusted", "{}")
        };
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("a blank/padded envelope id must refuse");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
            "id {raw_id:?} must refuse naming the id field, got: {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            50,
            "id {raw_id:?} must not apply its mutation"
        );
        assert!(
            !store.is_remote_item_applied(raw_id).unwrap(),
            "id {raw_id:?} must not leave an applied receipt"
        );
        assert!(
            !store.is_remote_failure_dead_lettered(raw_id).unwrap(),
            "id {raw_id:?} must not leave a dead-letter row keying later items"
        );
    }
}

#[test]
fn apply_remote_atomic_refuses_a_blank_or_padded_origin_terminal_id() {
    // The origin gate is an exact string match against this
    // install's sync_terminal_id, and the PG pull's self-origin
    // filter is the same exact match in SQL. A padded copy of THIS
    // terminal's id (" term-this ") therefore misses both gates:
    // the item this terminal originated -- whose stock effect
    // already landed here before push -- is pulled back and
    // applied a second time. A blank origin is the same drift
    // (the domain invariant is None or a real id; the PG mapping
    // already reads "" as unknown, so a blank reaching the queue
    // came from a lane that never normalised it). No producer pads
    // or blanks the id it stamped, so refuse before any ledger is
    // probed instead of laundering the identity by trimming --
    // the refusal dead-letters visibly at the daemon, and the
    // corrupt remote row is the operator's to fix.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    Settings::set(store.conn(), "sync_terminal_id", "term-this").unwrap();
    let queue = SyncQueue::new();

    for (raw_origin, raw_id) in [
        (" term-this", "remote-origin-pad-left"),
        ("term-this ", "remote-origin-pad-right"),
        (" term-other ", "remote-origin-pad-other"),
        ("   ", "remote-origin-blank"),
        ("", "remote-origin-empty"),
    ] {
        let remote = OfflineQueueItem {
            id: raw_id.into(),
            action: "stock.adjusted".into(),
            payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
            origin_terminal_id: Some(raw_origin.into()),
            ..OfflineQueueItem::new("stock.adjusted", "{}")
        };
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("a blank/padded origin must refuse");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "origin_terminal_id"),
            "origin {raw_origin:?} must refuse naming the origin field, got: {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            50,
            "origin {raw_origin:?} must not apply its mutation"
        );
        assert!(
            !store.is_remote_item_applied(raw_id).unwrap(),
            "origin {raw_origin:?} must not leave an applied receipt"
        );
    }
}

#[test]
fn apply_remote_atomic_refuses_a_blank_or_padded_tenant_or_sale_id() {
    // The remaining envelope identities are exact-match keys too.
    // tenant_id is compared verbatim against the pull's expected
    // tenant (itself trimmed), and producers refuse a blank/padded
    // tenant at enqueue -- so a blank tenant names no store, and a
    // padded one is corrupt drift that, on an install with no
    // expected tenant to compare against, would apply another
    // store's mutation into this catalog under the local tenant.
    // sale_id is the O-M04 point-probe identity: a padded copy
    // misses the exact probe that dedupes the sale, and a blank
    // one names no sale at all (None is the no-sale case). No
    // producer pads or blanks either id it stamped; refuse before
    // any ledger is probed instead of trimming the identity into
    // one that matches.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    for (raw_tenant, raw_id) in [
        (" tenant-1", "remote-tenant-pad-left"),
        ("tenant-1 ", "remote-tenant-pad-right"),
        ("   ", "remote-tenant-blank"),
        ("", "remote-tenant-empty"),
    ] {
        let remote = OfflineQueueItem {
            id: raw_id.into(),
            action: "stock.adjusted".into(),
            payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
            tenant_id: raw_tenant.into(),
            ..OfflineQueueItem::new("stock.adjusted", "{}")
        };
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("a blank/padded tenant must refuse");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "tenant_id"),
            "tenant {raw_tenant:?} must refuse naming the tenant field, got: {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            50,
            "tenant {raw_tenant:?} must not apply its mutation"
        );
        assert!(
            !store.is_remote_item_applied(raw_id).unwrap(),
            "tenant {raw_tenant:?} must not leave an applied receipt"
        );
    }

    for (raw_sale, raw_id) in [
        (" sale-1", "remote-sale-pad-left"),
        ("sale-1 ", "remote-sale-pad-right"),
        ("   ", "remote-sale-blank"),
        ("", "remote-sale-empty"),
    ] {
        let remote = OfflineQueueItem {
            id: raw_id.into(),
            action: "stock.adjusted".into(),
            payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
            sale_id: Some(raw_sale.into()),
            ..OfflineQueueItem::new("stock.adjusted", "{}")
        };
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("a blank/padded sale id must refuse");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "sale_id"),
            "sale {raw_sale:?} must refuse naming the sale field, got: {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            50,
            "sale {raw_sale:?} must not apply its mutation"
        );
        assert!(
            !store.is_remote_item_applied(raw_id).unwrap(),
            "sale {raw_sale:?} must not leave an applied receipt"
        );
    }
}

#[test]
fn apply_remote_atomic_refuses_control_characters_in_tenant_or_sale_id() {
    // Trimming only catches control characters at the edges (tab and
    // newline are whitespace); interior ones sail through the blank /
    // padded gate verbatim. A tenant or sale identity carrying NUL,
    // newline, carriage return, tab, another C0 control, or DEL names
    // no store or sale any producer minted: it misses the exact-match
    // expected-tenant comparison and sale point probe, aliases in
    // logs and ledger keys that truncate or split on the control, and
    // on an install with no expected tenant it would apply under the
    // local tenant anyway. Refuse before any ledger is probed, naming
    // the field, instead of applying under an unusable identity.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    for (raw_tenant, raw_id) in [
        ("tenant\0-1", "remote-tenant-nul"),
        ("tenant\n-1", "remote-tenant-newline"),
        ("tenant\r-1", "remote-tenant-cr"),
        ("tenant\t-1", "remote-tenant-tab"),
        ("tenant\u{7}-1", "remote-tenant-bel"),
        ("tenant\u{7f}-1", "remote-tenant-del"),
    ] {
        let remote = OfflineQueueItem {
            id: raw_id.into(),
            action: "stock.adjusted".into(),
            payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
            tenant_id: raw_tenant.into(),
            ..OfflineQueueItem::new("stock.adjusted", "{}")
        };
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("a control-bearing tenant must refuse");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "tenant_id"),
            "tenant {raw_tenant:?} must refuse naming the tenant field, got: {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            50,
            "tenant {raw_tenant:?} must not apply its mutation"
        );
        assert!(
            !store.is_remote_item_applied(raw_id).unwrap(),
            "tenant {raw_tenant:?} must not leave an applied receipt"
        );
    }

    for (raw_sale, raw_id) in [
        ("sale\0-1", "remote-sale-nul"),
        ("sale\n-1", "remote-sale-newline"),
        ("sale\t-1", "remote-sale-tab"),
        ("sale\u{7f}-1", "remote-sale-del"),
    ] {
        let remote = OfflineQueueItem {
            id: raw_id.into(),
            action: "stock.adjusted".into(),
            payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
            sale_id: Some(raw_sale.into()),
            ..OfflineQueueItem::new("stock.adjusted", "{}")
        };
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("a control-bearing sale id must refuse");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "sale_id"),
            "sale {raw_sale:?} must refuse naming the sale field, got: {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            50,
            "sale {raw_sale:?} must not apply its mutation"
        );
        assert!(
            !store.is_remote_item_applied(raw_id).unwrap(),
            "sale {raw_sale:?} must not leave an applied receipt"
        );
    }
}

#[test]
fn apply_remote_atomic_refuses_interior_whitespace_in_envelope_identities() {
    // Trimming only catches whitespace at the edges; an interior space
    // sails through the blank / padded / control gate verbatim. No
    // producer mints such an identity: envelope and sale ids are UUID
    // v7, the origin is a terminal-row UUID (or legacy UUID), and the
    // tenant is "default", a charset-restricted store id, or a
    // server-issued license tenant. A space-bearing copy therefore
    // names no store, sale, delivery, or terminal any producer
    // minted: it misses the exact-match expected-tenant comparison,
    // sale point probe, receipt ledger, and origin gate, and on an
    // install with no expected tenant it would apply under the local
    // tenant anyway. Refuse before any ledger is probed, naming the
    // field, instead of trimming it into an identity it is not.
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();

    for (raw_tenant, raw_id) in [
        ("ten ant", "remote-tenant-space"),
        ("tenant\u{a0}1", "remote-tenant-nbsp"),
    ] {
        let remote = OfflineQueueItem {
            id: raw_id.into(),
            action: "stock.adjusted".into(),
            payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
            tenant_id: raw_tenant.into(),
            ..OfflineQueueItem::new("stock.adjusted", "{}")
        };
        let err = queue
            .apply_remote_atomic(&store, &remote)
            .expect_err("a space-bearing tenant must refuse");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "tenant_id"),
            "tenant {raw_tenant:?} must refuse naming the tenant field, got: {err:?}"
        );
        assert_eq!(
            inventory_qty(&store, "COFFEE"),
            50,
            "tenant {raw_tenant:?} must not apply its mutation"
        );
        assert!(
            !store.is_remote_item_applied(raw_id).unwrap(),
            "tenant {raw_tenant:?} must not leave an applied receipt"
        );
    }

    let (raw_sale, raw_id) = ("sale 1", "remote-sale-space");
    let remote = OfflineQueueItem {
        id: raw_id.into(),
        action: "stock.adjusted".into(),
        payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
        sale_id: Some(raw_sale.into()),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };
    let err = queue
        .apply_remote_atomic(&store, &remote)
        .expect_err("a space-bearing sale id must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "sale_id"),
        "sale {raw_sale:?} must refuse naming the sale field, got: {err:?}"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "sale {raw_sale:?} must not apply its mutation"
    );
    assert!(
        !store.is_remote_item_applied(raw_id).unwrap(),
        "sale {raw_sale:?} must not leave an applied receipt"
    );

    // The shared helper covers the other two exact-match identities
    // the same way: a space-bearing envelope id or origin terminal.
    let remote = OfflineQueueItem {
        id: "remote item 1".into(),
        action: "stock.adjusted".into(),
        payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };
    let err = queue
        .apply_remote_atomic(&store, &remote)
        .expect_err("a space-bearing envelope id must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
        "envelope id must refuse naming the id field, got: {err:?}"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
    assert!(!store.is_remote_item_applied("remote item 1").unwrap());

    let remote = OfflineQueueItem {
        id: "remote-origin-space".into(),
        action: "stock.adjusted".into(),
        payload: r#"{"sku":"COFFEE","delta":5}"#.into(),
        origin_terminal_id: Some("terminal 1".into()),
        ..OfflineQueueItem::new("stock.adjusted", "{}")
    };
    let err = queue
        .apply_remote_atomic(&store, &remote)
        .expect_err("a space-bearing origin must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "origin_terminal_id"),
        "origin must refuse naming the origin field, got: {err:?}"
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
    assert!(!store.is_remote_item_applied("remote-origin-space").unwrap());
}

/// ADR #6 / SYNC-05: the LEGACY (non-atomic) dispatcher applies BOTH sides of a
/// CRDT stock-movement envelope in one pass, and replaying an applied item adds
/// nothing. The mirror is deprecated but still live for old callers, so its
/// envelope arm carries the same guarantee as the atomic one.
#[test]
fn apply_remote_stock_movement_envelope_applies_both_sides_and_skips_a_replay() {
    let fixture = migrations::fresh_db();
    let store = setup_store(&fixture);
    let queue = SyncQueue::new();
    store
        .conn()
        .execute(
            "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency) \
             VALUES ('item-remote-1', 'SKU-R1', 'Remote item', 1000, 'IDR')",
            [],
        )
        .unwrap();
    let side = |id: &str, delta: i64| {
        format!(
            concat!(
                "{{\"id\":\"{}\",\"item_id\":\"item-remote-1\",",
                "\"delta\":{},\"store_id\":\"store-a\",\"created_at\":\"2026-07-07T10:00:00Z\"}}"
            ),
            id, delta
        )
    };
    let payload = format!(
        "{{\"merge_type\":\"crdt_delta\",\"local\":{},\"remote\":{}}}",
        side("mv-local-1", 3),
        side("mv-remote-1", 5)
    );
    let item = OfflineQueueItem::new("stock.movement", payload);

    queue.apply_remote(&store, &item).unwrap();
    let count = |c: &Connection| -> i64 {
        c.query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE item_id = 'item-remote-1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        count(store.conn()),
        2,
        "both sides of the envelope land in one apply"
    );

    queue.apply_remote(&store, &item).unwrap();
    assert_eq!(count(store.conn()), 2, "a replayed envelope adds no row");
}

/// Out-of-order twin of the finalize/void owed cells: a
/// `payment.recorded` consumed while its sale was absent writes no
/// `payments` row (the FK forbids it) but DOES write the effect
/// receipt (`payment:<id>`). If the sale then lands here, an identical
/// redelivery under a fresh item id must still land the tender —
/// the receipt recorded a consumption, not the effect, and the
/// absent payments row plus the present sale prove the tender is
/// still owed. Before this pin the redelivery was suppressed by the
/// receipt and the money never landed on this terminal, while the
/// sale it paid for stood completed and unpaid.
#[test]
fn receipt_consumed_payment_still_lands_when_sale_arrives() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let payload = r#"{"id":"pay-owed-1","sale_id":"sale-owed-pay","method":"CASH","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z"}"#;

    // Delivered before its sale: consumed, nothing insertable.
    let early = OfflineQueueItem::new("payment.recorded", payload);
    assert!(queue.apply_remote_atomic(&store, &early).unwrap());
    assert_eq!(payments_row_count(&store), 0, "no sale, no tender row");

    // The sale lands; the same tender is redelivered under a fresh
    // item id (a re-pull page, a relay) and must apply exactly once.
    seed_sale_row(&store, "sale-owed-pay", "completed");
    let redelivery = OfflineQueueItem::new("payment.recorded", payload);
    assert_ne!(redelivery.id, early.id);
    assert!(
        queue.apply_remote_atomic(&store, &redelivery).unwrap(),
        "the owed tender must apply despite the absent-consume receipt"
    );
    assert_eq!(payments_row_count(&store), 1, "the tender lands once");
    let amount: i64 = store
        .conn()
        .query_row(
            "SELECT amount_minor FROM payments WHERE id = 'pay-owed-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(amount, 1000);

    // A third delivery is a true replay: suppressed, still one row.
    let replay = OfflineQueueItem::new("payment.recorded", payload);
    assert!(
        !queue.apply_remote_atomic(&store, &replay).unwrap(),
        "once landed, the tender is a benign replay"
    );
    assert_eq!(payments_row_count(&store), 1, "exactly one tender row");
}

/// Refund twin of `receipt_consumed_payment_still_lands_when_sale_arrives`,
/// with the shape difference the register noted: a `refund_sale` consumed
/// while its sale was absent DOES credit stock and write the effect
/// receipt (`refund:<id>`), but the `refunds` row, its lines, the loyalty
/// and customer-spend reversals and the audit row cannot land (the FK
/// forbids the row). If the sale then lands here, an identical redelivery
/// under a fresh item id must land that owed half exactly once WITHOUT
/// crediting stock a second time. Before this pin the receipt suppressed
/// the redelivery forever: stock was right, but the money row never
/// existed on this terminal, so reports kept the sale whole and the
/// over-refund cap never counted the refund.
#[test]
fn receipt_consumed_refund_still_lands_when_sale_arrives() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let payload = refund_payload_with_total("refund-owed-1", "sale-owed-refund", 400);

    // Delivered before its sale: stock credited, no refunds row.
    let early = OfflineQueueItem::new("refund_sale", payload.clone());
    assert!(queue.apply_remote_atomic(&store, &early).unwrap());
    assert_eq!(inventory_qty(&store, "COFFEE"), 51, "stock credited once");
    assert_eq!(refunds_row_count(&store, "refund-owed-1"), 0);

    // The sale lands (deducting its unit) with its loyalty award and
    // accrued customer spend; the same refund is redelivered under a
    // fresh item id and must land the owed half exactly once.
    seed_refundable_sale(&store, "sale-owed-refund", 1);
    deduct_one_coffee(&store);
    store
        .conn()
        .execute(
            "UPDATE customers SET total_spent_minor = 1000 WHERE id = 'cust-1'",
            [],
        )
        .unwrap();
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
    assert_eq!(loyalty_points(&store), 100);
    let redelivery = OfflineQueueItem::new("refund_sale", payload.clone());
    assert_ne!(redelivery.id, early.id);
    assert!(
        queue.apply_remote_atomic(&store, &redelivery).unwrap(),
        "the owed refund must apply despite the absent-consume receipt"
    );
    assert_eq!(
        refunds_row_count(&store, "refund-owed-1"),
        1,
        "the refunds row lands once"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "stock was already credited absent-sale; no second credit"
    );
    assert_eq!(loyalty_points(&store), 60, "100 earned minus 40 reversed");
    assert_eq!(
        customer_total_spent(&store),
        600,
        "1000 accrued minus the 400 refunded"
    );

    // A third delivery is a true replay: suppressed, nothing moves.
    let replay = OfflineQueueItem::new("refund_sale", payload);
    assert!(
        !queue.apply_remote_atomic(&store, &replay).unwrap(),
        "once landed, the refund is a benign replay"
    );
    assert_eq!(refunds_row_count(&store, "refund-owed-1"), 1);
    assert_eq!(inventory_qty(&store, "COFFEE"), 50, "exactly one credit");
    assert_eq!(loyalty_points(&store), 60, "no second points reversal");
}

/// Legacy parity for the owed refund: the non-atomic mirror has no
/// receipt skip, so a redelivery after the sale arrives already reached
/// the sale-present arm — which credited stock AGAIN, because that arm
/// re-ran the absent-sale credit unconditionally. The recorded absent
/// effect must suppress only the stock credit, not the owed row.
#[test]
fn legacy_receipt_consumed_refund_lands_without_second_stock_credit() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    seed_product_and_inventory(&store);
    let queue = SyncQueue::new();
    let payload = refund_payload_with_total("refund-owed-legacy", "sale-owed-legacy", 400);

    let early = OfflineQueueItem::new("refund_sale", payload.clone());
    queue.apply_remote(&store, &early).unwrap();
    assert_eq!(inventory_qty(&store, "COFFEE"), 51, "stock credited once");
    assert_eq!(refunds_row_count(&store, "refund-owed-legacy"), 0);

    seed_refundable_sale(&store, "sale-owed-legacy", 1);
    deduct_one_coffee(&store);
    assert_eq!(inventory_qty(&store, "COFFEE"), 50);
    let redelivery = OfflineQueueItem::new("refund_sale", payload.clone());
    queue.apply_remote(&store, &redelivery).unwrap();
    assert_eq!(
        refunds_row_count(&store, "refund-owed-legacy"),
        1,
        "the refunds row lands once"
    );
    assert_eq!(
        inventory_qty(&store, "COFFEE"),
        50,
        "no second stock credit on the owed landing"
    );
    assert_eq!(loyalty_points(&store), 60, "100 earned minus 40 reversed");

    let replay = OfflineQueueItem::new("refund_sale", payload);
    queue.apply_remote(&store, &replay).unwrap();
    assert_eq!(refunds_row_count(&store, "refund-owed-legacy"), 1);
    assert_eq!(inventory_qty(&store, "COFFEE"), 50, "exactly one credit");
    assert_eq!(loyalty_points(&store), 60, "no second points reversal");
}

/// Conflict-matrix cell for `product.created`: the effect receipt
/// (`product:<sku>:create`) proves a create landed, not that THIS
/// delivery describes the same product. A same-SKU redelivery carrying
/// a different name/price — two terminals created the SKU independently
/// and both creates reached the relay — was suppressed by the receipt
/// before the arm could compare, so the catalog divergence the store
/// exists to surface (`create_product_if_absent_with_tx` Conflicts on
/// same-SKU-different-data) never dead-lettered and each terminal kept
/// selling at its own price. An identical redelivery stays a benign
/// receipt skip; a differing one must Conflict like the other
/// same-identity-different-content cells (stock.movement, refund,
/// payment, complete_sale lines).
#[test]
fn differing_product_created_redelivery_conflicts_despite_the_effect_receipt() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let create = |name: &str, price_minor: i64| {
        OfflineQueueItem::new(
            "product.created",
            &serde_json::json!({
                "sku": "COFFEE",
                "name": name,
                "price_minor": price_minor,
                "currency": "USD",
                "category_id": serde_json::Value::Null,
                "barcode": serde_json::Value::Null,
                "initial_stock": 5,
            })
            .to_string(),
        )
    };

    assert!(
        queue
            .apply_remote_atomic(&store, &create("Coffee", 350))
            .unwrap()
    );
    assert_eq!(inventory_qty(&store, "COFFEE"), 5);

    // Identical redelivery under a fresh item id: benign receipt skip,
    // no failure recorded, stock not re-seeded.
    assert!(
        !queue
            .apply_remote_atomic(&store, &create("Coffee", 350))
            .unwrap(),
        "an identical redelivery is absorbed by the effect receipt"
    );
    assert!(store.list_remote_failures().unwrap().is_empty());
    assert_eq!(inventory_qty(&store, "COFFEE"), 5);

    // Differing redelivery: divergence, not a replay. It must refuse
    // visibly (permanent Conflict, dead-lettered) and leave the landed
    // row and its stock untouched.
    let differing = create("Different Coffee", 450);
    let error = queue
        .apply_remote_atomic(&store, &differing)
        .expect_err("a differing same-SKU redelivery must not be receipt-suppressed");
    assert!(
        matches!(error, kasirmu_core::error::CoreError::Conflict { .. }),
        "divergence is a permanent Conflict, got {error:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered(&differing.id)
            .unwrap(),
        "the divergence quarantines visibly for an operator"
    );
    // Every compared field convicts on its own: a redelivery that
    // differs only in price, only in currency, or only by carrying a
    // barcode/category/type the landed row does not have is the same
    // divergence, not a replay.
    for variant in [
        serde_json::json!({"sku": "COFFEE", "name": "Coffee", "price_minor": 451,
            "currency": "USD", "initial_stock": 5}),
        serde_json::json!({"sku": "COFFEE", "name": "Coffee", "price_minor": 350,
            "currency": "EUR", "initial_stock": 5}),
        serde_json::json!({"sku": "COFFEE", "name": "Coffee", "price_minor": 350,
            "currency": "USD", "barcode": "9780201379624", "initial_stock": 5}),
        serde_json::json!({"sku": "COFFEE", "name": "Coffee", "price_minor": 350,
            "currency": "USD", "category_id": "cat-drinks", "initial_stock": 5}),
        serde_json::json!({"sku": "COFFEE", "name": "Coffee", "price_minor": 350,
            "currency": "USD", "product_type": "service", "initial_stock": 5}),
    ] {
        let item = OfflineQueueItem::new("product.created", &variant.to_string());
        let error = queue
            .apply_remote_atomic(&store, &item)
            .expect_err("a single-field divergence must not be receipt-suppressed");
        assert!(
            matches!(error, kasirmu_core::error::CoreError::Conflict { .. }),
            "single-field divergence is a Conflict, got {error:?} for {variant}"
        );
    }

    // Currency spelling is not identity: an otherwise identical
    // redelivery in lowercase is the same product, absorbed benignly.
    let lower = OfflineQueueItem::new(
        "product.created",
        &serde_json::json!({"sku": "COFFEE", "name": "Coffee", "price_minor": 350,
            "currency": "usd", "initial_stock": 5})
        .to_string(),
    );
    assert!(
        !queue.apply_remote_atomic(&store, &lower).unwrap(),
        "a lowercase-currency identical redelivery stays a benign skip"
    );

    let landed = store.get_product("COFFEE").unwrap().unwrap().product;
    assert_eq!(landed.name, "Coffee");
    assert_eq!(landed.price.minor_units, 350);
    assert_eq!(inventory_qty(&store, "COFFEE"), 5);
}

/// Owed-erasure cell, the `customer.erased` twin of the absent-sale
/// payment/refund cells: a tombstone consumed while this terminal
/// had no such customer row receipts as already satisfied
/// (`customer:<id>:erase`), but the scrub never landed here. When
/// the row later arrives (restore, import, re-added under the same
/// id) carrying the person's identity, a redelivery of the
/// tombstone was suppressed by that receipt and the identity stayed
/// forever, despite the erasure. The row itself proves whether the
/// effect is present: an unscrubbed row (no `erased_at`, or identity
/// fields back on a tombstone) means the scrub is still owed and
/// the arm runs despite the receipt; a scrubbed tombstone absorbs
/// identical and differently-stamped redeliveries benignly and
/// keeps its original stamp.
#[test]
fn receipted_customer_erasure_still_scrubs_a_row_that_landed_later() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let tombstone = |erased_at: &str| {
        OfflineQueueItem::new(
            "customer.erased",
            &serde_json::json!({"customer_id": "cust-owed-1", "erased_at": erased_at}).to_string(),
        )
    };
    let stamp = "2026-12-26T00:00:00.000Z";

    // Consumed while absent: satisfied, and the effect receipt lands.
    assert!(
        queue
            .apply_remote_atomic(&store, &tombstone(stamp))
            .unwrap(),
        "an absent customer must not fail the pull"
    );

    // The row lands afterwards, identity and points intact.
    store
        .conn()
        .execute_batch(
            "INSERT INTO customers (id, name, email, phone, notes, total_spent_minor,
                                    created_at, updated_at)
             VALUES ('cust-owed-1', 'Alice', 'alice@example.com', '+1-555-0101', 'Regular',
                     2500, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points,
                                           created_at, updated_at)
             VALUES ('la-owed-1', 'cust-owed-1', 40, 90,
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();

    // Redelivery under a fresh item id: the scrub is still owed.
    assert!(
        queue
            .apply_remote_atomic(&store, &tombstone(stamp))
            .unwrap(),
        "a receipted tombstone whose scrub never landed must apply, not suppress"
    );
    let scrubbed = store.get_customer("cust-owed-1").unwrap().unwrap();
    assert_eq!(scrubbed.name, "Erased customer");
    assert!(scrubbed.email.is_none() && scrubbed.phone.is_none());
    assert_eq!(scrubbed.total_spent_minor, 2500, "the ledger is preserved");
    let points: i64 = store
        .conn()
        .query_row(
            "SELECT points FROM loyalty_accounts WHERE customer_id = 'cust-owed-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(points, 0, "the owed scrub forfeits the points balance");

    // Identical and differently-stamped redeliveries against the
    // scrubbed tombstone stay benign receipt skips, original stamp kept.
    for again in [stamp, "2026-12-27T00:00:00.000Z"] {
        assert!(
            !queue
                .apply_remote_atomic(&store, &tombstone(again))
                .unwrap(),
            "a scrubbed tombstone absorbs redelivery {again} benignly"
        );
    }
    let erased_at: Option<String> = store
        .conn()
        .query_row(
            "SELECT erased_at FROM customers WHERE id = 'cust-owed-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(erased_at.as_deref(), Some(stamp));

    // Identity written back onto the tombstone (a raw writer; the
    // update doors refuse erased rows): the scrub is owed again and
    // the original stamp still stands.
    store
        .conn()
        .execute(
            "UPDATE customers SET name = 'Alice', email = 'alice@example.com'
             WHERE id = 'cust-owed-1'",
            [],
        )
        .unwrap();
    assert!(
        queue
            .apply_remote_atomic(&store, &tombstone(stamp))
            .unwrap(),
        "identity back on a tombstone means the scrub is owed again"
    );
    let rescrubbed = store.get_customer("cust-owed-1").unwrap().unwrap();
    assert_eq!(rescrubbed.name, "Erased customer");
    assert!(rescrubbed.email.is_none());
    let erased_at: Option<String> = store
        .conn()
        .query_row(
            "SELECT erased_at FROM customers WHERE id = 'cust-owed-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        erased_at.as_deref(),
        Some(stamp),
        "the original stamp stands"
    );
}

/// ADR-89 section 9: the legacy dispatcher's product arms are
/// capture-suppressed. A product created or deleted on another
/// terminal must not re-announce `stock.changed` / `product.deleted`
/// from this one — the originator terminal already did.
#[test]
fn adr89_legacy_product_arms_capture_nothing() {
    let store_conn = migrations::fresh_db();
    let store = setup_store(&store_conn);
    let queue = SyncQueue::new();
    let webhook_count = |conn: &Connection| -> i64 {
        conn.query_row("SELECT COUNT(*) FROM webhook_events", [], |r| r.get(0))
            .unwrap()
    };

    let payload = serde_json::json!({
        "sku": "TEA",
        "name": "Tea",
        "price_minor": 500,
        "currency": "USD",
        "category_id": serde_json::Value::Null,
        "barcode": serde_json::Value::Null,
        "initial_stock": 5,
        "product_type": "retail"
    })
    .to_string();
    let created = OfflineQueueItem::new("product.created", &payload);
    queue.apply_remote(&store, &created).unwrap();
    assert!(store.get_product("TEA").unwrap().is_some());
    assert_eq!(
        webhook_count(&store_conn),
        0,
        "legacy sync create must not capture opening stock"
    );

    let deleted = OfflineQueueItem::new("product.deleted", r#"{"sku":"TEA"}"#);
    queue.apply_remote(&store, &deleted).unwrap();
    assert!(store.get_product("TEA").unwrap().is_none());
    assert_eq!(
        webhook_count(&store_conn),
        0,
        "legacy sync delete must not capture product.deleted"
    );
}
