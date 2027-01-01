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

/// A far-future envelope stamp must not become the durable anchor:
/// the next pull would ask for rows after year 9999 and every real
/// mutation (stamped with a real clock) would fall behind the
/// anchor and never be fetched. The plausible sibling still
/// advances the anchor; the poison row re-serves and the receipt
/// ledger absorbs it.
#[test]
fn a_far_future_stamp_never_becomes_the_anchor() {
    let page = [
        item("a", "2026-12-22T12:00:00.000Z"),
        item("b", "9999-12-31T23:59:59.999Z"),
    ];
    assert_eq!(
        monotonic_anchor(Some("2026-12-22T11:00:00.000Z"), &page).as_deref(),
        Some("2026-12-22T12:00:00.000Z"),
        "anchor advances over the plausible row only"
    );
    assert_eq!(
        monotonic_anchor(None, &[item("b", "9999-12-31T23:59:59.999Z")]),
        None,
        "a poison-only first page leaves a fresh install unanchored"
    );
}

/// Same poisoning shape in lexicographic form: a garbage stamp
/// sorting after every real one (`zzzz...`) is not a producer
/// timestamp, so it must not name the resume point either — the
/// server refuses such an anchor and the terminal would snapshot-
/// recover and re-pull the same page every cycle.
#[test]
fn a_garbage_stamp_never_becomes_the_anchor() {
    let page = [
        item("a", "2026-12-22T12:00:00.000Z"),
        item("b", "zzzz-not-a-timestamp"),
    ];
    assert_eq!(
        monotonic_anchor(Some("2026-12-22T11:00:00.000Z"), &page).as_deref(),
        Some("2026-12-22T12:00:00.000Z")
    );
}

/// A poisoned anchor already durable (written before the page-stamp
/// filter, or by a recovery path that trusted the server) must not
/// be preserved by `max(prev, page_max)`: preserving it strands every
/// real row behind it forever. The plausible page stamp takes over;
/// with no plausible stamp the anchor clears so the next pull is a
/// full one the receipt ledger absorbs.
#[test]
fn a_poisoned_previous_anchor_is_not_preserved() {
    let page = [item("a", "2026-12-22T12:00:00.000Z")];
    for poison in ["9999-12-31T23:59:59.999Z", "zzzz-not-a-timestamp"] {
        assert_eq!(
            monotonic_anchor(Some(poison), &page).as_deref(),
            Some("2026-12-22T12:00:00.000Z"),
            "poisoned previous anchor {poison:?} must yield to the page stamp"
        );
        assert_eq!(
            monotonic_anchor(Some(poison), &[]),
            None,
            "poisoned previous anchor {poison:?} with no page stamp must clear"
        );
    }
}

/// The plausibility gate accepts every RFC 3339 offset and the legacy
/// SQLite naive shape, so the anchor comparison must be by INSTANT,
/// not by spelling: lexicographic max reads a `+14:00` stamp as newer
/// than every real `Z` stamp for the next fourteen hours, and the
/// stored anchor then strands those rows behind it (the server
/// filters `created_at >= since` as text). The stored anchor is the
/// canonical UTC millisecond spelling, the shape producers mint.
#[test]
fn an_offset_spelled_stamp_advances_the_anchor_by_instant_not_spelling() {
    // 2026-12-23T00:30+14:00 is 2026-12-22T10:30Z: OLDER than the
    // captured anchor, however its spelling sorts.
    let page = [item("a", "2026-12-23T00:30:00+14:00")];
    assert_eq!(
        monotonic_anchor(Some("2026-12-22T11:00:00.000Z"), &page).as_deref(),
        Some("2026-12-22T11:00:00.000Z"),
        "an offset stamp older by instant must not become the anchor"
    );
    // 2026-12-22T06:30-05:00 is 11:30Z: NEWER than the anchor,
    // however its spelling sorts, and it lands canonicalised.
    let page = [item("a", "2026-12-22T06:30:00-05:00")];
    assert_eq!(
        monotonic_anchor(Some("2026-12-22T11:00:00.000Z"), &page).as_deref(),
        Some("2026-12-22T11:30:00.000Z"),
        "an offset stamp newer by instant must advance the anchor"
    );
    // The legacy naive shape reads as UTC and canonicalises the same
    // way; its space separator sorts before every `T` stamp.
    let page = [item("a", "2026-12-22 11:30:00")];
    assert_eq!(
        monotonic_anchor(Some("2026-12-22T11:00:00.000Z"), &page).as_deref(),
        Some("2026-12-22T11:30:00.000Z"),
        "a naive stamp newer by instant must advance the anchor"
    );
    // A previous anchor already durable in offset spelling is
    // canonicalised, not preserved verbatim to strand later rows.
    assert_eq!(
        monotonic_anchor(Some("2026-12-23T00:30:00+14:00"), &[]).as_deref(),
        Some("2026-12-22T10:30:00.000Z"),
        "a stored offset anchor must be canonicalised"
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
fn a_stamp_slightly_in_the_future_skips_the_poll() {
    // Small clock skew: the age is NEGATIVE but within the TTL, so the
    // stamp is plausibly a just-written check from a clock moments
    // ahead; treating it as due would poll every tick until wall-clock
    // time caught up.
    let now = at(1_000_000);
    let checked = at(1_000_000 + 60);
    assert!(!should_poll_crl(Some(&checked.to_rfc3339()), now, TTL));
}

#[test]
fn a_stamp_far_in_the_future_polls_rather_than_freezing_revocation() {
    // A stamp further ahead than the TTL cannot be ordinary skew: the
    // clock was set ahead when it was written (or a backup came from a
    // future-dated device) and has since been corrected. Skipping
    // until wall-clock catches up would freeze revocation checks for
    // the whole skew — a year-ahead stamp blinds the terminal to a
    // revoked device for a year. Poll instead: a successful poll
    // restamps with the corrected clock and the freeze ends.
    let now = at(1_000_000);
    for ahead in [TTL + 1, 3_600, 365 * 24 * 3_600] {
        let checked = at(1_000_000 + ahead);
        assert!(
            should_poll_crl(Some(&checked.to_rfc3339()), now, TTL),
            "stamp {ahead}s in the future must not suppress polling"
        );
    }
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

// ── SYNC-APPLY-IGNORES-ITEM-TENANT-01, HTTP lane ──────────────────

fn seeded_store() -> rusqlite::Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at) VALUES
            ('prod-coffee', 50, '2025-01-01T00:00:00.000Z');",
    )
    .expect("fixture");
    conn
}

fn stock_adjustment(id: &str, delta: i64, tenant: &str) -> OfflineQueueItem {
    let mut item = OfflineQueueItem::new(
        "stock.adjusted",
        format!(r#"{{"sku":"COFFEE","delta":{delta}}}"#),
    );
    item.id = id.into();
    item.created_at = "2026-01-03T00:00:00.000Z".into();
    item.tenant_id = tenant.into();
    item
}

/// A page scoped to this install's licensed tenant must not apply a row claiming
/// another one: the applier resolves by bare SKU and stamps the LOCAL tenant, so the
/// foreign delta would move this catalog's stock. Quarantined on the first attempt,
/// anchor still advanced.
#[test]
fn apply_pulled_page_refuses_an_item_from_another_tenant() {
    let conn = seeded_store();
    let store = Store::new(&conn);
    let mut events = Vec::new();

    let page = [stock_adjustment("foreign", 10, "tenant-b")];
    apply_pulled_page(
        &store,
        &page,
        None,
        None,
        None,
        Some("tenant-a"),
        &mut events,
    );

    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        50,
        "another tenant's delta must not move this terminal's stock"
    );
    assert!(
        store.is_remote_failure_dead_lettered("foreign").unwrap(),
        "the mismatch is recorded and quarantined, not retried"
    );
}

/// An install with no cached licence tenant has nothing to compare against, so the
/// page applies exactly as it did before the guard existed.
#[test]
fn apply_pulled_page_without_a_licensed_tenant_keeps_applying() {
    let conn = seeded_store();
    let store = Store::new(&conn);
    let mut events = Vec::new();

    let page = [stock_adjustment("unpaired", 10, "any-tenant")];
    apply_pulled_page(&store, &page, None, None, None, None, &mut events);

    assert_eq!(store.get_stock("prod-coffee").unwrap(), 60);
}

/// The tenant chain, not just the licence row: an install with no licence cache still has
/// a tenant — the one its own queued work was stamped with — and the pull guard compares
/// against that instead of nothing.
#[test]
fn the_pull_tenant_falls_back_to_the_installs_own_queued_work() {
    let conn = seeded_store();
    let store = Store::new(&conn);

    assert_eq!(
        expected_tenant_for_pull(&store),
        None,
        "a fresh install with no licence row and no queue knows nothing yet"
    );

    let mut queued = OfflineQueueItem::new("stock.adjusted", "{}");
    queued.tenant_id = "tenant-a".into();
    store.enqueue_offline_preserving_item(&queued).unwrap();
    assert_eq!(
        expected_tenant_for_pull(&store).as_deref(),
        Some("tenant-a"),
        "the queue's tenant is the install's tenant when no licence cache exists"
    );

    kasirmu_core::Settings::set(&conn, "license.tenant_id", "tenant-b").unwrap();
    assert_eq!(
        expected_tenant_for_pull(&store).as_deref(),
        Some("tenant-b"),
        "the licence cache wins over the queue"
    );

    kasirmu_core::Settings::set(&conn, "license.tenant_id", "").unwrap();
    assert_eq!(
        expected_tenant_for_pull(&store).as_deref(),
        Some("tenant-a"),
        "an empty licence value is not a tenant"
    );
}

/// CRL polling: never-checked and unparseable timestamps poll now
/// (fail toward checking revocation), fresh checks wait, stale poll.
#[test]
fn should_poll_crl_matrix() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-01-01T12:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    assert!(super::should_poll_crl(None, now, 900));
    assert!(super::should_poll_crl(Some("not-a-date"), now, 900));
    assert!(!super::should_poll_crl(
        Some("2026-01-01T11:50:00Z"),
        now,
        900
    ));
    assert!(super::should_poll_crl(
        Some("2026-01-01T11:45:00Z"),
        now,
        900
    ));
    assert!(super::should_poll_crl(
        Some("2026-01-01T11:00:00Z"),
        now,
        900
    ));
}

/// The pull anchor never moves backwards, even when a page arrives
/// out of order or older than the stored anchor.
#[test]
fn monotonic_anchor_never_rewinds() {
    let item = |ts: &str| {
        let mut i = kasirmu_core::offline::OfflineQueueItem::new("test", "{}");
        i.created_at = ts.into();
        i
    };
    let page = vec![
        item("2026-01-01T10:00:00.000Z"),
        item("2026-01-01T12:00:00.000Z"),
        item("2026-01-01T11:00:00.000Z"),
    ];
    assert_eq!(
        super::monotonic_anchor(Some("2026-01-01T09:00:00.000Z"), &page).as_deref(),
        Some("2026-01-01T12:00:00.000Z")
    );
    assert_eq!(
        super::monotonic_anchor(Some("2026-01-01T13:00:00.000Z"), &page).as_deref(),
        Some("2026-01-01T13:00:00.000Z"),
        "an older page must not rewind the anchor"
    );
    assert_eq!(super::monotonic_anchor(None, &[]), None);
}

/// The pull tenant comes from the licence first; an empty licence value
/// falls back to the oldest pending item's tenant, and no signal at all
/// is None (the pull must not guess a tenant).
#[test]
fn expected_tenant_prefers_licence_then_pending() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = kasirmu_core::Store::new(&conn);
    assert_eq!(expected_tenant_for_pull(&store), None);

    conn.execute(
        "INSERT INTO offline_queue (id, action, payload, status, tenant_id, created_at)
         VALUES ('q1', 'test', '{}', 'pending', 'tenant-pending', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    assert_eq!(
        expected_tenant_for_pull(&store).as_deref(),
        Some("tenant-pending")
    );

    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('license.tenant_id', 'tenant-licensed')",
        [],
    )
    .unwrap();
    assert_eq!(
        expected_tenant_for_pull(&store).as_deref(),
        Some("tenant-licensed"),
        "the licence tenant wins over the pending item"
    );
}

