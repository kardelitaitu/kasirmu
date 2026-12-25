//! G3.2: an unknown action quarantines everywhere — never log-and-skip,
//! never a push-LWW winner.
//!
//! The atomic pull path already refused unknown actions permanently;
//! the legacy dispatcher logged and returned `Ok`, so a caller could
//! receipt an effect that never happened. And the push conflict
//! fallback (created-at LWW) let an unknown remote action WIN over a
//! local item this build understands, marking the local row resolved
//! behind a warning. Now: unknown refuses on both dispatchers, is
//! never receipted, dead-letters for an operator, and a push conflict
//! involving an unknown action preserves the local item pending while
//! the unknown remote item quarantines.

use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus};
use kasirmu_core::{Store, migrations};
use platform_sync::queue::SyncQueue;

fn unknown(id: &str, created_at: &str) -> OfflineQueueItem {
    let mut item = OfflineQueueItem::new("future.action", r#"{"version":99}"#);
    item.id = id.to_string();
    item.created_at = created_at.to_string();
    item
}

#[test]
fn unknown_action_quarantines_unreceipted_and_requeueable() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let item = unknown("unknown-1", "2026-12-22T11:00:00Z");

    assert!(
        queue.apply_remote_atomic(&store, &item).is_err(),
        "unknown action must refuse, not apply"
    );
    let receipted: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE item_id = 'unknown-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        receipted, 0,
        "an unknown action is never receipted as applied"
    );
    assert!(
        store.is_remote_failure_dead_lettered("unknown-1").unwrap(),
        "permanent refusal dead-letters on first failure"
    );

    // Operator surface intact: explicit requeue clears the quarantine
    // (and rewinds the pull anchor), after which a redelivery is
    // attempted again — and quarantines again while still unknown.
    store.requeue_remote_failure("unknown-1").unwrap();
    assert!(!store.is_remote_failure_dead_lettered("unknown-1").unwrap());
    assert!(queue.apply_remote_atomic(&store, &item).is_err());
    assert!(store.is_remote_failure_dead_lettered("unknown-1").unwrap());
}

#[test]
fn legacy_dispatcher_refuses_unknown_instead_of_log_and_skip() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let item = unknown("unknown-legacy", "2026-12-22T11:00:00Z");
    assert!(
        SyncQueue::new().apply_remote(&store, &item).is_err(),
        "legacy apply_remote must refuse unknown actions like the atomic path"
    );
}

#[test]
fn unknown_remote_never_wins_push_conflict_and_local_is_preserved() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    // A local item this build understands, still pending push.
    let local = queue
        .enqueue(&store, "product.updated", r#"{"sku":"COLA","version":1}"#)
        .unwrap();
    // The server's conflicting copy is an action from a newer client,
    // newer and higher-versioned: created-at/version LWW would crown it.
    let remote = unknown("unknown-remote", "2999-01-01T00:00:00Z");

    queue.apply_push_conflict(&store, &local, &remote).unwrap();

    let row = store
        .list_all_offline()
        .unwrap()
        .into_iter()
        .find(|item| item.id == local.id)
        .expect("local row must still exist");
    assert_eq!(
        row.status,
        OfflineQueueStatus::Pending,
        "the local item is preserved pending, not marked resolved behind an unknown winner"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered("unknown-remote")
            .unwrap(),
        "the unknown remote item quarantines for an operator"
    );
    let receipted: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE item_id = 'unknown-remote'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        receipted, 0,
        "the unknown winner-that-wasn't is not receipted"
    );
}

/// A push conflict whose two sides name DIFFERENT known actions is
/// divergence, not a conflict either strategy can resolve: dispatch
/// keyed on the local action alone would CRDT-merge a sale payload
/// as a stock delta (or crown a stock row by sale-status rank) and
/// mark the local item resolved behind it. Preserve-and-quarantine,
/// exactly as for an unknown action.
#[test]
fn mismatched_known_actions_preserve_local_and_quarantine_remote() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let local = queue
        .enqueue(&store, "stock.adjusted", r#"{"sku":"COLA","delta":5}"#)
        .unwrap();
    let mut remote = OfflineQueueItem::new(
        "complete_sale",
        r#"{"id":"sale-1","status":"completed","version":9}"#,
    );
    remote.id = "mismatched-remote".to_string();
    remote.created_at = "2999-01-01T00:00:00Z".to_string();

    queue.apply_push_conflict(&store, &local, &remote).unwrap();

    let rows = store.list_all_offline().unwrap();
    let row = rows
        .iter()
        .find(|item| item.id == local.id)
        .expect("local row must still exist");
    assert_eq!(
        row.status,
        OfflineQueueStatus::Pending,
        "the local item is preserved pending, not resolved behind a mismatched winner"
    );
    assert_eq!(
        rows.len(),
        1,
        "no merged winner is enqueued from mismatched actions: {rows:?}"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered("mismatched-remote")
            .unwrap(),
        "the mismatched remote item quarantines for an operator"
    );
}
