//! G3.3 — SETTINGS-CONCURRENT-WRITE-DIVERGES-01, closed.
//!
//! Two terminals that change the SAME setting before either sync used
//! to keep each other's value forever: the settings arm had no ordering
//! rule, so each item applied on arrival. Now every key carries its
//! winning origin stamp `(created_at, terminal_id)`: a local set stamps
//! itself, a remote item applies only if its stamp sorts after the
//! stored one, and the stamp travels with the item — so clock skew
//! cannot split the decision, every till picks the same winner.
//!
//! The simulated edit times are written into the stamp columns after
//! the local set (which is asserted to stamp itself): that is exactly
//! the state a terminal that edited at that instant would hold.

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

/// A terminal that edited `pos.volume` locally at `edit_ts`: the local
/// set stamps itself (asserted), then the stamp is set to the
/// simulated edit instant.
fn terminal_with_local_edit(
    conn: &rusqlite::Connection,
    terminal: &str,
    value: &str,
    edit_ts: &str,
) {
    let store = Store::new(conn);
    Settings::set(store.conn(), "sync_terminal_id", terminal).unwrap();
    Settings::set(store.conn(), "pos.volume", value).unwrap();
    let (stamp_ts, stamp_term): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT origin_created_at, origin_terminal_id FROM settings WHERE key = 'pos.volume'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(
        stamp_ts.is_some(),
        "a local set must stamp itself with its edit time"
    );
    assert_eq!(
        stamp_term.as_deref(),
        Some(terminal),
        "a local set must stamp itself with its own terminal id"
    );
    conn.execute(
        "UPDATE settings SET origin_created_at = ?1 WHERE key = 'pos.volume'",
        rusqlite::params![edit_ts],
    )
    .unwrap();
}

#[test]
fn two_terminals_editing_one_setting_converge_on_the_later_stamp() {
    let a = migrations::fresh_db();
    let b = migrations::fresh_db();
    let queue = SyncQueue::new();

    // Both edit offline; B's edit is LATER (11:00:20 vs 11:00:10).
    terminal_with_local_edit(&a, "term-a", "from-a", "2026-12-22T11:00:10.000Z");
    terminal_with_local_edit(&b, "term-b", "from-b", "2026-12-22T11:00:20.000Z");

    // Exchange one delivery each, carrying the origin stamps.
    queue
        .apply_remote_atomic(
            &Store::new(&a),
            &item(
                "it-b",
                "pos.volume",
                "from-b",
                "term-b",
                "2026-12-22T11:00:20.000Z",
            ),
        )
        .unwrap();
    queue
        .apply_remote_atomic(
            &Store::new(&b),
            &item(
                "it-a",
                "pos.volume",
                "from-a",
                "term-a",
                "2026-12-22T11:00:10.000Z",
            ),
        )
        .unwrap();

    let value_a = Settings::get(&a, "pos.volume").unwrap();
    let value_b = Settings::get(&b, "pos.volume").unwrap();
    assert_eq!(
        value_a.as_deref(),
        Some("from-b"),
        "A takes B's later write"
    );
    assert_eq!(
        value_b.as_deref(),
        Some("from-b"),
        "B refuses A's earlier write instead of overwriting its own"
    );
    assert_eq!(value_a, value_b, "the tills converge");
}

#[test]
fn equal_timestamps_converge_by_terminal_id_on_both_tills() {
    // Clock skew's worst case: both edits carry the SAME created_at.
    // The terminal_id tiebreak is part of the stamp, so both tills
    // still pick the same winner (term-b sorts after term-a).
    let a = migrations::fresh_db();
    let b = migrations::fresh_db();
    let queue = SyncQueue::new();
    let ts = "2026-12-22T11:00:10.000Z";

    terminal_with_local_edit(&a, "term-a", "from-a", ts);
    terminal_with_local_edit(&b, "term-b", "from-b", ts);

    queue
        .apply_remote_atomic(
            &Store::new(&a),
            &item("it-b", "pos.volume", "from-b", "term-b", ts),
        )
        .unwrap();
    queue
        .apply_remote_atomic(
            &Store::new(&b),
            &item("it-a", "pos.volume", "from-a", "term-a", ts),
        )
        .unwrap();

    assert_eq!(
        Settings::get(&a, "pos.volume").unwrap().as_deref(),
        Some("from-b")
    );
    assert_eq!(
        Settings::get(&b, "pos.volume").unwrap().as_deref(),
        Some("from-b"),
        "same stamp, same winner, on every till"
    );
}
