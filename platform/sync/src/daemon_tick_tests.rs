//! Anchor-advancement invariants for the pull daemons.
//!
//! `monotonic_anchor` is the one rule all three pull paths use (`SyncEngine`,
//! the SQLite daemon and the PostgreSQL daemon). These tests pin the case the
//! rule exists for: a page whose rows all predate the captured anchor must not
//! move it backwards.

use super::*;

fn item(id: &str, created_at: &str) -> OfflineQueueItem {
    let mut item = OfflineQueueItem::new("settings.update", "{}");
    item.id = id.to_owned();
    item.created_at = created_at.to_owned();
    item
}

#[test]
fn a_newer_page_advances_the_anchor() {
    let page = [item("a", "2026-12-22T11:05:00.000Z")];
    assert_eq!(
        monotonic_anchor(Some("2026-12-22T11:00:00.000Z"), &page).as_deref(),
        Some("2026-12-22T11:05:00.000Z")
    );
}

/// THE defect shape: every row on the page is older than the captured anchor
/// (a skewed stamp, a late delivery, a page served from before our position).
/// Persisting the page max would rewind the durable anchor and every later
/// cycle would re-fetch history from the older point.
#[test]
fn an_older_page_never_rewinds_the_anchor() {
    let page = [
        item("a", "2026-12-22T11:30:00.000Z"),
        item("b", "2026-12-22T11:45:00.000Z"),
    ];
    assert_eq!(
        monotonic_anchor(Some("2026-12-22T12:00:00.000Z"), &page).as_deref(),
        Some("2026-12-22T12:00:00.000Z"),
        "the anchor must never move backwards"
    );
}

#[test]
fn an_empty_page_keeps_the_anchor() {
    assert_eq!(
        monotonic_anchor(Some("2026-12-22T12:00:00.000Z"), &[]).as_deref(),
        Some("2026-12-22T12:00:00.000Z")
    );
    assert_eq!(monotonic_anchor(None, &[]), None);
}

#[test]
fn the_first_page_of_a_fresh_install_uses_its_newest_row() {
    let page = [item("a", "2026-12-22T11:00:00.000Z")];
    assert_eq!(
        monotonic_anchor(None, &page).as_deref(),
        Some("2026-12-22T11:00:00.000Z")
    );
}

/// The composite `(created_at, id)` cursor means two rows can share a stamp;
/// equal is not older, and the anchor may stay where it is.
#[test]
fn an_equal_stamp_keeps_the_anchor() {
    let page = [item("a", "2026-12-22T12:00:00.000Z")];
    assert_eq!(
        monotonic_anchor(Some("2026-12-22T12:00:00.000Z"), &page).as_deref(),
        Some("2026-12-22T12:00:00.000Z")
    );
}