/// A clean page advances the durable anchor to the page watermark and
/// collects the settings event for re-emission.
#[test]
fn apply_pulled_page_advances_anchor_and_collects_settings_event() {
    let conn = seeded_store();
    let store = Store::new(&conn);
    let mut events = Vec::new();
    let mut settings_item = OfflineQueueItem::new(
        "settings.update",
        r#"{"key":"store.name","value":"Pulled","terminal_id":"term-remote"}"#,
    );
    settings_item.id = "settings-1".into();
    settings_item.created_at = "2026-01-03T00:00:00.000Z".into();
    let page = [settings_item];
    let err = apply_pulled_page(&store, &page, None, None, None, None, &mut events);
    assert!(err.is_none(), "clean page reports no anchor error: {err:?}");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].changed_keys, vec!["store.name".to_string()]);
    assert_eq!(events[0].terminal_id, "term-remote");
    let state = store.get_sync_pull_state().unwrap();
    assert_eq!(state.since.as_deref(), Some("2026-01-03T00:00:00.000Z"));
}

#[test]
fn apply_pulled_page_validation_failure_quarantines_and_advances() {
    let conn = seeded_store();
    let store = Store::new(&conn);
    let mut events = Vec::new();
    let mut bad = OfflineQueueItem::new(
        "product.created",
        r#"{"sku":"NEW-9","name":"New","price_minor":100,"currency":"US"}"#,
    );
    bad.id = "bad-1".into();
    bad.created_at = "2026-01-04T00:00:00.000Z".into();
    let page = [bad];
    let err = apply_pulled_page(&store, &page, None, None, None, None, &mut events);
    // A validation refusal can never succeed on retry, so it dead-letters
    // immediately: the anchor advances past it (the queue must not stall)
    // and the quarantine is surfaced as the page error.
    assert!(
        store.is_remote_failure_dead_lettered("bad-1").unwrap(),
        "validation failure must be quarantined"
    );
    let state = store.get_sync_pull_state().unwrap();
    assert_eq!(state.since.as_deref(), Some("2026-01-04T00:00:00.000Z"));
    assert!(
        err.as_deref().is_some_and(|e| e.contains("dead-lettered")),
        "quarantine must surface in daemon status, got {err:?}"
    );
    assert!(events.is_empty());
}

// ── HTTP daemon harness (scripted transport seam) ────────────────
//
// Mirror of the pg_daemon harness: `run_tick` takes a
// `transport_override`; production passes `None` and builds the real
// HTTP transport from settings exactly as before, tests pass a
// `SyncTransport::scripted` whose push/pull/snapshot answers are
// scripted entries. Always-run: everything above the wire is daemon
// logic; the wire itself stays pinned by the mock-server tests in
// daemon_tests.rs and transport_tests.rs.

fn http_harness_db(anchor: Option<&str>) -> DbConnection {
    let conn = seeded_store();
    Settings::set_sync_enabled(&conn, true).unwrap();
    Settings::set_sync_server_url(&conn, "http://scripted.invalid").unwrap();
    if let Some(since) = anchor {
        Store::new(&conn)
            .set_sync_pull_state(Some(since), None)
            .unwrap();
    }
    Arc::new(Mutex::new(conn))
}

fn enqueue_local(db: &DbConnection, id: &str) {
    let mut item = OfflineQueueItem::new("settings.update", "{}");
    item.id = id.into();
    item.created_at = "2026-01-02T00:00:00.000Z".into();
    let conn = db.try_lock().expect("seed lock");
    Store::new(&conn)
        .enqueue_offline_preserving_item(&item)
        .unwrap();
}

async fn harness_status() -> Arc<RwLock<DaemonStatus>> {
    Arc::new(RwLock::new(DaemonStatus::default()))
}

fn noop_sink() -> SettingsChangedSink {
    Arc::new(|_: &SettingsUpdated| {})
}

