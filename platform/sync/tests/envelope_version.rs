//! G3.1: the sync envelope carries a version (`v`), and a receiver
//! refuses an envelope newer than it knows.
//!
//! Additive payload evolution is free — a new optional field an older
//! receiver ignores needs no bump. A breaking change mints a new action
//! or bumps `v`. An item with no `v` on the wire predates the field and
//! IS version 1, so it applies exactly as before. An item from the
//! future (`v` greater than this build knows) must not be guessed at:
//! it quarantines as a permanent validation failure — not applied, not
//! receipted — where an operator can requeue it after upgrading.

use kasirmu_core::offline::OfflineQueueItem;
use kasirmu_core::settings::Settings;
use kasirmu_core::{Store, migrations};
use platform_sync::queue::SyncQueue;

fn settings_item(id: &str, value: &str) -> OfflineQueueItem {
    let mut item = OfflineQueueItem::new(
        "settings.update",
        format!(r#"{{"key":"pos.volume","value":"{value}","terminal_id":"term-a"}}"#),
    );
    item.id = id.to_string();
    item
}

#[test]
fn a_legacy_item_without_v_on_the_wire_is_version_1_and_applies() {
    // The exact wire shape a pre-G3.1 producer minted: no `v` key.
    let wire = r#"{"id":"legacy-1","action":"settings.update",
        "payload":"{\"key\":\"pos.volume\",\"value\":\"5\",\"terminal_id\":\"term-a\"}",
        "status":"pending","retry_count":0,"last_error":null,
        "tenant_id":"default","created_at":"2026-12-22T11:00:00Z",
        "synced_at":null,"priority":"Low"}"#;
    let item: OfflineQueueItem = serde_json::from_str(wire).unwrap();
    assert_eq!(item.v, 1, "absent v deserialises as version 1");

    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    assert!(SyncQueue::new().apply_remote_atomic(&store, &item).unwrap());
    assert_eq!(
        Settings::get(&conn, "pos.volume").unwrap().as_deref(),
        Some("5"),
        "a legacy v1 item applies exactly as it did before the field existed"
    );
}

#[test]
fn producers_stamp_the_current_envelope_version() {
    let item = OfflineQueueItem::new("settings.update", "{}");
    assert_eq!(item.v, kasirmu_core::offline::SYNC_ENVELOPE_VERSION);
    let wire = serde_json::to_string(&item).unwrap();
    assert!(
        wire.contains(r#""v":1"#),
        "the stamp rides the wire: {wire}"
    );
}

#[test]
fn an_envelope_from_the_future_quarantines_unapplied_and_unreceipted() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    let mut future = settings_item("future-1", "9");
    future.v = 99;
    let result = queue.apply_remote_atomic(&store, &future);
    assert!(result.is_err(), "v=99 must refuse, not apply: {result:?}");
    assert_eq!(
        Settings::get(&conn, "pos.volume").unwrap(),
        None,
        "a refused future envelope must not move any state"
    );
    let receipted: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE item_id = 'future-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(receipted, 0, "a refused item is never receipted as applied");
    assert!(
        store.is_remote_failure_dead_lettered("future-1").unwrap(),
        "the refusal is permanent: dead-lettered on first failure, \
         requeueable by an operator after upgrading"
    );
    // A redelivery while quarantined is a no-op, not a second attempt.
    assert!(!queue.apply_remote_atomic(&store, &future).unwrap());
}
