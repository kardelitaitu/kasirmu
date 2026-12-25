//! Pins the retry budget's *classification*, not just its arithmetic.
//!
//! `apply_remote_atomic_full` charges a permanent failure one attempt and a
//! transient one three (`max_attempts` at the failure site). The classification
//! comes from `CoreError::is_permanent`, which is `Validation | NotFound |
//! Conflict` — so anything a producer cannot fix by waiting must be one of
//! those three. Two refusals were not: an action this build does not implement,
//! and a payload that cannot be deserialized. Both are permanent by nature
//! (the payload was fixed at the producer and will never parse differently),
//! yet both were `CoreError::Internal`, so a poison item held the pull anchor
//! for two extra cycles before quarantining — the exact delay the 2026-10-04
//! DONE note claims was removed.
//!
//! The control test below is the other half: a genuinely transient failure (a
//! FOREIGN KEY violation) must still get its three attempts, so this suite
//! cannot be satisfied by making every failure permanent.

use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus, SyncPriority};
use kasirmu_core::{Store, migrations};
use platform_sync::queue::SyncQueue;

fn item(id: &str, action: &str, payload: &str) -> OfflineQueueItem {
    OfflineQueueItem {
        id: id.into(),
        action: action.into(),
        payload: payload.into(),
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

fn attempts_and_quarantine(db: &rusqlite::Connection, id: &str) -> (i64, i64) {
    db.query_row(
        "SELECT attempts, dead_lettered FROM sync_remote_failures WHERE item_id = ?1",
        rusqlite::params![id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .expect("a failure row must exist after a failed apply")
}

#[test]
fn an_unsupported_action_is_quarantined_on_its_first_failure() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let it = item("unknown-action", "does.not.exist", r#"{"x":1}"#);

    let first = queue.apply_remote_atomic(&store, &it);
    assert!(first.is_err(), "an unsupported action must fail, not pass");
    let (attempts, dead_lettered) = attempts_and_quarantine(&conn, &it.id);
    assert_eq!(
        (attempts, dead_lettered),
        (1, 1),
        "an action that no replay can ever satisfy belongs on the one-attempt budget"
    );
    assert!(store.is_remote_failure_dead_lettered(&it.id).unwrap());
}

#[test]
fn malformed_payloads_are_quarantined_on_their_first_failure() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    // One arm per deserialization shape: a typed struct, a Value envelope, and
    // the settings arm. Each parses a payload the producer fixed earlier, so
    // each is permanent.
    let cases = [
        ("bad-sale", "complete_sale", "{not json"),
        ("bad-stock", "stock.adjusted", "{not json"),
        ("bad-settings", "settings.update", "{not json"),
        ("bad-refund", "refund_sale", "{not json"),
    ];
    for (id, action, payload) in cases {
        let it = item(id, action, payload);
        let result = queue.apply_remote_atomic(&store, &it);
        assert!(result.is_err(), "{id}: a malformed payload must fail");
        let (attempts, dead_lettered) = attempts_and_quarantine(&conn, id);
        assert_eq!(
            (attempts, dead_lettered),
            (1, 1),
            "{id}: a payload that cannot parse can never parse on replay"
        );
    }
}

#[test]
fn a_transient_failure_keeps_its_three_attempt_budget() {
    let conn = migrations::fresh_db();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency)
         VALUES ('P1', 'P1', 'Widget', 500, 'IDR')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let it = item(
        "transient",
        "stock.adjusted",
        r#"{"sku":"P1","delta":5,"location_id":"00000000-0000-0000-0000-000000000000"}"#,
    );

    assert!(queue.apply_remote_atomic(&store, &it).is_err());
    assert_eq!(
        attempts_and_quarantine(&conn, &it.id),
        (1, 0),
        "still retryable"
    );
    assert!(queue.apply_remote_atomic(&store, &it).is_err());
    assert_eq!(
        attempts_and_quarantine(&conn, &it.id),
        (2, 0),
        "still retryable"
    );
    assert!(queue.apply_remote_atomic(&store, &it).is_err());
    assert_eq!(
        attempts_and_quarantine(&conn, &it.id),
        (3, 1),
        "a Db failure keeps the three-attempt budget and quarantines on the third"
    );
}