#[tokio::test]
async fn http_harness_tick_pushes_then_pulls_and_advances_anchor() {
    use crate::transport::{PullResponse, PushOutcome, SyncTransport};

    let db = http_harness_db(None);
    enqueue_local(&db, "local-1");
    let (transport, script) = SyncTransport::scripted(
        vec![Ok(vec![PushOutcome::Accepted])],
        vec![Ok(PullResponse {
            items: vec![stock_adjustment("remote-1", 10, "default")],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(script.pushed_ids(), vec!["local-1".to_string()]);
    assert_eq!(script.pull_calls(), vec![(None, None)]);
    let s = status.read().await;
    assert_eq!(s.last_pushed, 1);
    assert_eq!(s.last_pulled, 1);
    assert_eq!(s.pending_count, 0);
    assert_eq!(s.idle_reason, None, "a drained clean cycle is not idle");
    assert!(s.last_error.is_none(), "clean cycle: {:?}", s.last_error);
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    let store = Store::new(&conn);
    assert_eq!(store.get_stock("prod-coffee").unwrap(), 60);
    assert_eq!(
        store.get_sync_pull_state().unwrap().since.as_deref(),
        Some("2026-01-03T00:00:00.000Z"),
        "anchor advances to the pulled page watermark"
    );
    let local_status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'local-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(local_status, "synced");
}

/// Idle state, HTTP lane: sync DISABLED (with a server URL still
/// configured, so the disable is the only gate) must attempt no
/// transport, leave the pending item pending and the anchor
/// untouched, and say WHY it idled — a status indistinguishable from
/// a drained clean cycle would tell the operator the backlog synced.
#[tokio::test]
async fn http_harness_disabled_sync_idles_without_touching_transport() {
    use crate::transport::{PullResponse, PushOutcome, SyncTransport};

    let conn = seeded_store();
    Settings::set_sync_enabled(&conn, false).unwrap();
    Settings::set_sync_server_url(&conn, "http://scripted.invalid").unwrap();
    Store::new(&conn)
        .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
        .unwrap();
    let db = Arc::new(Mutex::new(conn));
    enqueue_local(&db, "local-idle-1");
    let (transport, script) = SyncTransport::scripted(
        vec![Ok(vec![PushOutcome::Accepted])],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert!(
        script.pushed_ids().is_empty(),
        "disabled: no push attempted"
    );
    assert!(
        script.pull_calls().is_empty(),
        "disabled: no pull attempted"
    );
    assert_eq!(
        script.snapshot_calls(),
        0,
        "disabled: no snapshot attempted"
    );
    let s = status.read().await;
    assert_eq!(
        s.idle_reason,
        Some(SyncIdleReason::SyncDisabled),
        "the idle reason is explicit, distinct from drained and from error"
    );
    assert!(
        s.last_error.is_none(),
        "disabled is not an error: {:?}",
        s.last_error
    );
    assert_eq!(s.last_pushed, 0);
    assert_eq!(s.last_pulled, 0);
    assert_eq!(
        s.pending_count, 1,
        "the backlog is still there, not drained"
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    let store = Store::new(&conn);
    assert_eq!(
        store.get_sync_pull_state().unwrap().since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "an idle tick must not move the durable anchor"
    );
    let local_status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'local-idle-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        local_status, "pending",
        "nothing is marked synced or failed"
    );
}

/// Misconfigured state, HTTP lane: sync ENABLED but no server URL
/// (absent, then explicitly empty) is not an idle cycle and not a
/// drained one — the operator asked for sync and it cannot run, so
/// the tick reports an error naming the missing setting, exactly as
/// the PG lane refuses a clean idle cycle for a missing target.
/// No transport is attempted either way.
#[tokio::test]
async fn http_harness_enabled_without_server_url_reports_missing_setting() {
    use crate::transport::{PullResponse, PushOutcome, SyncTransport};

    let conn = seeded_store();
    Settings::set_sync_enabled(&conn, true).unwrap();
    Store::new(&conn)
        .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
        .unwrap();
    let db = Arc::new(Mutex::new(conn));
    enqueue_local(&db, "local-nourl-1");
    let (transport, script) = SyncTransport::scripted(
        vec![Ok(vec![PushOutcome::Accepted])],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    // Absent URL, explicitly empty URL, then whitespace-only URL:
    // the same refusal. Whitespace is the empty value one spelling
    // over (the PG lane trims its target fields the same way); it
    // must not build a config aimed at a blank target.
    for url in [None, Some(""), Some("   ")] {
        if let Some(url) = url {
            let conn = db.lock().await;
            Settings::set_sync_server_url(&conn, url).unwrap();
        }
        run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;
        let s = status.read().await;
        assert_eq!(s.idle_reason, None, "enabled-but-unconfigured is not idle");
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("sync_server_url")),
            "the error names the missing setting: {:?}",
            s.last_error
        );
        assert_eq!(s.last_pushed, 0);
        assert_eq!(s.last_pulled, 0);
        assert_eq!(
            s.pending_count, 1,
            "the backlog is still there, not drained"
        );
    }

    assert!(script.pushed_ids().is_empty(), "no URL: no push attempted");
    assert!(script.pull_calls().is_empty(), "no URL: no pull attempted");
    assert_eq!(script.snapshot_calls(), 0, "no URL: no snapshot attempted");
    let conn = db.lock().await;
    let store = Store::new(&conn);
    assert_eq!(
        store.get_sync_pull_state().unwrap().since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "a refused tick must not move the durable anchor"
    );
    let local_status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'local-nourl-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        local_status, "pending",
        "nothing is marked synced or failed"
    );
}

#[tokio::test]
async fn http_harness_pull_transport_error_retains_anchor_then_recovers() {
    use crate::transport::{PullResponse, SyncTransport};

    let db = http_harness_db(Some("2026-01-01T00:00:00.000Z"));
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![
            Err(crate::SyncError::Transport("connection refused".into())),
            Ok(PullResponse {
                items: vec![stock_adjustment("remote-1", 10, "default")],
                next_cursor: None,
            }),
        ],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;
    {
        let s = status.read().await;
        assert_eq!(s.last_pulled, 0);
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("pull phase")),
            "transport failure surfaces as a pull error: {:?}",
            s.last_error
        );
    }
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        assert_eq!(store.get_stock("prod-coffee").unwrap(), 50);
        assert_eq!(
            store.get_sync_pull_state().unwrap().since.as_deref(),
            Some("2026-01-01T00:00:00.000Z"),
            "a failed pull must not move the durable anchor"
        );
    }

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;
    assert_eq!(
        script.pull_calls(),
        vec![
            (Some("2026-01-01T00:00:00.000Z".to_string()), None),
            (Some("2026-01-01T00:00:00.000Z".to_string()), None),
        ],
        "recovery re-pulls from the retained anchor"
    );
    let s = status.read().await;
    assert_eq!(s.last_pulled, 1);
    assert!(
        s.last_error.is_none(),
        "recovery clears the error: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    let store = Store::new(&conn);
    assert_eq!(store.get_stock("prod-coffee").unwrap(), 60);
    assert_eq!(
        store.get_sync_pull_state().unwrap().since.as_deref(),
        Some("2026-01-03T00:00:00.000Z")
    );
}
#[tokio::test]
async fn http_harness_short_push_results_leave_trailing_item_pending_and_surface() {
    use crate::transport::{PullResponse, PushOutcome, SyncTransport};

    let db = http_harness_db(None);
    enqueue_local(&db, "local-1");
    enqueue_local(&db, "local-2");
    // Server answers ONE outcome for TWO items: the trailing item was
    // never acknowledged, so it must stay pending and the shortfall
    // must surface — absorbing it into a clean cycle would strand it.
    let (transport, _script) = SyncTransport::scripted(
        vec![Ok(vec![PushOutcome::Accepted])],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    let s = status.read().await;
    assert_eq!(s.last_pushed, 1, "only acknowledged outcomes count");
    assert_eq!(s.pending_count, 1);
    assert!(
        s.last_error
            .as_deref()
            .is_some_and(|e| e.contains("unacknowledged")),
        "short results surface in daemon status: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    let statuses: Vec<(String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, status FROM offline_queue ORDER BY id")
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(
        statuses,
        vec![
            ("local-1".to_string(), "synced".to_string()),
            ("local-2".to_string(), "pending".to_string()),
        ]
    );
}

// ── Licence ride-along (injected source seam) ─────────────────
//
// The ride-along's origin resolves through the process environment
// (OZ_LICENSE_SERVER_URL), so driving it through a tick in-process
// would race every parallel test. The seam injects the licence
// source instead: production passes the real HTTP source, tests a
// script. Everything else — credential read, decrypt fallback,
// verdict cache write, CRL TTL gate — runs for real.

fn licence_status(
    status: &str,
    device_revoked: bool,
) -> kasirmu_core::license_verification::LicenseStatusResponse {
    kasirmu_core::license_verification::LicenseStatusResponse {
        tenant_id: "test-tenant".into(),
        status: status.into(),
        tier: "pro".into(),
        active: status.eq_ignore_ascii_case("active"),
        device_revoked,
        hardware_verified: None,
        hardware_token: None,
        expires_at: Some("2027-01-01T00:00:00Z".into()),
        grace_until: None,
        max_locations: None,
        max_stores: None,
    }
}

fn licence_db() -> DbConnection {
    use kasirmu_core::settings::keys;
    seed_db(|conn| {
        Settings::set(conn, "license.api_key", "test-licence-key").unwrap();
        Settings::set(conn, keys::MACHINE_ID, "machine-1").unwrap();
        // Fresh CRL stamp: this scenario is the verdict path, not CRL.
        Settings::set(conn, keys::CRL_CHECKED_AT, &chrono::Utc::now().to_rfc3339()).unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO tenant_subscription
             (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances,
              allowed_types_json, signature, signed_payload, updated_at)
             VALUES ('default', 'pro', 'active', '2027-01-01T00:00:00Z', 2, 1, '[]', 'SIG', '{}',
                     strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            [],
        )
        .unwrap();
    })
}

#[tokio::test]
async fn licence_ride_along_records_a_revoked_verdict() {
    use kasirmu_core::settings::keys;
    let db = licence_db();
    let source = ScriptedLicenceSource::new(vec![Ok(licence_status("revoked", true))], vec![]);

    run_license_ride_along_with(&db, &source).await;

    assert_eq!(source.status_calls(), 1);
    assert_eq!(source.crl_calls(), 0, "fresh CRL stamp skips the poll");
    let conn = db.lock().await;
    assert_eq!(
        Settings::get(&conn, keys::DEVICE_REVOKED)
            .unwrap()
            .as_deref(),
        Some("true"),
        "the device verdict must reach the cache the session gate reads"
    );
    let status: String = conn
        .query_row(
            "SELECT status FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        status, "revoked",
        "the tenant verdict must refresh the cached row"
    );
}

#[tokio::test]
async fn licence_ride_along_fails_open_when_server_unreachable() {
    use kasirmu_core::settings::keys;
    let db = licence_db();
    {
        let conn = db.lock().await;
        Settings::set(&conn, keys::DEVICE_REVOKED, "false").unwrap();
    }
    let source = ScriptedLicenceSource::new(
        vec![Err(kasirmu_core::CoreError::Internal(
            "license server unreachable".into(),
        ))],
        vec![],
    );

    run_license_ride_along_with(&db, &source).await;

    assert_eq!(source.status_calls(), 1);
    assert_eq!(
        source.crl_calls(),
        0,
        "a failed status check returns before the CRL poll"
    );
    let conn = db.lock().await;
    assert_eq!(
        Settings::get(&conn, keys::DEVICE_REVOKED)
            .unwrap()
            .as_deref(),
        Some("false"),
        "fail-open: the cached verdict stands when the server is unreachable"
    );
    let status: String = conn
        .query_row(
            "SELECT status FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "active", "fail-open: subscription row untouched");
}

#[tokio::test]
async fn licence_ride_along_crl_poll_unchanged_payload_only_restamps() {
    use kasirmu_core::settings::keys;
    let db = licence_db();
    let stale = "2026-01-01T00:00:00+00:00";
    {
        let conn = db.lock().await;
        Settings::set(&conn, keys::CRL_CHECKED_AT, stale).unwrap();
        Settings::set(&conn, keys::CRL_CACHE_JSON, "{\"revoked\":[]}").unwrap();
    }
    let source = ScriptedLicenceSource::new(
        vec![Ok(licence_status("active", false))],
        vec![Ok(kasirmu_core::license_verification::CrlResponse {
            payload: "{\"revoked\":[]}".into(),
            signature: "unused-when-unchanged".into(),
        })],
    );

    run_license_ride_along_with(&db, &source).await;

    assert_eq!(source.crl_calls(), 1, "a stale CRL stamp is due a poll");
    let conn = db.lock().await;
    let checked = Settings::get(&conn, keys::CRL_CHECKED_AT)
        .unwrap()
        .expect("checked-at stamp present");
    assert_ne!(
        checked, stale,
        "an unchanged CRL payload re-stamps the TTL window"
    );
    assert_eq!(
        Settings::get(&conn, keys::CRL_CACHE_JSON)
            .unwrap()
            .as_deref(),
        Some("{\"revoked\":[]}"),
        "unchanged payload leaves the cached CRL alone"
    );
}

/// CRL fetch error: the status verdict stands, but a failed CRL
/// download must not restamp the TTL window — restamping would
/// suppress the revocation list for a full poll interval after a
/// transient network failure, exactly when a revocation may be
/// waiting. Cache and stamp stay as seeded, so the next tick
/// polls again.
#[tokio::test]
async fn licence_ride_along_crl_fetch_error_restamps_nothing() {
    use kasirmu_core::settings::keys;
    let db = licence_db();
    let stale = "2026-01-01T00:00:00+00:00";
    {
        let conn = db.lock().await;
        Settings::set(&conn, keys::CRL_CHECKED_AT, stale).unwrap();
        Settings::set(&conn, keys::CRL_CACHE_JSON, "{\"revoked\":[]}").unwrap();
        Settings::set(&conn, keys::DEVICE_REVOKED, "false").unwrap();
    }
    let source = ScriptedLicenceSource::new(
        vec![Ok(licence_status("active", false))],
        vec![Err(kasirmu_core::CoreError::Internal(
            "crl download failed".into(),
        ))],
    );

    run_license_ride_along_with(&db, &source).await;

    assert_eq!(source.status_calls(), 1);
    assert_eq!(source.crl_calls(), 1, "a stale CRL stamp is due a poll");
    let conn = db.lock().await;
    assert_eq!(
        Settings::get(&conn, keys::CRL_CHECKED_AT)
            .unwrap()
            .as_deref(),
        Some(stale),
        "a failed CRL fetch must not restamp: the poll stays due"
    );
    assert_eq!(
        Settings::get(&conn, keys::CRL_CACHE_JSON)
            .unwrap()
            .as_deref(),
        Some("{\"revoked\":[]}"),
        "a failed CRL fetch leaves the cached list alone"
    );
    assert_eq!(
        Settings::get(&conn, keys::DEVICE_REVOKED)
            .unwrap()
            .as_deref(),
        Some("false"),
        "the active status verdict stands"
    );
    let status: String = conn
        .query_row(
            "SELECT status FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "active", "the subscription row is untouched");
}

// ── CRL changed payload (fixture-signed, test-only key) ───────
//
// The unchanged-payload restamp above never reaches signature
// verification. A changed payload must verify, then
// `apply_crl_to_cache` writes the cache, restamps, and enforces
// revocation for this tenant/device; a bad signature must refuse
// and restamp nothing (the stale stamp keeps the poll due, so a
// forged list cannot suppress the real one for a TTL window).
//
// Fixture: payload below signed RS256 (PKCS1v15/SHA-256) with a
// throwaway test-only RSA keypair; only the public key and
// signature are embedded, the private key was discarded. To
// regenerate after a payload change: `openssl genrsa 2048`,
// `openssl rsa -pubout`, `openssl dgst -sha256 -sign`, base64 the
// signature, and replace all three constants together.

const CRL_FIXTURE_PAYLOAD: &str = r#"{"issuer":"kasir.mu","issued_at":"2026-12-25T00:00:00Z","entries":[],"revoked_tenants":["test-tenant"],"revoked_devices":["machine-1"]}"#;
const CRL_FIXTURE_SIGNATURE: &str = "ZMua5c7XcWnisyp6AauRbiKu8572avMn6IuLwo7vEaDBic2aPC45zKXKdph4zB+kCmjp9dAen5yMoqTC0UZV0mBjA9Mw+SLy8ySw81nXtb3APOJwswpflzytChGROlXwtscd3uR2G4ZTTL2HRkvNn6QXWJmLde5NQIH66eB5onP8sndERX5SD8eNfD1QRDJoHY4zJEtlIuxiHZtxELmeUUbAoRvxQpdk8lLuFPZvGSPAobvF+xGSGwlacOjSQzNZdc5HAaOIm8u+DsC4f+veMdG8EFWZe8dC1v4J7IoCmZCj+rzKW1i0GTsHbHNRbJATsFkTPRFE4v+qda/XGClfzg==";
const CRL_FIXTURE_PUBLIC_KEY_PEM: &str = "-----BEGIN PUBLIC KEY-----
MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEArtX6muGAzOa61aRoe52q
h7AsQpFzWkM/N6zEdmwbq9VMxdoujlzMyHDbLZAjxlRGROSIIx2FObc3TQwkbZsJ
jP/7rgVx2A6FInaFv48Yme+tNeVWeQEaMxjzfxHeMZQ3+4yYXyV90hCNJX1FbUId
WZyCFWsjWRwsRgM5xiUa0UJ2L3lIJW1GNilQ+AvI/HNTYwfm29PgQP/RxpMdINXc
CCK7LBF5l/dMZGP9CPP4556H2ZHNPRozPs0emGEg1zqt8uqXDDD1szCc94b4hEfZ
qmZiqb9r6J0xJIsC9WC/NCbWsYlVDxrn0NVsUNwFJOFC07gTbjifh6rhv133aQ0S
eQIDAQAB
-----END PUBLIC KEY-----";

fn crl_changed_db() -> DbConnection {
    use kasirmu_core::settings::keys;
    let db = licence_db();
    let conn = db.try_lock().expect("seed lock");
    Settings::set(&conn, keys::CRL_CHECKED_AT, "2026-01-01T00:00:00+00:00").unwrap();
    Settings::set(&conn, keys::CRL_CACHE_JSON, "{\"revoked\":[]}").unwrap();
    Settings::set(&conn, keys::DEVICE_REVOKED, "false").unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO tenant_subscription
         (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances,
          allowed_types_json, signature, signed_payload, updated_at)
         VALUES ('test-tenant', 'pro', 'active', '2027-01-01T00:00:00Z', 2, 1, '[]', 'SIG', '{}',
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        [],
    )
    .unwrap();
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    db
}

#[tokio::test]
async fn licence_ride_along_crl_changed_payload_applies_and_revokes() {
    use kasirmu_core::settings::keys;
    let db = crl_changed_db();
    // The fixture revokes this install's tenant (test-tenant, from
    // the status verdict) and device (machine-1, from licence_db).
    let source = ScriptedLicenceSource::new(
        vec![Ok(licence_status("active", false))],
        vec![Ok(kasirmu_core::license_verification::CrlResponse {
            payload: CRL_FIXTURE_PAYLOAD.into(),
            signature: CRL_FIXTURE_SIGNATURE.into(),
        })],
    )
    .with_crl_public_key_pem(CRL_FIXTURE_PUBLIC_KEY_PEM);

    run_license_ride_along_with(&db, &source).await;

    assert_eq!(source.crl_calls(), 1, "a stale CRL stamp is due a poll");
    let conn = db.lock().await;
    let cache = Settings::get(&conn, keys::CRL_CACHE_JSON)
        .unwrap()
        .expect("CRL cache present");
    assert!(
        cache.contains("\"test-tenant\"") && cache.contains("\"machine-1\""),
        "the verified changed payload replaces the cached CRL: {cache}"
    );
    assert_ne!(
        Settings::get(&conn, keys::CRL_CHECKED_AT)
            .unwrap()
            .as_deref(),
        Some("2026-01-01T00:00:00+00:00"),
        "applying a changed CRL restamps the TTL window"
    );
    assert_eq!(
        Settings::get(&conn, keys::DEVICE_REVOKED)
            .unwrap()
            .as_deref(),
        Some("true"),
        "a CRL revoking this device must reach the session gate cache"
    );
    let status: String = conn
        .query_row(
            "SELECT status FROM tenant_subscription WHERE tenant_id = 'test-tenant'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        status, "revoked",
        "a CRL revoking this tenant refreshes its row"
    );
}

#[tokio::test]
async fn licence_ride_along_crl_bad_signature_refuses_and_restamps_nothing() {
    use kasirmu_core::settings::keys;
    let db = crl_changed_db();
    // Same revocations, tampered after signing: verification must
    // refuse, leaving cache, stamp, and verdict exactly as seeded.
    let tampered = CRL_FIXTURE_PAYLOAD.replace("2026-12-25", "2026-12-26");
    assert_ne!(tampered, CRL_FIXTURE_PAYLOAD);
    let source = ScriptedLicenceSource::new(
        vec![Ok(licence_status("active", false))],
        vec![Ok(kasirmu_core::license_verification::CrlResponse {
            payload: tampered,
            signature: CRL_FIXTURE_SIGNATURE.into(),
        })],
    )
    .with_crl_public_key_pem(CRL_FIXTURE_PUBLIC_KEY_PEM);

    run_license_ride_along_with(&db, &source).await;

    assert_eq!(source.crl_calls(), 1, "a stale CRL stamp is due a poll");
    let conn = db.lock().await;
    assert_eq!(
        Settings::get(&conn, keys::CRL_CACHE_JSON)
            .unwrap()
            .as_deref(),
        Some("{\"revoked\":[]}"),
        "an unverifiable CRL must not replace the cached list"
    );
    assert_eq!(
        Settings::get(&conn, keys::CRL_CHECKED_AT)
            .unwrap()
            .as_deref(),
        Some("2026-01-01T00:00:00+00:00"),
        "an unverifiable CRL must not restamp: the poll stays due"
    );
    assert_eq!(
        Settings::get(&conn, keys::DEVICE_REVOKED)
            .unwrap()
            .as_deref(),
        Some("false"),
        "a forged revocation must not revoke this device"
    );
    let status: String = conn
        .query_row(
            "SELECT status FROM tenant_subscription WHERE tenant_id = 'test-tenant'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        status, "active",
        "a forged revocation must not revoke this tenant"
    );
}

// ── Auth refresh through a tick (mock token server) ───────────
//
// The refresh path needs no new seam: `refresh_persisted_api_key`
// takes the server URL from config, so seeding config at a local
// mock makes the token mint and the retry push real HTTP against
// the mock, while the first (rejected) push and the pull stay
// scripted. No real credentials: the mock mints a test key.

#[derive(Default)]
struct AuthMockState {
    token_hits: std::sync::atomic::AtomicUsize,
    token_bodies: std::sync::Mutex<Vec<serde_json::Value>>,
    token_admin_keys: std::sync::Mutex<Vec<Option<String>>>,
    token_reject: std::sync::atomic::AtomicBool,
    token_value: std::sync::Mutex<Option<String>>,
    push_auth: std::sync::Mutex<Vec<Option<String>>>,
    snapshot_auth: std::sync::Mutex<Vec<Option<String>>>,
    snapshot_migrate: std::sync::atomic::AtomicBool,
}

async fn spawn_auth_mock_server() -> (String, Arc<AuthMockState>) {
    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use axum::{Json, Router};

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state = Arc::new(AuthMockState::default());

    async fn handle_tokens(
        State(state): State<Arc<AuthMockState>>,
        headers: HeaderMap,
        Json(body): Json<serde_json::Value>,
    ) -> impl IntoResponse {
        state
            .token_hits
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        state.token_bodies.lock().unwrap().push(body);
        state.token_admin_keys.lock().unwrap().push(
            headers
                .get("x-admin-key")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned),
        );
        if state.token_reject.load(std::sync::atomic::Ordering::SeqCst) {
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "invalid_client" })),
            )
        } else {
            let minted = state
                .token_value
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "fresh-test-key".to_string());
            (
                StatusCode::OK,
                Json(serde_json::json!({ "token": { "token": minted } })),
            )
        }
    }
    async fn handle_push(
        State(state): State<Arc<AuthMockState>>,
        headers: HeaderMap,
        Json(items): Json<Vec<serde_json::Value>>,
    ) -> Json<crate::transport::PushResponse> {
        state.push_auth.lock().unwrap().push(
            headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned),
        );
        Json(crate::transport::PushResponse {
            results: vec![crate::transport::PushOutcome::Accepted; items.len()],
        })
    }

    async fn handle_snapshot(
        State(state): State<Arc<AuthMockState>>,
        headers: HeaderMap,
    ) -> axum::response::Response {
        state.snapshot_auth.lock().unwrap().push(
            headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned),
        );
        if state
            .snapshot_migrate
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            (
                StatusCode::MISDIRECTED_REQUEST,
                Json(serde_json::json!({
                    "error": "server_migrated",
                    "new_url": "https://localhost:8443",
                })),
            )
                .into_response()
        } else {
            Json(snapshot_fixture()).into_response()
        }
    }

    let app = Router::new()
        .route("/api/v1/tokens", post(handle_tokens))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/snapshot", get(handle_snapshot))
        .with_state(state.clone());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://localhost:{port}"), state)
}

