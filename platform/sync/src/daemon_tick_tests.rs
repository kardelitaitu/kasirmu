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

// ── CRL poll cadence ─────────────────────────────────────────
//
// `should_poll_crl` gates the licence ride-along's revocation-list download.
// Both wrong directions cost something real: polling every tick re-downloads
// and re-verifies an RSA-signed list on every sync, while never polling again
// leaves a revoked device trusted past the TTL. The fail-open direction on a
// corrupt stamp is therefore POLL, not skip -- the argument is that a stamp we
// cannot read must not freeze the cached verdict forever.

use chrono::{DateTime, TimeZone, Utc};
use kasirmu_core::settings::Settings;
use rusqlite::Connection;
use std::sync::Arc;
use tokio::sync::Mutex;

fn at(secs: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(secs, 0).unwrap()
}

const TTL: i64 = DEFAULT_CRL_POLL_INTERVAL_SECS;

#[test]
fn a_never_checked_crl_is_polled() {
    assert!(should_poll_crl(None, at(1_000_000), TTL));
}

#[test]
fn an_unparsable_stamp_polls_rather_than_freezing_the_cache() {
    assert!(
        should_poll_crl(Some("not-a-timestamp"), at(1_000_000), TTL),
        "a stamp we cannot read must not suppress polling forever"
    );
    assert!(should_poll_crl(Some(""), at(1_000_000), TTL));
}

#[test]
fn a_fresh_stamp_skips_the_poll() {
    let now = at(1_000_000);
    let checked = at(1_000_000 - (TTL - 1));
    assert!(!should_poll_crl(Some(&checked.to_rfc3339()), now, TTL));
}

#[test]
fn a_stamp_exactly_at_the_ttl_boundary_polls() {
    let now = at(1_000_000);
    let checked = at(1_000_000 - TTL);
    assert!(
        should_poll_crl(Some(&checked.to_rfc3339()), now, TTL),
        "age == ttl is due, not early"
    );
}

#[test]
fn a_stamp_older_than_the_ttl_polls() {
    let now = at(1_000_000);
    let checked = at(1_000_000 - (TTL + 60));
    assert!(should_poll_crl(Some(&checked.to_rfc3339()), now, TTL));
}

#[test]
fn a_stamp_in_the_future_skips_the_poll() {
    // Clock skew on a restored backup: the age is NEGATIVE, which is below
    // every TTL, so the daemon must not treat it as due (that would poll every
    // tick until wall-clock time caught up).
    let now = at(1_000_000);
    let checked = at(1_000_000 + 3_600);
    assert!(!should_poll_crl(Some(&checked.to_rfc3339()), now, TTL));
}

#[test]
fn a_zero_ttl_always_polls() {
    let now = at(1_000_000);
    assert!(should_poll_crl(Some(&now.to_rfc3339()), now, 0));
}

// ── Stamping seed ────────────────────────────────────────────
//
// `read_stamping_seed` is the daemon's half of one rule: a counter that cannot
// be read must degrade to UNSTAMPED, never to 0. A rewound counter makes the
// server classify every push as stale, and detection then stops silently for
// that terminal -- the exact failure the function's own docs describe.

fn seed_db(configure: impl FnOnce(&Connection)) -> DbConnection {
    let conn = kasirmu_core::migrations::fresh_db();
    configure(&conn);
    Arc::new(Mutex::new(conn))
}

#[tokio::test]
async fn a_terminal_without_an_identity_does_not_stamp() {
    let db = seed_db(|_| {});
    assert_eq!(read_stamping_seed(&db).await, None);
}

#[tokio::test]
async fn a_never_written_clock_seeds_zero() {
    let db = seed_db(|conn| {
        Settings::set_sync_terminal_id(conn, "term-1").unwrap();
    });
    assert_eq!(
        read_stamping_seed(&db).await,
        Some(("term-1".to_owned(), 0)),
        "an absent clock is a fresh install, not an error"
    );
}

#[tokio::test]
async fn the_persisted_clock_is_the_seed() {
    let db = seed_db(|conn| {
        Settings::set_sync_terminal_id(conn, "term-1").unwrap();
        kasirmu_core::Store::new(conn)
            .set_setting(crate::crdt::CLOCK_KEY, "42")
            .unwrap();
    });
    assert_eq!(
        read_stamping_seed(&db).await,
        Some(("term-1".to_owned(), 42))
    );
}

#[tokio::test]
async fn a_corrupt_clock_degrades_to_unstamped_instead_of_rewinding() {
    let db = seed_db(|conn| {
        Settings::set_sync_terminal_id(conn, "term-1").unwrap();
        kasirmu_core::Store::new(conn)
            .set_setting(crate::crdt::CLOCK_KEY, "garbage")
            .unwrap();
    });
    assert_eq!(
        read_stamping_seed(&db).await,
        None,
        "collapsing an unparsable counter to 0 would rewind it and stop detection"
    );
}

#[tokio::test]
async fn a_negative_clock_degrades_to_unstamped() {
    let db = seed_db(|conn| {
        Settings::set_sync_terminal_id(conn, "term-1").unwrap();
        kasirmu_core::Store::new(conn)
            .set_setting(crate::crdt::CLOCK_KEY, "-7")
            .unwrap();
    });
    assert_eq!(read_stamping_seed(&db).await, None);
}
