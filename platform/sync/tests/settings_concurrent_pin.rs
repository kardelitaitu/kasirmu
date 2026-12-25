//! PINNED KNOWN GAP — SETTINGS-CONCURRENT-WRITE-DIVERGES-01 (found round 43,
//! 2026-12-22).
//!
//! Two terminals that change the SAME setting before either sync leave each
//! other's value behind: A ends on B's value, B ends on A's value, and they
//! never converge until a third write lands. Nothing is lost on the wire — the
//! defect is that the settings arm has no ordering rule: `IngestPolicy::
//! RemoteSync` decides only WHICH KEYS may travel (refusals + peer-named
//! hazards), not which VALUE is newer, and the payload carries no stamp of its
//! own. Each item is applied on arrival, so each peer keeps the other's write.
//!
//! This test asserts the CURRENT behaviour so the gap cannot regress silently
//! into something worse (e.g. a one-way overwrite that looks converged on one
//! machine and loses the other's write for good). Replace both assertions with
//! `assert_eq!(a, b)` once the arm orders writes by an origin stamp; see the
//! register entry for the proposed shape.

use kasirmu_core::Store;
use kasirmu_core::migrations;
use kasirmu_core::offline::OfflineQueueItem;
use kasirmu_core::settings::Settings;
use platform_sync::queue::SyncQueue;

fn item(id: &str, key: &str, value: &str, term: &str, ts: &str) -> OfflineQueueItem {
    OfflineQueueItem {
        id: id.into(),
        action: "settings.update".into(),
        payload: format!(r#"{{"key":"{key}","value":"{value}","terminal_id":"{term}"}}"#),
        status: kasirmu_core::offline::OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        tenant_id: "default".into(),
        created_at: ts.into(),
        synced_at: None,
        priority: kasirmu_core::offline::SyncPriority::Low,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

#[test]
fn two_terminals_editing_one_setting_keep_each_others_value() {
    let a = migrations::fresh_db();
    let b = migrations::fresh_db();
    let queue = SyncQueue::new();

    // Both edit offline; B's edit is LATER in real time (11:00:20 vs 11:00:10).
    {
        let store = Store::new(&a);
        Settings::set(store.conn(), "pos.volume", "from-a").unwrap();
    }
    {
        let store = Store::new(&b);
        Settings::set(store.conn(), "pos.volume", "from-b").unwrap();
    }

    // Exchange one delivery each, carrying the origin stamps in the envelope.
    let applied_a = queue
        .apply_remote_atomic(
            &Store::new(&a),
            &item(
                "it-b",
                "pos.volume",
                "from-b",
                "term-b",
                "2026-12-22T11:00:20Z",
            ),
        )
        .unwrap();
    let applied_b = queue
        .apply_remote_atomic(
            &Store::new(&b),
            &item(
                "it-a",
                "pos.volume",
                "from-a",
                "term-a",
                "2026-12-22T11:00:10Z",
            ),
        )
        .unwrap();
    assert!(applied_a && applied_b, "each arrives as a fresh item id");

    let value_a = Settings::get(&a, "pos.volume").unwrap();
    let value_b = Settings::get(&b, "pos.volume").unwrap();

    // PINNED: each terminal now holds the OTHER's value — the newer edit
    // ("from-b") did not win anywhere. Converged behaviour would be
    // `value_a == value_b == "from-b"`.
    assert_eq!(value_a.as_deref(), Some("from-b"), "A applied B's write");
    assert_eq!(value_b.as_deref(), Some("from-a"), "B applied A's write");
    assert_ne!(
        value_a, value_b,
        "the gap is a DIVERGENCE; the day these converge this assertion must be replaced"
    );
}