fn auth_harness_db(server_url: &str) -> DbConnection {
    let conn = seeded_store();
    Settings::set_sync_enabled(&conn, true).unwrap();
    Settings::set_sync_server_url(&conn, server_url).unwrap();
    Settings::set_sync_api_key(&conn, "stale-test-key").unwrap();
    Arc::new(Mutex::new(conn))
}

#[tokio::test]
async fn http_harness_push_auth_expired_refreshes_key_and_retries_once() {
    use crate::transport::{PullResponse, SyncTransport};

    let (server_url, mock) = spawn_auth_mock_server().await;
    let db = auth_harness_db(&server_url);
    enqueue_local(&db, "local-1");
    let (transport, _script) = SyncTransport::scripted(
        vec![Err(crate::SyncError::AuthExpired)],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "exactly one refresh mint for the expired push"
    );
    assert_eq!(
        mock.push_auth.lock().unwrap().as_slice(),
        [Some("Bearer fresh-test-key".to_string())],
        "the retry push carries the refreshed key, not the stale one"
    );
    let s = status.read().await;
    assert_eq!(s.last_pushed, 1, "the retried batch counts once");
    assert_eq!(s.pending_count, 0);
    assert!(
        s.last_error.is_none(),
        "refresh+retry is a clean cycle: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("fresh-test-key"),
        "the refreshed key is persisted for the next cycle"
    );
    let local_status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'local-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(local_status, "synced");
}

#[tokio::test]
async fn http_harness_push_auth_invalid_never_refreshes() {
    use crate::transport::{PullResponse, SyncTransport};

    let (server_url, mock) = spawn_auth_mock_server().await;
    let db = auth_harness_db(&server_url);
    enqueue_local(&db, "local-1");
    // invalid_token is a configuration problem (P4): refreshing would
    // mask it by minting over a broken config. The tick must surface
    // it and leave the item queued, with no mint attempted.
    let (transport, _script) = SyncTransport::scripted(
        vec![Err(crate::SyncError::AuthInvalid)],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "invalid_token must not trigger a refresh mint"
    );
    assert!(
        mock.push_auth.lock().unwrap().is_empty(),
        "no retry push may be attempted"
    );
    let s = status.read().await;
    assert_eq!(s.last_pushed, 0);
    assert_eq!(s.pending_count, 1, "the item stays queued for the operator");
    assert!(
        s.last_error
            .as_deref()
            .is_some_and(|e| e.contains("invalid token")),
        "the config problem surfaces: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("stale-test-key"),
        "the stored key is untouched"
    );
}

#[tokio::test]
async fn http_harness_pull_auth_expired_refreshes_key_for_next_cycle() {
    use crate::transport::{PullResponse, SyncTransport};

    let (server_url, mock) = spawn_auth_mock_server().await;
    let db = auth_harness_db(&server_url);
    {
        let conn = db.lock().await;
        Store::new(&conn)
            .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
            .unwrap();
    }
    // Pull-side 401 has no in-tick retry (the apply block is
    // anchor-sensitive): the key refreshes so the NEXT cycle pulls
    // with fresh credentials, and the anchor does not move.
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![
            Err(crate::SyncError::AuthExpired),
            Ok(PullResponse {
                items: vec![stock_adjustment("remote-1", 10, "default")],
                next_cursor: None,
            }),
        ],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;
    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the pull 401 mints exactly one refreshed key"
    );
    {
        let s = status.read().await;
        assert_eq!(s.last_pulled, 0);
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("will retry next cycle")),
            "status explains the deferred recovery: {:?}",
            s.last_error
        );
    }
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        assert_eq!(store.get_stock("prod-coffee").unwrap(), 50);
        assert_eq!(
            store.get_sync_pull_state().unwrap().since.as_deref(),
            Some("2026-01-01T00:00:00.000Z"),
            "a rejected pull must not move the durable anchor"
        );
        assert_eq!(
            Settings::get_sync_api_key(&conn).unwrap().as_deref(),
            Some("fresh-test-key"),
            "the refreshed key is persisted before the next cycle"
        );
    }

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;
    assert_eq!(
        script.pull_calls().len(),
        2,
        "the next cycle pulls again from the retained anchor"
    );
    let s = status.read().await;
    assert_eq!(s.last_pulled, 1);
    assert!(
        s.last_error.is_none(),
        "recovery clears the error: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(Store::new(&conn).get_stock("prod-coffee").unwrap(), 60);
}

// ── Terminal client-credentials refresh (ADR P3) ───────────────
//
// The auth tests above seed no terminal identity, so their refresh
// takes the admin-key / open-mint fallback. A paired terminal must
// refresh with its OWN client credentials instead: the token
// request carries client_id + client_secret and no admin key, so
// revoking the terminal actually revokes its ability to mint. If
// that mint is refused, the tick must surface the refresh failure
// and keep the item queued on the stale key — never retry the push
// unauthenticated, never report a clean cycle. Test credentials
// only; the mock records the request body to pin the grant shape.

fn terminal_auth_harness_db(server_url: &str) -> DbConnection {
    let db = auth_harness_db(server_url);
    let conn = db.try_lock().expect("seed lock");
    Settings::set_sync_terminal_id(&conn, "terminal-test-1").unwrap();
    Settings::set_sync_terminal_secret(&conn, "terminal-test-secret").unwrap();
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    db
}

#[tokio::test]
async fn http_harness_push_auth_expired_refreshes_with_terminal_credentials() {
    use crate::transport::{PullResponse, SyncTransport};

    let (server_url, mock) = spawn_auth_mock_server().await;
    let db = terminal_auth_harness_db(&server_url);
    enqueue_local(&db, "local-1");
    let (transport, script) = SyncTransport::scripted(
        vec![Err(crate::SyncError::AuthExpired)],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "exactly one refresh mint for the expired push"
    );
    assert_eq!(
        mock.token_bodies.lock().unwrap().as_slice(),
        [serde_json::json!({
            "label": "pos-terminal",
            "client_id": "terminal-test-1",
            "client_secret": "terminal-test-secret",
        })],
        "a paired terminal mints with its client credentials, not the open fallback"
    );
    assert_eq!(
        mock.token_admin_keys.lock().unwrap().as_slice(),
        [None],
        "the client-credentials grant sends no admin key"
    );
    assert_eq!(
        mock.push_auth.lock().unwrap().as_slice(),
        [Some("Bearer fresh-test-key".to_string())],
        "the retry push carries the freshly minted key"
    );
    assert_eq!(
        script.pull_calls(),
        vec![(None, None)],
        "the pull phase still runs and does not move the anchor"
    );
    let s = status.read().await;
    assert_eq!(s.last_pushed, 1);
    assert_eq!(s.pending_count, 0);
    assert!(
        s.last_error.is_none(),
        "refresh+retry is a clean cycle: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("fresh-test-key"),
        "the refreshed key is persisted for the next cycle"
    );
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("terminal-test-1"),
        "refresh does not disturb the terminal identity"
    );
    let local_status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'local-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(local_status, "synced");
}

