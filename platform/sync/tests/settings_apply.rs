//! A settings change pulled from another terminal must land on THIS one, in
//! order, every time — and a skipped duplicate must leave a delivery receipt.
//!
//! SETTINGS-SYNC-LAST-WRITE-LOST-01: `remote_effect_key` used to name a settings
//! change by its KEY (`setting:<key>`), while the arm writes the VALUE. The C3
//! receipt then treated the second terminal's update as a repeat of the first:
//! the newer value was skipped, the picking terminal kept the older one, and the
//! skipped item carried no receipt so every later pull re-delivered it.

use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus, SyncPriority};
use kasirmu_core::settings::Settings;
use kasirmu_core::{Store, migrations};
use platform_sync::queue::SyncQueue;

fn item(id: &str, key: &str, value: &str, terminal: &str) -> OfflineQueueItem {
    OfflineQueueItem {
        id: id.to_string(),
        action: "settings.update".into(),
        payload: format!(r#"{{"key":"{key}","value":"{value}","terminal_id":"{terminal}"}}"#),
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        tenant_id: "default".into(),
        created_at: "2026-12-22T11:00:00Z".into(),
        synced_at: None,
        priority: SyncPriority::Low,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

#[test]
fn a_second_terminal_update_lands_over_the_first() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    assert!(
        queue
            .apply_remote_atomic(&store, &item("it-1", "pos.volume", "5", "term-a"))
            .unwrap()
    );
    assert_eq!(
        Settings::get(&conn, "pos.volume").unwrap().as_deref(),
        Some("5")
    );

    // A DIFFERENT terminal's newer value is a new effect, not a repeat.
    assert!(
        queue
            .apply_remote_atomic(&store, &item("it-2", "pos.volume", "7", "term-b"))
            .unwrap(),
        "the second terminal's update must apply; skipping it leaves the till on \
         the older value with no way to notice"
    );
    assert_eq!(
        Settings::get(&conn, "pos.volume").unwrap().as_deref(),
        Some("7")
    );

    let receipted: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE item_id = 'it-2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        receipted, 1,
        "an applied item must leave its delivery receipt in the same transaction"
    );
}

#[test]
fn a_change_back_to_an_earlier_value_is_a_new_effect() {
    // 5 -> 7 -> 5: the third write is the CURRENT intent, not a repeat of the
    // first. Keying the effect by (key, value) would suppress it and leave the
    // till on 7.
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    for (id, value, terminal) in [
        ("it-1", "5", "term-a"),
        ("it-2", "7", "term-b"),
        ("it-3", "5", "term-a"),
    ] {
        assert!(
            queue
                .apply_remote_atomic(&store, &item(id, "pos.volume", value, terminal))
                .unwrap(),
            "update {id} ({value}) must apply"
        );
    }
    assert_eq!(
        Settings::get(&conn, "pos.volume").unwrap().as_deref(),
        Some("5"),
        "the last write wins regardless of whether the value appeared before"
    );
}