#[tokio::test]
async fn http_harness_terminal_credential_refresh_failure_keeps_item_queued() {
    use crate::transport::{PullResponse, SyncTransport};

    let (server_url, mock) = spawn_auth_mock_server().await;
    mock.token_reject
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let db = terminal_auth_harness_db(&server_url);
    enqueue_local(&db, "local-1");
    let (transport, script) = SyncTransport::scripted(
        vec![Err(crate::SyncError::AuthExpired)],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the refused mint is attempted exactly once, never looped"
    );
    assert_eq!(
        mock.token_bodies.lock().unwrap().as_slice(),
        [serde_json::json!({
            "label": "pos-terminal",
            "client_id": "terminal-test-1",
            "client_secret": "terminal-test-secret",
        })],
        "the refused mint still used the terminal credentials"
    );
    assert!(
        mock.push_auth.lock().unwrap().is_empty(),
        "no retry push may be attempted without a fresh key"
    );
    assert_eq!(
        script.pull_calls(),
        vec![(None, None)],
        "the pull phase still runs after the push refresh fails"
    );
    let s = status.read().await;
    assert_eq!(s.last_pushed, 0);
    assert_eq!(
        s.pending_count, 1,
        "the item stays queued for the next cycle"
    );
    assert!(
        s.last_error
            .as_deref()
            .is_some_and(|e| e.contains("token refresh failed")),
        "the refresh failure surfaces in daemon status: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("stale-test-key"),
        "a refused mint leaves the stored key untouched"
    );
    let local_status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'local-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(local_status, "pending");
}

/// Terminal-secret decrypt demotion: a paired terminal whose stored
/// secret is ciphertext-shaped but undecryptable (corrupted/tampered
/// row) must NOT be presented as a client credential, and must not
/// wedge refresh either — refresh demotes to the admin-key/open
/// fallback grant (label only, no client_id/client_secret), the
/// retry push carries the fresh key, and the item syncs. The
/// demotion is logged at error in production so the operator can
/// tell an integrity failure from an unpaired install.
#[tokio::test]
async fn http_harness_undecryptable_terminal_secret_demotes_to_fallback_grant() {
    use crate::transport::{PullResponse, SyncTransport};

    let (server_url, mock) = spawn_auth_mock_server().await;
    let db = terminal_auth_harness_db(&server_url);
    {
        let conn = db.lock().await;
        // 64 URL-safe base64 chars decoding to 48 zero bytes: exact
        // ciphertext shape, tag check always fails (same fixture
        // shape platform-core pins for the fail-closed getter).
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            rusqlite::params![
                "sync_terminal_secret",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
            ],
        )
        .unwrap();
        assert!(
            Settings::get_sync_terminal_secret(&conn).is_err(),
            "precondition: the seeded secret must fail closed on read"
        );
    }
    enqueue_local(&db, "local-1");
    let (transport, _script) = SyncTransport::scripted(
        vec![Err(crate::SyncError::AuthExpired)],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "exactly one refresh mint despite the undecryptable secret"
    );
    assert_eq!(
        mock.token_bodies.lock().unwrap().as_slice(),
        // The open/unpaired mint is the legacy full-access opt-in
        // (`kasirmu_core::sync_auth`: label plus full_access true):
        // what must NOT be presented is a client_id/client_secret
        // pair, which is the terminal grant this demotion replaces.
        [serde_json::json!({ "label": "pos-terminal", "full_access": true })],
        "an undecryptable secret demotes to the fallback grant:          no client credentials may be presented"
    );
    assert_eq!(
        mock.push_auth.lock().unwrap().len(),
        1,
        "the retry push runs once with the freshly minted key"
    );
    let s = status.read().await;
    assert_eq!(s.last_pushed, 1);
    assert_eq!(s.pending_count, 0);
    assert!(
        s.last_error.is_none(),
        "demotion + refresh is a clean cycle: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("fresh-test-key"),
        "the refreshed key is persisted for the next cycle"
    );
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("terminal-test-1"),
        "demotion does not disturb the terminal identity"
    );
    let local_status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'local-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(local_status, "synced");
}

// ── Anchor-expiry snapshot recovery (HTTP lane) ────────────────
//
// Mirror of the pg harness scenario (870903a99): the pull answers
// AnchorExpired, the daemon fetches the snapshot through the same
// transport, imports it, and only then moves the durable anchor to
// the oldest retained boundary. Recovery is the designed path, not
// a failed cycle, and the tick must not pull again after recovering.

fn snapshot_fixture() -> crate::transport::SyncSnapshotResponse {
    crate::transport::SyncSnapshotResponse {
        version: 1,
        products: vec![crate::transport::SnapshotProduct {
            id: "http-snapshot-product".into(),
            sku: "HTTP-SNAPSHOT".into(),
            name: "HTTP Snapshot Product".into(),
            price_minor: 250,
            currency: "USD".into(),
            ..Default::default()
        }],
        tax_rates: vec![],
        users: vec![],
    }
}

#[tokio::test]
async fn http_harness_tick_recovers_from_anchor_expiry_via_snapshot() {
    use crate::transport::SyncTransport;

    let db = http_harness_db(Some("2025-12-01T00:00:00.000Z"));
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![Err(crate::SyncError::AnchorExpired {
            oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
        })],
    );
    script.set_snapshot(Ok(snapshot_fixture()));
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(script.snapshot_calls(), 1, "recovery fetches one snapshot");
    assert_eq!(
        script.pull_calls().as_slice(),
        [(Some("2025-12-01T00:00:00.000Z".to_string()), None)],
        "the expired anchor is pulled once; recovery does not re-pull in the same tick"
    );
    let s = status.read().await;
    assert_eq!(s.last_pulled, 0);
    assert!(
        s.last_error.is_none(),
        "snapshot recovery is a clean cycle, got {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    let name: Option<String> = conn
        .query_row(
            "SELECT name FROM products WHERE sku = 'HTTP-SNAPSHOT'",
            [],
            |row| row.get(0),
        )
        .ok();
    assert_eq!(
        name.as_deref(),
        Some("HTTP Snapshot Product"),
        "the snapshot product is imported"
    );
    let anchor = Store::new(&conn).get_sync_pull_state().unwrap();
    assert_eq!(
        anchor.since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "the anchor moves to the oldest retained boundary after import"
    );
    assert_eq!(anchor.cursor, None);
}

/// Snapshot recovery must not trust a poisoned `oldest_available`:
/// a far-future boundary written as the durable anchor would strand
/// every real row behind it (the server sees a fresh anchor and
/// serves nothing, forever), and a garbage boundary re-triggers
/// expiry every cycle. The snapshot still imports; the anchor
/// clears instead, so the next pull is a full one the receipt
/// ledger absorbs — the same treatment as an omitted boundary.
#[tokio::test]
async fn http_harness_snapshot_recovery_refuses_poisoned_oldest_available() {
    use crate::transport::SyncTransport;

    for poison in ["9999-12-31T23:59:59.999Z", "zzzz-not-a-timestamp"] {
        let db = http_harness_db(Some("2025-12-01T00:00:00.000Z"));
        let (transport, script) = SyncTransport::scripted(
            vec![],
            vec![Err(crate::SyncError::AnchorExpired {
                oldest_available: Some(poison.into()),
            })],
        );
        script.set_snapshot(Ok(snapshot_fixture()));
        let status = harness_status().await;

        run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

        let conn = db.lock().await;
        let name: Option<String> = conn
            .query_row(
                "SELECT name FROM products WHERE sku = 'HTTP-SNAPSHOT'",
                [],
                |row| row.get(0),
            )
            .ok();
        assert_eq!(
            name.as_deref(),
            Some("HTTP Snapshot Product"),
            "the snapshot still imports for poisoned boundary {poison:?}"
        );
        let anchor = Store::new(&conn).get_sync_pull_state().unwrap();
        assert_eq!(
            anchor.since, None,
            "poisoned oldest_available {poison:?} must clear the anchor, not become it"
        );
        assert_eq!(anchor.cursor, None);
    }
}

/// Anchor and stored key expired together: the scripted snapshot
/// fetch answers AuthExpired, so recovery must mint a fresh key
/// through the mock token endpoint and retry the snapshot in-tick
/// over real HTTP with the refreshed bearer — otherwise every tick
/// repeats the same 401 and the device wedges offline.
#[tokio::test]
async fn http_harness_snapshot_auth_expired_refreshes_key_and_retries_once() {
    use crate::transport::SyncTransport;

    let (server_url, mock) = spawn_auth_mock_server().await;
    let db = auth_harness_db(&server_url);
    {
        let conn = db.lock().await;
        Store::new(&conn)
            .set_sync_pull_state(Some("2025-12-01T00:00:00.000Z"), None)
            .unwrap();
    }
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![Err(crate::SyncError::AnchorExpired {
            oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
        })],
    );
    script.set_snapshot(Err(crate::SyncError::AuthExpired));
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        script.snapshot_calls(),
        1,
        "the scripted snapshot is attempted once before the refresh"
    );
    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "exactly one refresh mint for the expired snapshot fetch"
    );
    assert_eq!(
        mock.snapshot_auth.lock().unwrap().as_slice(),
        [Some("Bearer fresh-test-key".to_string())],
        "the retried snapshot carries the refreshed key, not the stale one"
    );
    let s = status.read().await;
    assert!(
        s.last_error.is_none(),
        "refresh+retry recovery is a clean cycle: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    let name: Option<String> = conn
        .query_row(
            "SELECT name FROM products WHERE sku = 'HTTP-SNAPSHOT'",
            [],
            |row| row.get(0),
        )
        .ok();
    assert_eq!(
        name.as_deref(),
        Some("HTTP Snapshot Product"),
        "the retried snapshot is imported in the same tick"
    );
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "the anchor moves to the oldest retained boundary after the retry import"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("fresh-test-key"),
        "the refreshed key is persisted for the next cycle"
    );
}

/// ServerMigrated on the post-401 snapshot-retry branch: the
/// scripted snapshot answers AuthExpired, the refresh mints, and
/// the retried snapshot over real HTTP answers 421 server_migrated.
/// The redirect must persist from THIS branch too (it is a separate
/// persist site from the first-attempt migration pin), the stale
/// anchor must not move, and the refreshed key stays persisted so
/// the next cycle connects to the new server authenticated.
#[tokio::test]
async fn http_harness_snapshot_retry_server_migrated_persists_url_and_retains_anchor() {
    use crate::transport::SyncTransport;

    let (server_url, mock) = spawn_auth_mock_server().await;
    mock.snapshot_migrate
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let db = auth_harness_db(&server_url);
    {
        let conn = db.lock().await;
        Store::new(&conn)
            .set_sync_pull_state(Some("2025-12-01T00:00:00.000Z"), None)
            .unwrap();
    }
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![Err(crate::SyncError::AnchorExpired {
            oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
        })],
    );
    script.set_snapshot(Err(crate::SyncError::AuthExpired));
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        script.snapshot_calls(),
        1,
        "scripted snapshot attempted once"
    );
    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "exactly one refresh mint before the retry"
    );
    assert_eq!(
        mock.snapshot_auth.lock().unwrap().len(),
        1,
        "the retry snapshot runs once over real HTTP"
    );
    let s = status.read().await;
    assert_eq!(s.last_pulled, 0);
    assert!(
        s.last_error
            .as_deref()
            .is_some_and(|e| e.contains("snapshot recovery fetch failed")),
        "migration on the retry surfaces as a failed recovery: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("https://localhost:8443"),
        "the redirect from the post-401 retry is persisted"
    );
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2025-12-01T00:00:00.000Z"),
        "no snapshot was imported, so the stale anchor must not move"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("fresh-test-key"),
        "the refreshed key survives the migration for the next cycle"
    );
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'HTTP-SNAPSHOT'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "a migrated retry imports nothing");
}

/// Snapshot-import failure on the HTTP lane (mirror of the PG
/// harness pin): the pull answers AnchorExpired and the fetched
/// snapshot is unimportable (schema version from the future). The
/// durable anchor must stay at the stale value — moving it to the
/// oldest retained boundary would claim the gap was repaired when
/// nothing was imported — and the cycle error must say recovery
/// failed, so the next tick retries instead of skipping the gap.
#[tokio::test]
async fn http_harness_snapshot_import_failure_retains_stale_anchor() {
    use crate::transport::SyncTransport;

    let db = http_harness_db(Some("2025-12-01T00:00:00.000Z"));
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![Err(crate::SyncError::AnchorExpired {
            oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
        })],
    );
    let mut snapshot = snapshot_fixture();
    snapshot.version = 999;
    script.set_snapshot(Ok(snapshot));
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(script.snapshot_calls(), 1, "recovery fetches one snapshot");
    assert_eq!(
        script.pull_calls().as_slice(),
        [(Some("2025-12-01T00:00:00.000Z".to_string()), None)],
        "the expired anchor is pulled once; a failed recovery does not re-pull"
    );
    let s = status.read().await;
    assert_eq!(s.last_pulled, 0);
    assert!(
        s.last_error
            .as_deref()
            .is_some_and(|e| e.contains("snapshot recovery failed")),
        "the cycle error must report the failed recovery, got {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'HTTP-SNAPSHOT'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "a refused snapshot imports nothing");
    let anchor = Store::new(&conn).get_sync_pull_state().unwrap();
    assert_eq!(
        anchor.since.as_deref(),
        Some("2025-12-01T00:00:00.000Z"),
        "a failed import must not move the anchor to the retained boundary"
    );
    assert_eq!(anchor.cursor, None);
}

/// ADR #11 during snapshot recovery: the pull answers AnchorExpired
/// and the snapshot fetch itself answers ServerMigrated. The redirect
/// must be persisted (next cycle connects to the new server), the
/// stale anchor must NOT move (nothing was imported, so the gap is
/// not repaired), already-pushed local work stays synced, and the
/// cycle error must surface the failed recovery. The next tick then
/// retries recovery from the same stale anchor and completes it —
/// migration mid-recovery loses nothing.
#[tokio::test]
async fn http_harness_snapshot_server_migrated_persists_url_and_retains_anchor() {
    use crate::transport::{PushOutcome, SyncTransport};

    let db = http_harness_db(Some("2025-12-01T00:00:00.000Z"));
    enqueue_local(&db, "local-1");
    let (transport, script) = SyncTransport::scripted(
        vec![Ok(vec![PushOutcome::Accepted])],
        vec![
            Err(crate::SyncError::AnchorExpired {
                oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
            }),
            Err(crate::SyncError::AnchorExpired {
                oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
            }),
        ],
    );
    script.set_snapshot(Err(crate::SyncError::ServerMigrated {
        new_url: "https://migrated.scripted.invalid".into(),
    }));
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(script.snapshot_calls(), 1, "recovery fetches one snapshot");
    {
        let s = status.read().await;
        assert_eq!(s.last_pushed, 1, "the push before recovery still counts");
        assert_eq!(s.last_pulled, 0);
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("snapshot recovery fetch failed")),
            "migration during recovery surfaces as a failed recovery: {:?}",
            s.last_error
        );
    }
    {
        let conn = db.lock().await;
        assert_eq!(
            Settings::get_sync_server_url(&conn).unwrap().as_deref(),
            Some("https://migrated.scripted.invalid"),
            "the migration redirect from the snapshot fetch is persisted"
        );
        let anchor = Store::new(&conn).get_sync_pull_state().unwrap();
        assert_eq!(
            anchor.since.as_deref(),
            Some("2025-12-01T00:00:00.000Z"),
            "no snapshot was imported, so the stale anchor must not move"
        );
        let local_status: String = conn
            .query_row(
                "SELECT status FROM offline_queue WHERE id = 'local-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(local_status, "synced", "pushed work is not lost");
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM products WHERE sku = 'HTTP-SNAPSHOT'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "a migrated snapshot fetch imports nothing");
    }

    // Next tick (now configured for the migrated server): recovery
    // retries from the retained stale anchor and completes.
    script.set_snapshot(Ok(snapshot_fixture()));
    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(script.snapshot_calls(), 2);
    assert_eq!(
        script.pull_calls().as_slice(),
        [
            (Some("2025-12-01T00:00:00.000Z".to_string()), None),
            (Some("2025-12-01T00:00:00.000Z".to_string()), None),
        ],
        "both ticks pull from the stale anchor until recovery imports"
    );
    let s = status.read().await;
    assert!(
        s.last_error.is_none(),
        "completed recovery is a clean cycle: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("https://migrated.scripted.invalid"),
        "the migrated URL survives the completing tick"
    );
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "the anchor moves only once the snapshot actually imports"
    );
}

/// Read-phase failure through a whole tick: the offline queue table
/// is unreadable, so `read_config_and_pending` fails. The tick must
/// NOT look like a clean idle cycle — no push or pull may be
/// attempted against a config/queue state that could not be read,
/// the read error must surface on daemon status, and the pending
/// count must report unknown rather than a drained-looking 0. The
/// durable anchor and configured server are untouched, so the next
/// healthy tick resumes from exactly this state.
#[tokio::test]
async fn http_harness_read_phase_failure_surfaces_and_attempts_nothing() {
    use crate::transport::{PullResponse, PushOutcome, SyncTransport};

    let db = http_harness_db(Some("2026-01-01T00:00:00.000Z"));
    enqueue_local(&db, "local-1");
    {
        let conn = db.lock().await;
        conn.execute("DROP TABLE offline_queue", []).unwrap();
    }
    // Answers that WOULD succeed: any call into them is the failure.
    let (transport, script) = SyncTransport::scripted(
        vec![Ok(vec![PushOutcome::Accepted])],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert!(
        script.pushed_ids().is_empty(),
        "a failed read phase must not push"
    );
    assert!(
        script.pull_calls().is_empty(),
        "a failed read phase must not pull"
    );
    assert_eq!(script.snapshot_calls(), 0);
    let s = status.read().await;
    assert_eq!(s.last_pushed, 0);
    assert_eq!(s.last_pulled, 0);
    assert_eq!(
        s.pending_count, PENDING_COUNT_UNKNOWN,
        "an unreadable queue reports unknown depth, never a drained 0"
    );
    assert!(
        s.last_error
            .as_deref()
            .is_some_and(|e| e.contains("could not read the offline queue")),
        "the read failure surfaces on daemon status: {:?}",
        s.last_error
    );
    assert!(s.last_sync_at.is_some(), "the failed cycle still stamps");
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("http://scripted.invalid"),
        "config is untouched by a failed read"
    );
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "the durable anchor is untouched by a failed read"
    );
}

/// Decrypt-failure demotion in the licence ride-along: a stored key
/// that does not decrypt (a pre-encryption legacy plaintext install)
/// must still be presented as-is, so the terminal is not silently
/// denied its revocation notice. The scripted source now records
/// the presented credential — before that, every licence test ran
/// this fallback arm without asserting which key was sent.
#[tokio::test]
async fn licence_ride_along_decrypt_failure_falls_back_to_legacy_plaintext() {
    use kasirmu_core::settings::keys;
    let db = seed_db(|conn| {
        // Not valid ciphertext shape: decryption must fail.
        Settings::set(conn, "license.api_key", "legacy-plaintext-key!!!").unwrap();
        Settings::set(conn, keys::MACHINE_ID, "machine-1").unwrap();
        Settings::set(conn, keys::CRL_CHECKED_AT, &chrono::Utc::now().to_rfc3339()).unwrap();
    });
    let source = ScriptedLicenceSource::new(vec![Ok(licence_status("active", false))], vec![]);

    run_license_ride_along_with(&db, &source).await;

    assert_eq!(source.status_calls(), 1);
    assert_eq!(
        source.status_credentials(),
        vec![(
            "legacy-plaintext-key!!!".to_string(),
            "machine-1".to_string()
        )],
        "an undecryptable stored key is presented as legacy plaintext, not dropped or blanked"
    );
    assert_eq!(source.crl_calls(), 0, "fresh CRL stamp skips the poll");
}

/// Positive control for the demotion pin: a properly encrypted
/// stored key is decrypted before presentation — the ciphertext
/// itself must never be sent as the credential.
#[tokio::test]
async fn licence_ride_along_decrypts_stored_key_before_presenting() {
    use kasirmu_core::settings::keys;
    let encrypted = kasirmu_core::crypto::encrypt_api_key("real-key-123", "machine-1").unwrap();
    assert_ne!(encrypted, "real-key-123", "fixture is actually encrypted");
    let db = seed_db(|conn| {
        Settings::set(conn, "license.api_key", &encrypted).unwrap();
        Settings::set(conn, keys::MACHINE_ID, "machine-1").unwrap();
        Settings::set(conn, keys::CRL_CHECKED_AT, &chrono::Utc::now().to_rfc3339()).unwrap();
    });
    let source = ScriptedLicenceSource::new(vec![Ok(licence_status("active", false))], vec![]);

    run_license_ride_along_with(&db, &source).await;

    assert_eq!(
        source.status_credentials(),
        vec![("real-key-123".to_string(), "machine-1".to_string())],
        "the decrypted key is presented, never the stored ciphertext"
    );
}

/// A whitespace-only stored licence key is no licence activated
/// (the empty-value rule, one spelling over): the exact-empty
/// filter let it through, decryption failed, and the ride-along
/// presented the blank string as a legacy-plaintext credential
/// every tick. It must skip like an absent key — no status call,
/// no CRL poll.
#[tokio::test]
async fn licence_ride_along_whitespace_key_is_no_licence() {
    use kasirmu_core::settings::keys;
    let db = seed_db(|conn| {
        Settings::set(conn, "license.api_key", "   ").unwrap();
        Settings::set(conn, keys::MACHINE_ID, "machine-1").unwrap();
        // Stale CRL stamp: even a due poll must not fire.
        Settings::set(conn, keys::CRL_CHECKED_AT, "2026-01-01T00:00:00+00:00").unwrap();
    });
    let source = ScriptedLicenceSource::new(vec![Ok(licence_status("active", false))], vec![]);

    run_license_ride_along_with(&db, &source).await;

    assert_eq!(
        source.status_calls(),
        0,
        "a whitespace-only key must not be presented as a credential"
    );
    assert_eq!(source.crl_calls(), 0);
}

/// A whitespace-only licence tenant is no tenant (the empty-value
/// rule, one spelling over): it used to become the expected pull
/// tenant verbatim, so every pulled row "mismatched" and was
/// quarantined while the anchor advanced past it. The chain must
/// fall through to the queued work's tenant, a whitespace queued
/// tenant is likewise no signal, and a padded licence tenant means
/// the tenant it names.
#[test]
fn expected_tenant_whitespace_is_no_tenant() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = kasirmu_core::Store::new(&conn);
    conn.execute(
        "INSERT INTO offline_queue (id, action, payload, status, tenant_id, created_at)
         VALUES ('q1', 'test', '{}', 'pending', 'tenant-pending', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('license.tenant_id', '   ')",
        [],
    )
    .unwrap();
    assert_eq!(
        expected_tenant_for_pull(&store).as_deref(),
        Some("tenant-pending"),
        "a whitespace licence tenant falls through to the queue"
    );

    conn.execute(
        "UPDATE settings SET value = ' tenant-licensed ' WHERE key = 'license.tenant_id'",
        [],
    )
    .unwrap();
    assert_eq!(
        expected_tenant_for_pull(&store).as_deref(),
        Some("tenant-licensed"),
        "a padded licence tenant means the tenant it names"
    );

    conn.execute(
        "UPDATE settings SET value = '  ' WHERE key = 'license.tenant_id'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE offline_queue SET tenant_id = ' \t ' WHERE id = 'q1'",
        [],
    )
    .unwrap();
    assert_eq!(
        expected_tenant_for_pull(&store),
        None,
        "no usable signal anywhere is None, never a blank tenant"
    );
}

/// An empty pull page carrying a next_cursor is a garbled page (the
/// producer only emits a cursor when a full page overflowed). The
/// tick used to skip the apply/anchor block for empty pages, so the
/// anchor never moved, every cycle re-pulled the same empty page,
/// and the cycle reported clean — a silent pull livelock. It must
/// surface as an error with the anchor retained.
#[tokio::test]
async fn http_harness_empty_pull_page_with_cursor_surfaces_stall() {
    use crate::transport::{PullResponse, SyncTransport};

    let db = http_harness_db(Some("2026-01-01T00:00:00.000Z"));
    let (transport, _script) = SyncTransport::scripted(
        vec![],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: Some("2026-01-02T00:00:00.000Z|remote-9".into()),
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    let s = status.read().await;
    assert_eq!(s.last_pulled, 0);
    let err = s
        .last_error
        .as_deref()
        .expect("empty page with a cursor must surface, not report clean");
    assert!(
        err.contains("empty pull page"),
        "error names the stall: {err}"
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "anchor retained for retry"
    );
}

/// The non-empty twin of the empty-page stall above: a page that
/// hands back the very cursor it was fetched from. The engine and
/// the PG daemon both stop on a non-advancing cursor
/// (`cursor_stalled`), because the server would re-serve the same
/// page for ever; this lane pulls one page per tick, so it instead
/// persisted the repeated cursor and reported a clean cycle --
/// every later tick re-pulled the same page (receipts absorbing
/// the replay) while rows beyond it never arrived. The page still
/// applies and the anchor still advances exactly as on the other
/// lanes; the stall must surface instead of reading clean.
#[tokio::test]
async fn http_harness_non_advancing_cursor_surfaces_stall() {
    use crate::transport::{PullResponse, SyncTransport};

    let db = http_harness_db(Some("2026-01-01T00:00:00.000Z"));
    {
        let conn = db.lock().await;
        Store::new(&conn)
            .set_sync_pull_state(
                Some("2026-01-01T00:00:00.000Z"),
                Some("2026-01-01T00:00:00.000Z|remote-0"),
            )
            .unwrap();
    }
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![Ok(PullResponse {
            items: vec![stock_adjustment("remote-1", 10, "default")],
            next_cursor: Some("2026-01-01T00:00:00.000Z|remote-0".into()),
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        script.pull_calls(),
        vec![(
            Some("2026-01-01T00:00:00.000Z".to_string()),
            Some("2026-01-01T00:00:00.000Z|remote-0".to_string())
        )],
        "the page was fetched from the cursor it handed back"
    );
    let s = status.read().await;
    assert_eq!(s.last_pulled, 1);
    let err = s
        .last_error
        .as_deref()
        .expect("a non-advancing cursor must surface, not report clean");
    assert!(
        err.contains("non-advancing cursor"),
        "error names the stall: {err}"
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    let store = Store::new(&conn);
    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        60,
        "the page still applies, as on the engine and PG lanes"
    );
    let state = store.get_sync_pull_state().unwrap();
    assert_eq!(
        state.since.as_deref(),
        Some("2026-01-03T00:00:00.000Z"),
        "anchor advances to the page watermark"
    );
    assert_eq!(
        state.cursor.as_deref(),
        Some("2026-01-01T00:00:00.000Z|remote-0"),
        "the repeated cursor is what was persisted"
    );
}

/// The longer cycle across ticks: cursors advance A -> B -> A over
/// three ticks, never repeating the cursor just sent, so the
/// immediate-repeat guard alone reports clean every tick while the
/// pull re-serves applied pages for ever and rows beyond the cycle
/// never arrive. The engine and PG lanes stop this shape inside
/// one cycle (`cursor_revisited`); this lane pulls one page per
/// tick, so the regressing third cursor (A handed back after B was
/// sent) must surface the same stall.
#[tokio::test]
async fn http_harness_cursor_cycle_across_ticks_surfaces_stall() {
    use crate::transport::{PullResponse, PushOutcome, SyncTransport};

    let db = http_harness_db(Some("2026-01-01T00:00:00.000Z"));
    let cursor_a = "2026-01-02T00:00:00.000Z|remote-1";
    let cursor_b = "2026-01-03T00:00:00.000Z|remote-2";
    let (transport, script) = SyncTransport::scripted(
        vec![Ok(vec![PushOutcome::Accepted])],
        vec![
            Ok(PullResponse {
                items: vec![stock_adjustment("remote-1", 10, "default")],
                next_cursor: Some(cursor_a.into()),
            }),
            Ok(PullResponse {
                items: vec![stock_adjustment("remote-2", 5, "default")],
                next_cursor: Some(cursor_b.into()),
            }),
            Ok(PullResponse {
                items: vec![stock_adjustment("remote-1", 10, "default")],
                next_cursor: Some(cursor_a.into()),
            }),
        ],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;
    assert!(
        status.read().await.last_error.is_none(),
        "first page advancing to A reports clean"
    );
    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;
    assert!(
        status.read().await.last_error.is_none(),
        "second page advancing A -> B reports clean"
    );
    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        script.pull_calls().len(),
        3,
        "one page per tick, three ticks"
    );
    let s = status.read().await;
    let err = s
        .last_error
        .as_deref()
        .expect("a cursor cycling back across ticks must surface, not report clean");
    assert!(
        err.contains("non-advancing cursor"),
        "error names the stall: {err}"
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Store::new(&conn).get_stock("prod-coffee").unwrap(),
        65,
        "the replayed page item applied exactly once"
    );
}

/// Control for the stall surface above: a page whose cursor
/// ADVANCES past the one it was fetched from is ordinary
/// pagination -- it applies, persists the new cursor, and reports
/// clean. The guard names a repeated cursor, not any cursor.
#[tokio::test]
async fn http_harness_advancing_cursor_reports_clean() {
    use crate::transport::{PullResponse, SyncTransport};

    let db = http_harness_db(Some("2026-01-01T00:00:00.000Z"));
    {
        let conn = db.lock().await;
        Store::new(&conn)
            .set_sync_pull_state(
                Some("2026-01-01T00:00:00.000Z"),
                Some("2026-01-01T00:00:00.000Z|remote-0"),
            )
            .unwrap();
    }
    let (transport, _script) = SyncTransport::scripted(
        vec![],
        vec![Ok(PullResponse {
            items: vec![stock_adjustment("remote-1", 10, "default")],
            next_cursor: Some("2026-01-03T00:00:00.000Z|remote-1".into()),
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    let s = status.read().await;
    assert_eq!(s.last_pulled, 1);
    assert!(
        s.last_error.is_none(),
        "an advancing cursor is a clean cycle: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    let state = Store::new(&conn).get_sync_pull_state().unwrap();
    assert_eq!(
        state.cursor.as_deref(),
        Some("2026-01-03T00:00:00.000Z|remote-1"),
        "the advanced cursor persists for the next tick"
    );
}

/// Fail-closed transport construction, both phases: a configured API
/// key carrying whitespace is not a credential, so `try_new` refuses
/// and the tick must surface that as the cycle error — never fall
/// back to an unauthenticated client, never report a clean cycle,
/// and leave the backlog and the pull anchor exactly where they
/// were. Runs WITHOUT the scripted override: the production
/// construction path is the subject. The server URL is unroutable,
/// so any attempted request would surface as a transport error
/// instead and fail the error-shape assertion.
#[tokio::test]
async fn http_tick_with_unusable_api_key_fails_closed_in_both_phases() {
    // Push phase (pending item present) and pull-only phase (empty
    // queue): each constructs its own transport, each must refuse.
    for with_pending in [true, false] {
        let conn = seeded_store();
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, "http://scripted.invalid").unwrap();
        Settings::set_sync_api_key(&conn, "bad key with spaces").unwrap();
        Store::new(&conn)
            .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
            .unwrap();
        let db = Arc::new(Mutex::new(conn));
        if with_pending {
            enqueue_local(&db, "local-bad-key-1");
        }
        let status = harness_status().await;

        run_tick_with_transport_override(&db, &status, &noop_sink(), None).await;

        let s = status.read().await;
        let err = s
            .last_error
            .as_deref()
            .expect("construction failure must surface, not report clean");
        assert!(
            err.contains("transport construction failed") && err.contains("api_key"),
            "error names the construction refusal (pending={with_pending}): {err}"
        );
        assert_eq!(s.last_pushed, 0, "nothing pushed (pending={with_pending})");
        assert_eq!(s.last_pulled, 0, "nothing pulled (pending={with_pending})");
        assert_eq!(
            s.pending_count,
            i64::from(with_pending),
            "backlog untouched (pending={with_pending})"
        );
        drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        let conn = db.lock().await;
        assert_eq!(
            Store::new(&conn)
                .get_sync_pull_state()
                .unwrap()
                .since
                .as_deref(),
            Some("2026-01-01T00:00:00.000Z"),
            "anchor retained (pending={with_pending})"
        );
        if with_pending {
            let local_status: String = conn
                .query_row(
                    "SELECT status FROM offline_queue WHERE id = 'local-bad-key-1'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(local_status, "pending", "item stays queued for a fixed key");
        }
    }
}

/// Push-outcome arms on the HTTP lane (the PG lane pins its mirror):
/// Accepted and duplicate-id replay both land `synced` — the server
/// already holds the duplicate, so marking it failed would strand a
/// landed mutation in a terminal state — while a genuine rejection
/// lands `failed`. One tick, three items, outcomes in queue order.
#[tokio::test]
async fn http_harness_push_outcomes_duplicate_replay_syncs_genuine_rejection_fails() {
    use crate::transport::{PullResponse, PushOutcome, SyncTransport};

    let db = http_harness_db(None);
    enqueue_local(&db, "local-a-accepted");
    enqueue_local(&db, "local-b-duplicate");
    enqueue_local(&db, "local-c-rejected");
    let (transport, script) = SyncTransport::scripted(
        vec![Ok(vec![
            PushOutcome::Accepted,
            PushOutcome::Rejected {
                reason: format!(
                    "{}local-b-duplicate",
                    kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX
                ),
            },
            PushOutcome::Rejected {
                reason: "validation: total_minor must be positive".into(),
            },
        ])],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        script.pushed_ids(),
        vec![
            "local-a-accepted".to_string(),
            "local-b-duplicate".to_string(),
            "local-c-rejected".to_string()
        ],
        "outcomes apply in queue order"
    );
    let s = status.read().await;
    assert_eq!(s.pending_count, 0, "every outcome is terminal for its row");
    assert!(
        s.last_error.is_none(),
        "rejections are outcomes, not a cycle error: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    for (id, expected) in [
        ("local-a-accepted", "synced"),
        ("local-b-duplicate", "synced"),
        ("local-c-rejected", "failed"),
    ] {
        let row_status: String = conn
            .query_row(
                "SELECT status FROM offline_queue WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(row_status, expected, "{id} must land {expected}");
    }
}

/// ADR #6 on the HTTP lane: a page carrying a stock movement whose
/// summary rebuild fails must retain the pull anchor and surface
/// the failure — advancing would strand a stale `stock_summary`
/// behind an anchor that never re-fetches the movement. The ledger
/// row itself landed (receipted, so the retry replay is a no-op);
/// only the derived cache and the anchor wait for the retry. The
/// PG mirror is pinned in pg_daemon_tests; this is the SQLite
/// `apply_pulled_page` arm.
#[test]
fn apply_pulled_page_rebuild_failure_retains_anchor_and_surfaces() {
    let conn = seeded_store();
    let store = Store::new(&conn);
    store
        .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
        .unwrap();
    conn.execute_batch("DROP TABLE stock_summary").unwrap();
    let mut movement = OfflineQueueItem::new(
        "stock.movement",
        r#"{"id":"sm-rebuild-1","item_id":"prod-coffee","delta":5,"reason":null,"source_terminal_id":null,"source_user_id":null,"store_id":"store-b","created_at":"2026-01-03T00:00:00.000Z"}"#,
    );
    movement.id = "remote-rebuild-1".into();
    movement.created_at = "2026-01-03T00:00:00.000Z".into();
    let page = [movement];
    let mut events = Vec::new();

    let err = apply_pulled_page(
        &store,
        &page,
        Some("2026-01-01T00:00:00.000Z"),
        None,
        None,
        None,
        &mut events,
    );

    assert!(
        err.as_deref()
            .is_some_and(|e| e.contains("rebuild stock summary")),
        "the rebuild failure must surface as the page error, got {err:?}"
    );
    assert_eq!(
        store.get_sync_pull_state().unwrap().since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "a failed rebuild retains the anchor for the retry"
    );
    let movements: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |row| row.get(0))
        .unwrap();
    assert_eq!(movements, 1, "the movement ledger row landed exactly once");
    assert!(events.is_empty());
}

/// SYNC-01: when the page applies but persisting the new anchor
/// fails, the failure must surface as the page error — reporting a
/// clean cycle would tell the operator the pull position is durable
/// when the next cycle will re-fetch (and receipt-skip) the page.
/// The applied mutation stays; only the anchor write is owed.
#[test]
fn apply_pulled_page_anchor_persist_failure_surfaces() {
    let conn = seeded_store();
    let store = Store::new(&conn);
    conn.execute_batch("DROP TABLE sync_pull_state").unwrap();
    let page = [stock_adjustment("remote-persist-1", 10, "default")];
    let mut events = Vec::new();

    let err = apply_pulled_page(&store, &page, None, None, None, None, &mut events);

    assert!(
        err.as_deref()
            .is_some_and(|e| e.contains("persist sync pull anchor")),
        "the anchor-persist failure must surface, got {err:?}"
    );
    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        60,
        "the page mutation itself applied"
    );
    assert!(events.is_empty());
}

// ── ADR #11 migration refusal matrix (direct pins) ────────────
//
// The daemon-level tests pin the refusal end to end for cross-domain
// and plain-http targets, but the guard's own arms — unparseable
// either end, a hostless target, plain http inside the same
// registrable domain, and the https-to-http loopback downgrade —
// were unexecuted. This write decides where the bearer credential
// and the terminal-secret refresh go next, so every refusal arm
// needs a pin that fails if the arm is dropped, plus the accepts
// that prove legitimate moves still pass.

#[test]
fn migration_refusal_names_each_refused_shape() {
    // A configured URL that no longer parses cannot anchor a
    // same-domain comparison, so nothing may move away from it.
    assert_eq!(
        migration_refusal("not a url", "https://sync.kasir.mu"),
        Some("current server URL does not parse")
    );
    assert_eq!(
        migration_refusal("https://sync.kasir.mu", "not a url"),
        Some("migration target does not parse")
    );
    // A hostless target (file:, data:) parses but names no server.
    assert_eq!(
        migration_refusal("https://sync.kasir.mu", "file:///etc/passwd"),
        Some("migration target has no host")
    );
    // Plain http inside the SAME registrable domain is still
    // refused: same-domain is not a cleartext licence.
    assert_eq!(
        migration_refusal("http://sync.kasir.mu", "http://api.kasir.mu"),
        Some("migration target is not https")
    );
    // Loopback-to-loopback http is the development exception, but
    // it never licenses an https-to-http downgrade.
    assert_eq!(
        migration_refusal("https://127.0.0.1:8443", "http://127.0.0.1:8080"),
        Some("https-to-http downgrade")
    );
}

#[test]
fn migration_refusal_accepts_legitimate_moves() {
    // Same registrable domain over https, subdomain to subdomain.
    assert_eq!(
        migration_refusal("https://sync.kasir.mu", "https://api.kasir.mu"),
        None
    );
    // The loopback development pair over http.
    assert_eq!(
        migration_refusal("http://127.0.0.1:8080", "http://localhost:9090"),
        None
    );
    // Upgrading the loopback pair to https.
    assert_eq!(
        migration_refusal("http://localhost:8080", "https://localhost:8443"),
        None
    );
}

/// A blank target and a redirect with no configured server to
/// migrate FROM both keep the configuration untouched: persisting
/// either would silently disable or invent sync.
#[tokio::test]
async fn persist_migration_url_keeps_config_on_blank_or_unconfigured() {
    let db = seed_db(|conn| {
        Settings::set_sync_server_url(conn, "https://sync.kasir.mu").unwrap();
    });
    persist_migration_url(&db, "   ").await;
    let conn = db.lock().await;
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap().as_deref(),
        Some("https://sync.kasir.mu"),
        "a blank migration target must keep the configured server"
    );
    drop(conn);

    let unconfigured = seed_db(|_| {});
    persist_migration_url(&unconfigured, "https://api.kasir.mu").await;
    let conn = unconfigured.lock().await;
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap(),
        None,
        "a redirect with no configured server must not invent one"
    );
}

/// A mint that answers 200 with a garbled token value (blank,
/// whitespace/control-bearing, or padded) has not minted a usable
/// credential: the transport construction gate refuses every one of
/// those shapes, so persisting it would overwrite the stored key
/// with a value no later cycle can present — and reporting the
/// refresh as successful would retry (or, for a blank value, push
/// unauthenticated) on top of the loss. The refresh must fail
/// closed exactly like a refused mint: stored key untouched, no
/// retry push, item queued, failure surfaced.
#[tokio::test]
async fn http_harness_garbled_minted_token_keeps_the_stored_key() {
    use crate::transport::{PullResponse, SyncTransport};

    for garbled in ["", "   ", "fresh key", "fresh\tkey", " fresh-test-key"] {
        let (server_url, mock) = spawn_auth_mock_server().await;
        *mock.token_value.lock().unwrap() = Some(garbled.to_string());
        let db = auth_harness_db(&server_url);
        enqueue_local(&db, "local-1");
        let (transport, _script) = SyncTransport::scripted(
            vec![Err(crate::SyncError::AuthExpired)],
            vec![Ok(PullResponse {
                items: vec![],
                next_cursor: None,
            })],
        );
        let status = harness_status().await;

        run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

        assert_eq!(
            mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "exactly one refresh mint for garbled token {garbled:?}"
        );
        assert!(
            mock.push_auth.lock().unwrap().is_empty(),
            "no retry push may ride a garbled minted token {garbled:?}"
        );
        let s = status.read().await;
        assert_eq!(s.last_pushed, 0, "garbled token {garbled:?} pushes nothing");
        assert_eq!(
            s.pending_count, 1,
            "the item stays queued for garbled token {garbled:?}"
        );
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("token refresh failed")),
            "the refresh failure surfaces for garbled token {garbled:?}: {:?}",
            s.last_error
        );
        drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        let conn = db.lock().await;
        assert_eq!(
            Settings::get_sync_api_key(&conn).unwrap().as_deref(),
            Some("stale-test-key"),
            "a garbled minted token {garbled:?} must not overwrite the stored key"
        );
    }
}

/// Pull-side 401 whose refresh mint is refused: the failure must
/// surface as a refresh failure (not the deferred-recovery message
/// a successful mint earns), the durable anchor and the stored key
/// must stay exactly as they were, and the next cycle must attempt
/// the mint again rather than wedging silently on the stale key.
#[tokio::test]
async fn http_harness_pull_auth_expired_refresh_failure_retains_anchor_and_key() {
    use crate::transport::SyncTransport;

    let (server_url, mock) = spawn_auth_mock_server().await;
    mock.token_reject
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let db = auth_harness_db(&server_url);
    {
        let conn = db.lock().await;
        Store::new(&conn)
            .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
            .unwrap();
    }
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![
            Err(crate::SyncError::AuthExpired),
            Err(crate::SyncError::AuthExpired),
        ],
    );
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the pull 401 attempts exactly one refresh mint"
    );
    {
        let s = status.read().await;
        assert_eq!(s.last_pulled, 0);
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("pull rejected (401) and token refresh failed")),
            "a refused mint surfaces as a refresh failure, not deferred recovery: {:?}",
            s.last_error
        );
    }
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        assert_eq!(store.get_stock("prod-coffee").unwrap(), 50);
        assert_eq!(
            store.get_sync_pull_state().unwrap().since.as_deref(),
            Some("2026-01-01T00:00:00.000Z"),
            "a pull rejected with a failed refresh must not move the anchor"
        );
        assert_eq!(
            Settings::get_sync_api_key(&conn).unwrap().as_deref(),
            Some("stale-test-key"),
            "a refused mint must not overwrite the stored key"
        );
    }

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;
    assert_eq!(
        script.pull_calls().len(),
        2,
        "the next cycle pulls again from the retained anchor"
    );
    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "the next cycle retries the mint instead of wedging on the stale key"
    );
}

/// Snapshot-side 401 whose refresh mint is refused: recovery must
/// stop before any retry fetch, import nothing, keep the stale
/// anchor and stored key, and say the refresh failed — retrying
/// with the stale key, or moving the anchor, would claim the
/// pruned gap was repaired when it was not.
#[tokio::test]
async fn http_harness_snapshot_auth_expired_refresh_failure_imports_nothing() {
    use crate::transport::SyncTransport;

    let (server_url, mock) = spawn_auth_mock_server().await;
    mock.token_reject
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let db = auth_harness_db(&server_url);
    {
        let conn = db.lock().await;
        Store::new(&conn)
            .set_sync_pull_state(Some("2025-12-01T00:00:00.000Z"), None)
            .unwrap();
    }
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![Err(crate::SyncError::AnchorExpired {
            oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
        })],
    );
    script.set_snapshot(Err(crate::SyncError::AuthExpired));
    let status = harness_status().await;

    run_tick_with_transport_override(&db, &status, &noop_sink(), Some(&transport)).await;

    assert_eq!(script.snapshot_calls(), 1, "snapshot attempted once");
    assert_eq!(
        mock.token_hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "exactly one refresh mint for the expired snapshot fetch"
    );
    assert!(
        mock.snapshot_auth.lock().unwrap().is_empty(),
        "no retry snapshot may ride the stale key after a refused mint"
    );
    let s = status.read().await;
    assert_eq!(s.last_pulled, 0);
    assert!(
        s.last_error.as_deref().is_some_and(|e| {
            e.contains("snapshot recovery fetch failed: 401 and token refresh failed")
        }),
        "the refresh failure surfaces as the recovery error: {:?}",
        s.last_error
    );
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2025-12-01T00:00:00.000Z"),
        "nothing was imported, so the stale anchor must not move"
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap().as_deref(),
        Some("stale-test-key"),
        "a refused mint must not overwrite the stored key"
    );
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'HTTP-SNAPSHOT'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "a failed refresh imports nothing");
}

// ── pull_enabled seam ────────────────────────────────────────────

/// Push-only tick: with `pull_enabled: false` the push phase runs
/// exactly as before and the pull phase is skipped entirely — no
/// pull request, no pull error even though the scripted pull would
/// fail, `last_pulled` 0, and the durable anchor untouched. The
/// scripted pull error is the mutation catch: a tick that attempted
/// the pull would both record the call and surface the error.
#[tokio::test]
async fn a_pull_disabled_tick_pushes_and_never_attempts_pull() {
    use crate::transport::{PushOutcome, SyncTransport};

    let db = http_harness_db(Some("2026-01-01T00:00:00.000Z"));
    enqueue_local(&db, "local-push-only-1");
    let (transport, script) = SyncTransport::scripted(
        vec![Ok(vec![PushOutcome::Accepted])],
        vec![Err(crate::SyncError::Transport(
            "pull must not be attempted".into(),
        ))],
    );
    let status = harness_status().await;

    run_tick_inner(
        &db,
        &status,
        &noop_sink(),
        TickOptions {
            pull_enabled: false,
        },
        Some(&transport),
    )
    .await;

    assert_eq!(
        script.pushed_ids(),
        vec!["local-push-only-1".to_string()],
        "the push phase still runs"
    );
    assert!(
        script.pull_calls().is_empty(),
        "pull disabled: no pull attempted"
    );
    assert_eq!(script.snapshot_calls(), 0, "no snapshot recovery either");
    let s = status.read().await;
    assert_eq!(s.last_pushed, 1);
    assert_eq!(s.last_pulled, 0, "a skipped pull reports zero pulled");
    assert!(
        s.last_error.is_none(),
        "a skipped pull contributes no error: {:?}",
        s.last_error
    );
    assert_eq!(s.pending_count, 0, "the pushed item drained");
    drop(s); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let conn = db.lock().await;
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "a skipped pull must not move the durable anchor"
    );
    let local_status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'local-push-only-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(local_status, "synced");
}

/// The default options keep pull enabled: the same harness tick with
/// `TickOptions::default()` attempts the pull. Pins the
/// backward-compatible default at the tick seam, not just on the
/// daemon builder.
#[tokio::test]
async fn default_tick_options_still_pull() {
    use crate::transport::{PullResponse, SyncTransport};

    assert!(TickOptions::default().pull_enabled);
    let db = http_harness_db(None);
    let (transport, script) = SyncTransport::scripted(
        vec![],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = harness_status().await;

    run_tick_inner(
        &db,
        &status,
        &noop_sink(),
        TickOptions::default(),
        Some(&transport),
    )
    .await;

    assert_eq!(script.pull_calls(), vec![(None, None)], "default pulls");
    let s = status.read().await;
    assert_eq!(s.last_pulled, 0);
    assert!(s.last_error.is_none(), "clean cycle: {:?}", s.last_error);
}
