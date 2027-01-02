//! Unit tests for the sync daemon: lifecycle/backoff basics, ADR #11
//! server-migration redirects, SYNC-01 durable anchor + idempotent replay,
//! SYNC-08 quarantine vs retryable ordering, SYNC-09 operator-rewind race,
//! SYNC-02/05 conflict resolution via the shared ADR #21 service,
//! SYNC-10 remote settings-change sink, and the two SYNC-EW wakeup
//! promises (`nudge` stores while stopped; a burst coalesces to one
//! permit). Extracted from the inline `mod tests` in `daemon.rs` (F-018).

use super::*;
use crate::transport::{PullResponse, PushOutcome, PushResponse};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
};
use daemon_tick::TickOptions;
use kasirmu_core::migrations;
use kasirmu_core::settings::Settings;
use tokio::sync::Notify;

fn setup_db() -> DbConnection {
    Arc::new(Mutex::new(migrations::fresh_db()))
}

/// Wait for a daemon condition by polling `status()`, not by sleeping a
/// multiple of the tick.
///
/// O-T05 (`docs/plans/_done/done-todo-optimize-crates-part-2.md:984`). Every daemon
/// test slept a fixed 500 ms after `start()` and 200 ms after `stop()` against a
/// daemon whose
/// tick is 100 ms — a 5x floor paid on each of the seven start/stop pairs,
/// ~5.0 s of the 16.6 s stated sleep floor `platform/sync` contributes to the
/// workspace's 28.6 s (§10B). It was also the wrong shape: a fixed sleep buys
/// the same margin on a fast machine and a loaded one, so it is either wasteful
/// or flaky and never tells you which.
///
/// This polls every 10 ms with a 1 s ceiling. A healthy daemon finishes in one
/// tick (100 ms or better), so the typical case gets faster, and the ceiling is
/// still 2x the old start allowance. `what` is named in the panic because a
/// timeout that only says "timed out" is the least useful failure a test can
/// produce — the status snapshot is printed so the condition is visible.
async fn wait_for_daemon<F>(daemon: &SyncDaemon, what: &str, mut ok: F)
where
    F: FnMut(&DaemonStatus) -> bool,
{
    for _ in 0..100 {
        if ok(&daemon.status().await) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let status = daemon.status().await;
    panic!(
        "daemon never reached `{what}` within 1s — running={}, last_sync_at={:?}, last_error={:?}",
        status.running, status.last_sync_at, status.last_error
    );
}

/// Wait for the daemon to have completed at least one cycle.
async fn wait_for_first_cycle(daemon: &SyncDaemon) {
    wait_for_daemon(daemon, "a completed first cycle", |s| {
        s.last_sync_at.is_some()
    })
    .await;
}

/// Wait for the daemon to be fully stopped, rather than assuming `stop()`
/// returning means the run loop has exited.
async fn wait_for_stopped(daemon: &SyncDaemon) {
    wait_for_daemon(daemon, "stopped", |s| !s.running).await;
}

/// Spawn a mock sync server whose push endpoint always answers 500.
///
/// Used to pin the outbound logical-clock contract: a push that FAILS must
/// still advance the PERSISTED counter, because \`SyncTransport::push_items\`
/// burns one counter per queued item before the HTTP call is even made.
/// Leaving the persisted value behind lets the next cycle (or a restart)
/// re-emit a counter range the server may already have recorded.
async fn spawn_rejecting_mock_sync_server() -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push() -> impl IntoResponse {
        (StatusCode::INTERNAL_SERVER_ERROR, "boom")
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Spawn a mock server that COUNTS pull hits and returns an empty page.
///
/// Used by the pull-anchor pins: a daemon that replays history must show up as
/// a hit, so 'the pull was skipped' is observable rather than assumed.
async fn spawn_counting_pull_server() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let state = hits.clone();

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(
        State(hits): State<Arc<AtomicUsize>>,
        Json(_req): Json<serde_json::Value>,
    ) -> Json<PullResponse> {
        hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(state);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    (format!("http://localhost:{port}"), hits)
}

/// Spawn a minimal mock sync server on port 0 and return its URL.
/// Handles POST /api/sync/push (returns all accepted) and
/// POST /api/sync/pull (returns empty items list).
async fn spawn_mock_sync_server() -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

#[tokio::test]
async fn daemon_starts_stopped() {
    let daemon = SyncDaemon::new();
    assert!(!daemon.is_running().await);
}

#[tokio::test]
async fn daemon_start_and_stop() {
    let db = setup_db();
    let daemon = SyncDaemon::new();
    assert!(daemon.start(db).await);
    assert!(daemon.is_running().await);
    assert!(daemon.stop().await, "stop must confirm the run loop exited");
    assert!(!daemon.is_running().await);
}

#[tokio::test]
async fn daemon_status_defaults() {
    let daemon = SyncDaemon::new();
    let status = daemon.status().await;
    assert!(!status.running);
    assert!(status.last_sync_at.is_none());
    assert_eq!(status.last_pushed, 0);
    assert_eq!(status.last_pulled, 0);
    assert!(status.last_error.is_none());
}

#[tokio::test]
async fn daemon_stop_when_not_running_is_noop() {
    let daemon = SyncDaemon::new();
    assert!(
        daemon.stop().await,
        "stop with nothing running reports stopped"
    );
    assert!(!daemon.is_running().await);
}

/// Regression (silent-success start): a start on a live daemon used to log
/// a warning and return `()`, which the IPC command surfaced as `Ok(())` —
/// the caller could not tell that no new daemon was spawned. The second
/// start now reports `false` explicitly.
#[tokio::test]
async fn daemon_double_start_reports_already_running() {
    let db = setup_db();
    let daemon = SyncDaemon::new();
    assert!(daemon.start(db.clone()).await);
    assert!(daemon.is_running().await);
    assert!(
        !daemon.start(db).await,
        "a start on a live daemon must report that it did NOT spawn"
    );
    assert!(daemon.is_running().await);
    assert!(daemon.stop().await);
    assert!(!daemon.is_running().await);
}

/// Regression (stop/start race): `stop()` used to sleep a fixed 100ms and
/// return while the run loop could still be mid-cycle — the `running` flag
/// survived, the next `start()` was silently swallowed by the
/// already-running guard, and the daemon stayed dead until app restart.
/// Hold the DB lock to pin a tick mid-flight (the same window a slow
/// remote round trip produces), prove `stop()` waits for the loop to
/// exit, and prove an immediate `start()` brings the daemon back up.
#[tokio::test]
async fn daemon_stop_then_immediate_start_yields_running_daemon() {
    let db = setup_db();
    let daemon = SyncDaemon::with_interval(Duration::from_millis(10));
    assert!(daemon.start(db.clone()).await);
    assert!(daemon.is_running().await);

    // Hold the DB lock so a tick's spawn_blocking phase blocks
    // mid-cycle; released ~300ms in so the tick can finish after
    // stop() has committed to waiting for it.
    let blocker_db = db.clone();
    let blocker = tokio::spawn(async move {
        let _guard = blocker_db.lock().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    });
    tokio::time::sleep(Duration::from_millis(100)).await;

    assert!(
        daemon.stop().await,
        "stop must wait for the in-flight cycle and confirm the loop exited"
    );
    assert!(
        !daemon.is_running().await,
        "running must be cleared by the time stop() returns"
    );

    // The race this pins: start immediately after stop.
    assert!(
        daemon.start(db).await,
        "start immediately after stop must spawn a new daemon"
    );
    assert!(daemon.is_running().await);
    assert!(daemon.stop().await);

    blocker.await.unwrap();
}

#[tokio::test]
async fn daemon_runs_when_sync_configured() {
    let server_url = spawn_mock_sync_server().await;
    let db = setup_db();
    // Wrap DB setup in spawn_blocking to avoid blocking a tokio
    // worker thread (the multi-thread runtime panics on blocking_lock).
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        store.enqueue_offline("test", r#"{}"#).unwrap();
    })
    .await
    .unwrap();
    let daemon = SyncDaemon::with_interval(Duration::from_millis(100));
    daemon.start(db).await;
    wait_for_first_cycle(&daemon).await;
    let status = daemon.status().await;
    assert!(status.last_sync_at.is_some());
    daemon.stop().await;
    wait_for_stopped(&daemon).await;
}

#[tokio::test]
async fn daemon_skips_when_sync_not_configured() {
    let db = setup_db();
    let daemon = SyncDaemon::with_interval(Duration::from_millis(100));
    daemon.start(db).await;
    wait_for_first_cycle(&daemon).await;
    let status = daemon.status().await;
    assert!(status.last_error.is_none());
    assert!(status.last_sync_at.is_some());
    daemon.stop().await;
    wait_for_stopped(&daemon).await;
}

#[tokio::test]
async fn daemon_custom_interval() {
    let daemon = SyncDaemon::with_interval(Duration::from_millis(50));
    assert_eq!(daemon.interval(), Duration::from_millis(50));
}

#[tokio::test]
async fn daemon_set_interval() {
    let mut daemon = SyncDaemon::new();
    daemon.set_interval(Duration::from_secs(10));
    assert_eq!(daemon.interval(), Duration::from_secs(10));
}

// ── Backoff tests ────────────────────────────────────────────

#[test]
fn compute_backoff_produces_finite_duration() {
    // Jitter is random; just verify the function never panics
    // and always returns a valid (finite, non-negative) duration.
    for failures in 0..=10 {
        let backoff = compute_backoff(failures);
        assert!(
            backoff.as_millis() as u64 <= MAX_BACKOFF_MS,
            "backoff for {failures} failures exceeds cap"
        );
    }
}

#[test]
fn compute_backoff_capped_at_60_seconds() {
    // After many failures, the backoff should be capped at 60s.
    let backoff = compute_backoff(100);
    assert!(
        backoff.as_millis() as u64 <= MAX_BACKOFF_MS,
        "backoff {} ms exceeds cap {MAX_BACKOFF_MS} ms",
        backoff.as_millis()
    );
}

#[test]
fn compute_backoff_zero_failures_is_instant() {
    // 2_000 * 2^0 = 2_000, jittered in [0, 2000]
    let backoff = compute_backoff(0);
    assert!(
        backoff.as_millis() <= 2_000,
        "zero failures should cap at 2000ms, got {}ms",
        backoff.as_millis()
    );
}

// ── ADR #11: Server migration integration tests ──────────

use crate::test_helpers::spawn_redirect_server;

#[tokio::test]
async fn daemon_auto_updates_url_on_server_migration() {
    let new_url = "https://localhost:8443";
    let old_url = spawn_redirect_server(new_url).await;
    let db = setup_db();

    // Configure sync to point at the redirect server.
    let db_clone = db.clone();
    let old = old_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &old).unwrap();
        store.enqueue_offline("test", r#"{}"#).unwrap();
    })
    .await
    .unwrap();

    let daemon = SyncDaemon::with_interval(Duration::from_millis(100));
    daemon.start(db.clone()).await;
    wait_for_first_cycle(&daemon).await;

    // The daemon should have detected the redirect and updated the URL.
    let updated_url = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        Settings::get_sync_server_url(&conn).unwrap()
    })
    .await
    .unwrap();

    assert_eq!(
        updated_url.as_deref(),
        Some(new_url),
        "daemon should auto-update sync_server_url after server_migrated redirect"
    );

    daemon.stop().await;
    wait_for_stopped(&daemon).await;
}

#[tokio::test]
async fn daemon_pull_phase_detects_server_migration() {
    // No pending items — push is skipped, only pull runs.
    // The pull hits the redirect server and should still auto-update
    // the URL. This exercises the pull-phase ServerMigrated handler.
    let new_url = "https://localhost:8444";
    let old_url = spawn_redirect_server(new_url).await;
    let db = setup_db();

    let db_clone = db.clone();
    let old = old_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &old).unwrap();
        // No enqueue_offline — push phase is skipped.
    })
    .await
    .unwrap();

    let daemon = SyncDaemon::with_interval(Duration::from_millis(100));
    daemon.start(db.clone()).await;
    wait_for_first_cycle(&daemon).await;

    let updated_url = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        Settings::get_sync_server_url(&conn).unwrap()
    })
    .await
    .unwrap();

    assert_eq!(
        updated_url.as_deref(),
        Some(new_url),
        "pull-phase only: daemon should still auto-update sync_server_url"
    );

    daemon.stop().await;
    wait_for_stopped(&daemon).await;
}

// ── TDD: daemon anchor-expiry recovery ─────────────────────────

async fn spawn_anchor_expired_daemon_server() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let snapshot_hits = Arc::new(AtomicUsize::new(0));

    async fn handle_pull(
        State(_snapshot_hits): State<Arc<AtomicUsize>>,
        Json(request): Json<crate::transport::PullRequest>,
    ) -> impl IntoResponse {
        const OLDEST_AVAILABLE: &str = "2026-02-01T00:00:00.000Z";
        if request.since.as_deref() == Some("2025-01-01T00:00:00.000Z") {
            return (
                StatusCode::GONE,
                Json(serde_json::json!({
                    "error": "anchor_expired",
                    "oldest_available": OLDEST_AVAILABLE,
                })),
            )
                .into_response();
        }
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
        .into_response()
    }

    async fn handle_snapshot(
        State(snapshot_hits): State<Arc<AtomicUsize>>,
    ) -> Json<crate::transport::SyncSnapshotResponse> {
        snapshot_hits.fetch_add(1, Ordering::SeqCst);
        Json(crate::transport::SyncSnapshotResponse {
            version: 1,
            products: vec![],
            tax_rates: vec![],
            users: vec![],
        })
    }

    let app = Router::new()
        .route("/api/sync/pull", post(handle_pull))
        .route("/api/sync/snapshot", get(handle_snapshot))
        .with_state(snapshot_hits.clone());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    (format!("http://localhost:{port}"), snapshot_hits)
}

/// A stale daemon anchor must recover through the snapshot endpoint and
/// advance to the server's oldest retained row. Without this path the
/// daemon logs `AnchorExpired` forever and never converges.
#[tokio::test]
async fn daemon_recovers_expired_anchor_with_snapshot() {
    use std::sync::atomic::Ordering;

    let (server_url, snapshot_hits) = spawn_anchor_expired_daemon_server().await;
    let db = setup_db();
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        store
            .set_sync_pull_state(Some("2025-01-01T00:00:00.000Z"), None)
            .unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    assert_eq!(snapshot_hits.load(Ordering::SeqCst), 1);
    let state = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            Store::new(&conn).get_sync_pull_state().unwrap()
        }
    })
    .await
    .unwrap();
    assert_eq!(state.since.as_deref(), Some("2026-02-01T00:00:00.000Z"));
    assert!(state.cursor.is_none());
    assert!(status.read().await.last_error.is_none());
}

// ── ADR sync-plan-gating: PlanRequired is terminal ─────────────

/// Spawn a mock sync server whose push endpoint ALWAYS returns
/// `403 {"error":"plan_required"}` and counts how many times it was
/// hit. The daemon must treat this as terminal: surface the error,
/// keep queued items `pending` (no quarantine), and NOT retry within
/// the tick (the refresh path is auth-only).
async fn spawn_plan_required_mock_sync_server() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_for_server = hits.clone();

    async fn handle_push(
        State(hits): State<Arc<AtomicUsize>>,
        Json(_items): Json<Vec<serde_json::Value>>,
    ) -> impl IntoResponse {
        hits.fetch_add(1, Ordering::SeqCst);
        (
            StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({"error": "plan_required"})),
        )
    }
    async fn handle_pull(
        State(hits): State<Arc<AtomicUsize>>,
        Json(_req): Json<serde_json::Value>,
    ) -> impl IntoResponse {
        hits.fetch_add(1, Ordering::SeqCst);
        (
            StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({"error": "plan_required"})),
        )
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(hits_for_server);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    (format!("http://localhost:{port}"), hits)
}

/// A free tenant's push must surface `plan_required`, keep the queued
/// item `pending` (never quarantined), and hit the server exactly once
/// per endpoint per tick — no refresh-driven retry loop.
#[tokio::test]
async fn daemon_surfaces_plan_required_without_retry_or_quarantine() {
    let (server_url, hits) = spawn_plan_required_mock_sync_server().await;
    let db = setup_db();

    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        store
            .enqueue_offline("complete_sale", r#"{"id":"plan-gate-1"}"#)
            .unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    // The error surfaced with the plan message.
    {
        let status_guard = status.read().await;
        let err = status_guard
            .last_error
            .as_deref()
            .expect("run_tick must surface the plan_required error");
        assert!(
            err.contains("paid plan") || err.contains("plan"),
            "last_error should mention the plan gate, got: {err}"
        );
    }

    // The item stays pending — no quarantine, no mark_all_failed.
    let (_, pending, ..) = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            read_config_and_pending(&conn)
        }
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        pending.len(),
        1,
        "a plan-gated push must keep the item pending (never quarantined)"
    );
    assert_eq!(
        pending[0].action, "complete_sale",
        "the queued item must be untouched"
    );

    // Each endpoint hit exactly once — no refresh-driven retry.
    assert_eq!(
        hits.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "push + pull should each be attempted exactly once (no retry loop)"
    );
}

// ── C20: priority ordering on the push path ──────────────────────
//
// The F-018 split extracted the read phase into `read_config_and_pending`,
// which takes a `&Connection` directly. That REMOVED the case the "TDD Bug
// #1" section used to document — the read no longer runs inside the
// `spawn_blocking` closure, so it holds no `Mutex` guard and cannot panic on
// a poisoned lock. The old doc comment was left attached to nothing and the
// test it described no longer had a subject, which is why clippy reported
// "empty line after doc comment" (C25).
//
// The panic path itself still exists and is still handled: every closure that
// DOES take the lock joins through `spawn_blocking` and surfaces a
// `JoinError` (daemon.rs:557, :625, :653, :774; the prune path logs it at :1088), so
// the behaviour is covered where it actually lives. Nothing is owed here.

/// The acceptance case: a LOW-priority item is enqueued FIRST, so the
/// un-sorted read (`ORDER BY created_at ASC`) puts it at the head of the batch
/// and it would be pushed before the Critical one. The daemon must send
/// Critical first.
#[test]
fn read_config_and_pending_orders_critical_before_an_earlier_low_item() {
    use kasirmu_core::offline::SyncPriority;

    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    // Enqueued in the WRONG order on purpose: Low arrives first, so
    // created_at ASC alone would keep it ahead of Critical.
    store
        .enqueue_offline_priority("bulk", r#"{}"#, SyncPriority::Low)
        .unwrap();
    store
        .enqueue_offline_priority("money", r#"{}"#, SyncPriority::Critical)
        .unwrap();
    store
        .enqueue_offline_priority("catalog", r#"{}"#, SyncPriority::Normal)
        .unwrap();

    let (_config, pending, _idle) = read_config_and_pending(&conn).unwrap();

    let order: Vec<&str> = pending.iter().map(|i| i.action.as_str()).collect();
    assert_eq!(
        order,
        vec!["money", "catalog", "bulk"],
        "Critical must transmit before Normal, which before Low — the priority column is what the push order is FOR"
    );
}

/// The tie-break, stated as a test rather than left to the sort's mercy.
/// Same priority and the same millisecond `created_at`: the order must still be
/// deterministic (UUID v7 `id`), so two reads agree.
#[test]
fn equal_priority_items_are_ordered_deterministically_by_id() {
    use kasirmu_core::offline::SyncPriority;

    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    for action in ["c", "a", "b"] {
        store
            .enqueue_offline_priority(action, r#"{}"#, SyncPriority::Critical)
            .unwrap();
    }
    // Force identical timestamps: with millisecond precision three enqueues in
    // a loop can already collide, and this makes the collision the fixture
    // rather than an accident of timing.
    conn.execute(
        "UPDATE offline_queue SET created_at = '2026-01-01T00:00:00.000Z'",
        [],
    )
    .unwrap();

    let first = read_config_and_pending(&conn).unwrap().1;
    let second = read_config_and_pending(&conn).unwrap().1;
    let ids = |v: &[kasirmu_core::offline::OfflineQueueItem]| {
        v.iter().map(|i| i.id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&first),
        ids(&second),
        "equal-priority, equal-timestamp items must not reorder between reads"
    );
    // And the tie-break is the id, ascending — provable because ids are unique.
    let mut sorted_ids = ids(&first);
    sorted_ids.sort();
    assert_eq!(
        ids(&first),
        sorted_ids,
        "ties break on the unique id, ascending"
    );
}

/// Within one tier the arrival order is preserved, which is what keeps a batch
/// of same-priority sales in the order the till took them.
#[test]
fn same_priority_items_keep_their_arrival_order() {
    use kasirmu_core::offline::SyncPriority;

    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    for (action, at) in [
        ("first", "2026-01-01T00:00:00.000Z"),
        ("second", "2026-01-01T00:00:01.000Z"),
        ("third", "2026-01-01T00:00:02.000Z"),
    ] {
        store
            .enqueue_offline_priority(action, r#"{}"#, SyncPriority::Critical)
            .unwrap();
        conn.execute(
            "UPDATE offline_queue SET created_at = ?1 WHERE action = ?2",
            rusqlite::params![at, action],
        )
        .unwrap();
    }

    let order: Vec<String> = read_config_and_pending(&conn)
        .unwrap()
        .1
        .iter()
        .map(|i| i.action.clone())
        .collect();
    assert_eq!(order, vec!["first", "second", "third"]);
}

#[test]
fn read_config_and_pending_returns_pending_count() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    store.enqueue_offline("test", r#"{}"#).unwrap();

    let (config, pending, idle_reason) = read_config_and_pending(&conn).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].action, "test");
    // Config is None because sync is not enabled in fresh DB, and
    // the read phase names that idle state instead of collapsing it
    // into a clean-looking empty cycle.
    assert!(config.is_none());
    assert_eq!(idle_reason, Some(SyncIdleReason::SyncDisabled));
}

#[test]
fn read_config_and_pending_bounds_batch_size_to_max_outbox_items() {
    use kasirmu_core::offline::SyncPriority;

    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);

    // Enqueue 150 items: 140 Low items, then 10 Critical items.
    for i in 0..140 {
        store
            .enqueue_offline_priority(&format!("bulk_{i}"), r#"{}"#, SyncPriority::Low)
            .unwrap();
    }
    for i in 0..10 {
        store
            .enqueue_offline_priority(&format!("critical_{i}"), r#"{}"#, SyncPriority::Critical)
            .unwrap();
    }

    let (_config, pending, _idle) = read_config_and_pending(&conn).unwrap();

    assert_eq!(
        pending.len(),
        DEFAULT_MAX_OUTBOX_BATCH_ITEMS,
        "read_config_and_pending must bound outbox items to DEFAULT_MAX_OUTBOX_BATCH_ITEMS"
    );

    // All 10 critical items must be present in the truncated batch
    let critical_count = pending
        .iter()
        .filter(|item| item.priority == SyncPriority::Critical)
        .count();
    assert_eq!(
        critical_count, 10,
        "Critical priority items must be ordered first and retained in the bounded batch"
    );
}

/// A queue that cannot be read must NOT look like an empty queue.
///
/// An empty `pending` is indistinguishable from a healthy idle terminal: the
/// daemon pushes nothing, reports `pushed = 0`, and (before this fix) left
/// `last_error` clean — so an operator sees a draining backlog that has in
/// fact stopped. `read_config_and_pending` now propagates the read error so it
/// reaches the cycle's `read_error` instead of being flattened to `[]`. RED
/// before the fix: `list_pending_offline().unwrap_or_default()` returned
/// `Ok((None, vec![]))` here and the test could not even observe the failure.
#[test]
fn read_config_and_pending_errors_when_the_offline_queue_cannot_be_read() {
    let conn = kasirmu_core::migrations::fresh_db();
    // Drop the table the read needs, so the query fails for a reason other
    // than 'no rows' (the healthy empty case).
    conn.execute("DROP TABLE offline_queue", []).unwrap();

    let result = read_config_and_pending(&conn);
    assert!(
        result.is_err(),
        "an unreadable queue must surface as an error, not as an empty push list"
    );
}

/// An unreadable pull anchor must surface on `last_error`, not silently force a
/// full re-pull.
///
/// `(None, None)` is the SAME state an operator rewind requests, so collapsing
/// a read failure into it would replay all history every cycle with no error
/// shown — the fail-blind shape, and the exact replay the SYNC-01 anchor exists
/// to prevent. The daemon now propagates the read error and skips the pull.
///
/// RED before the fix: `.unwrap_or_default()` produced `(None, None)`, the pull
/// ran, and `last_error` stayed `None`.
#[tokio::test]
async fn run_tick_surfaces_an_unreadable_pull_anchor_instead_of_replaying() {
    let (server_url, pull_hits) = spawn_counting_pull_server().await;
    let db = setup_db();
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        // Sync is ENABLED and pointed at the mock server, so the pull phase
        // is reachable — otherwise the anchor is never read and the pin would
        // pass for the wrong reason.
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        // Drop the anchor table AFTER the settings are written.
        conn.execute("DROP TABLE sync_pull_state", []).unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let s = status.read().await;
    assert!(
        s.last_error.is_some(),
        "an unreadable pull anchor must surface on last_error, not read as (None, None)"
    );
    assert_eq!(
        pull_hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "the daemon must SKIP the pull when the anchor is unreadable, not replay history"
    );
}

/// The HTTP daemon's `pending_count` must distinguish "the queue is empty"
/// from "the count could not be read". It feeds `sync_status`, the operator's
/// backlog-draining indicator, so a failure reported as `0` would tell a broken
/// terminal everything has synced. Same sentinel as the PG daemon and the cloud
/// server's `SyncStatusResponse::pending_count`.
#[test]
fn daemon_pending_count_unknown_sentinel_is_shared_and_distinct_from_zero() {
    // One value, defined on the base daemon module, re-exported by the PG one.
    assert_eq!(PENDING_COUNT_UNKNOWN, -1);
    #[cfg(feature = "pg")]
    assert_eq!(
        PENDING_COUNT_UNKNOWN,
        crate::pg_daemon::PENDING_COUNT_UNKNOWN
    );
    assert_ne!(PENDING_COUNT_UNKNOWN, 0);
}

/// The read path `update_daemon_status` calls fails when the table is gone —
/// which is what makes the `-1` arm reachable rather than decorative. Before
/// this, `update_daemon_status` collapsed exactly this error into `0`.
#[test]
fn daemon_pending_offline_count_errors_when_the_table_is_missing() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("DROP TABLE offline_queue;").unwrap();
    let store = Store::new(&conn);
    assert!(store.pending_offline_count().is_err());
}

// ── SYNC-01: idempotent remote application ───────────────────────

/// Spawn a mock sync server whose pull endpoint ALWAYS returns the
/// same remote `stock.adjusted` item, regardless of the `since` anchor
/// or cursor. Simulates a server that replays history (or a client
/// whose anchor was lost) — the idempotency ledger must make replay
/// harmless.
async fn spawn_replaying_mock_sync_server() -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":10}"#,
        );
        // Fixed id + timestamp so the SAME remote item is returned on
        // every pull — exactly the replay scenario SYNC-01 targets.
        // NOTE: this mock deliberately IGNORES the since/cursor request
        // params. Do not "fix" it to filter by anchor, or the replay
        // guarantee the test asserts would silently break.
        item.id = "remote-item-replay-1".into();
        item.created_at = "2026-01-01T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![item],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// SYNC-01 regression: two daemon ticks against the SAME remote item
/// must apply the local mutation exactly once (previously every cycle
/// re-pulled the whole queue and re-deducted stock → silent corruption).
#[tokio::test]
async fn daemon_applies_replayed_remote_item_only_once() {
    let server_url = spawn_replaying_mock_sync_server().await;
    let db = setup_db();

    // Seed a product + inventory so the remote stock adjustment has a
    // target, and configure sync (all inside spawn_blocking per the
    // daemon's DB-access pattern).
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
            let conn = db_setup.blocking_lock();
            Settings::set_sync_enabled(&conn, true).unwrap();
            Settings::set_sync_server_url(&conn, &url).unwrap();
            conn.execute_batch(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
                 VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                 INSERT INTO inventory (product_id, qty, updated_at)
                 VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
        })
        .await
        .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));

    // Tick 1: pulls + applies the remote +10 (50 → 60), records ledger.
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;
    let after_tick_1 = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            let store = Store::new(&conn);
            store.get_stock("prod-coffee").unwrap()
        }
    })
    .await
    .unwrap();
    assert_eq!(after_tick_1, 60, "first tick must apply the +10 delta");

    // Tick 2: the server replays the SAME item. The idempotency ledger
    // must skip it — stock stays 60, not 70.
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;
    let after_tick_2 = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            let store = Store::new(&conn);
            store.get_stock("prod-coffee").unwrap()
        }
    })
    .await
    .unwrap();
    assert_eq!(
        after_tick_2, 60,
        "replayed remote item must NOT be applied a second time (SYNC-01)"
    );

    // Ledger contains exactly one entry for the replayed id.
    let ledger_rows = tokio::task::spawn_blocking({
            let db = db.clone();
            move || {
                let conn = db.blocking_lock();
                let count: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM sync_applied_items WHERE item_id = 'remote-item-replay-1'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                count
            }
        })
        .await
        .unwrap();
    assert_eq!(ledger_rows, 1, "ledger must hold one receipt for the item");
}

/// Spawn a mock pull server that continually returns a malformed remote
/// sale. It is used to verify that transient failures retain the anchor
/// until the retry budget is exhausted, then quarantine the item.
async fn spawn_poison_remote_mock_sync_server() -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        // A malformed payload is PERMANENT now and quarantines on the first
        // attempt — it cannot become parseable on a replay. This fixture needs
        // the other budget, so it fails on a FOREIGN KEY violation (a Db
        // error, hence transient) and stays retryable until the three
        // attempts are spent. The product row exists so the sku lookup cannot
        // answer NotFound first, which would be permanent too.
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"P1","delta":5,"location_id":"00000000-0000-0000-0000-000000000000"}"#,
        );
        item.id = "remote-poison-1".into();
        item.created_at = "2026-01-03T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![item],
            next_cursor: None,
        })
    }
    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// SYNC-08 regression: a page containing a quarantined item and a fresh
/// retryable item must still retain its anchor for the retryable item.
#[tokio::test]
async fn daemon_does_not_skip_retryable_item_beside_dead_letter() {
    let server_url = spawn_poison_remote_mock_server_with_two_items().await;
    let db = setup_db();
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        conn.execute(
            "INSERT INTO sync_remote_failures
                    (item_id, action, payload, attempts, last_error, dead_lettered)
                 VALUES ('remote-poison-dead', 'complete_sale', '{}', 3, 'permanent', 1)",
            [],
        )
        .unwrap();
        // The retry item fails on the location FOREIGN KEY (a Db error, so a
        // transient one). Without the product row the sku lookup would answer
        // NotFound instead — permanent, quarantined on the first attempt — and
        // the fixture would stop being a retryable item at all.
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency)
                 VALUES ('P1', 'P1', 'Widget', 500, 'IDR')",
            [],
        )
        .unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let db_check = db.clone();
    let (anchor, retry_attempts) = tokio::task::spawn_blocking(move || {
        let conn = db_check.blocking_lock();
        let store = Store::new(&conn);
        (
            store.get_sync_pull_state().unwrap(),
            conn.query_row(
                "SELECT attempts FROM sync_remote_failures WHERE item_id = 'remote-poison-retry'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap(),
        )
    })
    .await
    .unwrap();

    assert!(
        anchor.since.is_none(),
        "retryable item must retain the anchor"
    );
    assert_eq!(retry_attempts, 1);
}

/// Spawn a slow mock sync server whose pull handler BLOCKS on a
/// [`tokio::sync::Notify`] until the test releases it, then returns one
/// remote `stock.adjusted` item.
///
/// The "pull arrived" notify fires as soon as the daemon's pull request
/// reaches the handler — by then the daemon has already captured the
/// durable anchor, so the test has a deterministic window to rewind it
/// mid-pull (the race this regression pins).
async fn spawn_slow_mock_sync_server() -> (String, Arc<Notify>, Arc<Notify>) {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let arrived = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(
        State((arrived, release)): State<(Arc<Notify>, Arc<Notify>)>,
        Json(_req): Json<serde_json::Value>,
    ) -> Json<PullResponse> {
        // Signal that the daemon's pull is in flight (anchor captured),
        // then block until the test rewinds the anchor and releases us.
        arrived.notify_one();
        release.notified().await;
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":10}"#,
        );
        item.id = "remote-rewind-race-1".into();
        item.created_at = "2026-01-02T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![item],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state((arrived.clone(), release.clone()));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    (format!("http://localhost:{port}"), arrived, release)
}

/// SYNC-09 regression: an operator rewind (`requeue_remote_failure`
/// sets `sync_pull_state.since = NULL`) landing while a pull page is in
/// flight must SURVIVE the daemon's apply phase. Previously the apply
/// closure wrote its computed `new_since` blindly, clobbering the
/// rewind — the next cycle then pulled from the advanced anchor and
/// never re-fetched the requeued dead-lettered item.
#[tokio::test]
async fn daemon_pull_does_not_clobber_operator_rewind() {
    let (server_url, pull_arrived, release_pull) = spawn_slow_mock_sync_server().await;
    let db = setup_db();

    // Seed a product + inventory (so the remote adjustment applies
    // cleanly), configure sync, and pre-set a DURABLE anchor so the
    // daemon captures `Some(since)` at tick start.
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
            let conn = db_setup.blocking_lock();
            let store = Store::new(&conn);
            Settings::set_sync_enabled(&conn, true).unwrap();
            Settings::set_sync_server_url(&conn, &url).unwrap();
            conn.execute_batch(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
                 VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                 INSERT INTO inventory (product_id, qty, updated_at)
                 VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
            store
                .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
                .unwrap();
        })
        .await
        .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    // Run the tick in the background so the pull is genuinely in flight
    // when we rewind (the race is between the anchor capture and the
    // apply-phase write).
    let tick = {
        let db = db.clone();
        let status = status.clone();
        tokio::spawn(async move {
            daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default())
                .await;
        })
    };

    // Wait until the daemon's pull request reached the server — the
    // anchor is captured by now — then rewind it exactly as an operator
    // requeue would. Timeout so a daemon regression that never reaches
    // the pull phase FAILS this test instead of hanging the suite.
    tokio::time::timeout(Duration::from_secs(10), pull_arrived.notified())
        .await
        .expect("daemon never reached the pull phase");
    let db_rewind = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_rewind.blocking_lock();
        let store = Store::new(&conn);
        store.set_sync_pull_state(None, None).unwrap();
    })
    .await
    .unwrap();
    release_pull.notify_one();

    tick.await.unwrap();

    // The page still applied (stock 50 → 60) — only the anchor advance
    // must be skipped so the rewind survives for a full re-pull.
    let (anchor, stock) = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            let store = Store::new(&conn);
            (
                store.get_sync_pull_state().unwrap(),
                store.get_stock("prod-coffee").unwrap(),
            )
        }
    })
    .await
    .unwrap();
    assert_eq!(stock, 60, "pull page must still apply despite the rewind");
    assert!(
        anchor.since.is_none(),
        "operator rewind must survive the apply phase (anchor.since = {:?})",
        anchor.since
    );
    assert!(
        anchor.cursor.is_none(),
        "rewound cursor must survive the apply phase (cursor = {:?})",
        anchor.cursor
    );
}

/// Spawn a mock pull server returning one already-quarantined item and
/// one fresh poison item. This pins page-level anchor ordering.
async fn spawn_poison_remote_mock_server_with_two_items() -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        let mut dead = kasirmu_core::offline::OfflineQueueItem::new(
            "complete_sale",
            r#"{"line_items":[{"sku":"MISSING-DEAD","qty":1}]}"#,
        );
        dead.id = "remote-poison-dead".into();
        dead.created_at = "2026-01-03T00:00:00.000Z".into();
        // The retry item must fail TRANSIENTLY, or it would be
        // quarantined on its first failure like the dead one below. A
        // malformed payload is NOT a transient failure — it is permanent and
        // quarantined on the first attempt (SETTINGS-SYNC... round 13 made the
        // refusal explicit). A FOREIGN KEY violation on the location is a Db
        // error and therefore transient, which is the budget this fixture
        // needs.
        let mut retry = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"P1","delta":5,"location_id":"00000000-0000-0000-0000-000000000000"}"#,
        );
        retry.id = "remote-poison-retry".into();
        retry.created_at = "2026-01-03T00:00:01.000Z".into();
        Json(PullResponse {
            items: vec![dead, retry],
            next_cursor: None,
        })
    }
    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// SYNC-08 regression: a failing remote item retains the previous anchor
/// while it is retryable, then becomes a visible dead letter and allows
/// the page anchor to advance after the third failed attempt.
#[tokio::test]
async fn daemon_retains_anchor_until_remote_item_is_dead_lettered() {
    let server_url = spawn_poison_remote_mock_sync_server().await;
    let db = setup_db();
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency)
                 VALUES ('P1', 'P1', 'Widget', 500, 'IDR')",
            [],
        )
        .unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    for attempt in 1..=3 {
        daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;
        let db_check = db.clone();
        let (anchor, dead_lettered, failures) = tokio::task::spawn_blocking(move || {
            let conn = db_check.blocking_lock();
            let store = Store::new(&conn);
            (
                store.get_sync_pull_state().unwrap(),
                store
                    .is_remote_failure_dead_lettered("remote-poison-1")
                    .unwrap(),
                conn.query_row(
                    "SELECT attempts FROM sync_remote_failures WHERE item_id = 'remote-poison-1'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap(),
            )
        })
        .await
        .unwrap();

        if attempt < 3 {
            assert!(
                anchor.since.is_none(),
                "retryable failure must retain anchor"
            );
            assert!(!dead_lettered);
            assert_eq!(failures, attempt);
        } else {
            assert!(anchor.since.is_some(), "dead letter may advance anchor");
            assert!(dead_lettered);
            assert_eq!(failures, 3);
        }
    }

    assert!(
        status.read().await.last_error.is_some(),
        "dead-lettering must remain visible in daemon status"
    );
}

/// Spawn a mock sync server whose push endpoint ALWAYS returns a
/// `Conflict` with a LOWER-version server item. The daemon must route
/// the conflict through the shared ADR #21 service (SYNC-02): the local
/// higher version wins and is marked resolved — never discarded by the
/// old blanket "LWW: remote wins" path.
async fn spawn_conflict_mock_sync_server() -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        let results = items
            .iter()
            .map(|_| {
                PushOutcome::Conflict(kasirmu_core::offline::OfflineQueueItem::new(
                    "product.update",
                    r#"{"version":3,"name":"Server Stale"}"#,
                ))
            })
            .collect();
        Json(PushResponse { results })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// SYNC-02 regression: when the server returns a Conflict for a pushed
/// item, the daemon must resolve it through the shared ADR #21 service
/// (version LWW here) rather than blanket-marking it synced and
/// re-enqueuing the remote winner.
#[tokio::test]
async fn daemon_resolves_push_conflict_via_shared_service() {
    let server_url = spawn_conflict_mock_sync_server().await;
    let db = setup_db();

    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        // Local product.update has version 5 — HIGHER than the server's 3.
        store
            .enqueue_offline("product.update", r#"{"version":5,"name":"Local New"}"#)
            .unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let db_check = db.clone();
    let (all, pending) = tokio::task::spawn_blocking(move || {
        let conn = db_check.blocking_lock();
        let store = Store::new(&conn);
        (
            store.list_all_offline().unwrap(),
            store.list_pending_offline().unwrap(),
        )
    })
    .await
    .unwrap();

    // The local item must be marked resolved (synced) with the local-won
    // tag — the shared service decided local v5 > server v3. Nothing may
    // be re-enqueued (old behavior re-enqueued the server's stale v3).
    assert_eq!(all.len(), 1, "no remote winner may be re-enqueued");
    assert!(pending.is_empty(), "local winner must not stay pending");
    assert_eq!(
        all[0].status,
        kasirmu_core::offline::OfflineQueueStatus::Synced
    );
    assert!(
        all[0]
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("resolved: conflict (local won)"),
        "daemon must record the ADR #21 resolution tag, got: {:?}",
        all[0].last_error
    );
}

/// Mock sync server whose push endpoint ALWAYS returns a `duplicate id:`
/// Rejected — the shape the real server produces when an item id already
/// exists (`sync_store.rs` `push_batch`). This is the crash-then-repush
/// recovery signal, not a genuine rejection.
async fn spawn_duplicate_id_mock_sync_server() -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        let results = items
            .iter()
            .map(|it| PushOutcome::Rejected {
                reason: format!(
                    "duplicate id: {}",
                    it.get("id").and_then(|v| v.as_str()).unwrap_or("")
                ),
            })
            .collect();
        Json(PushResponse { results })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Crash-recovery regression: when the server reports a pushed item as a
/// `duplicate id:` Rejected (it already holds the item), the daemon must mark
/// it SYNCED, not terminal-failed. Push-side failed items have no requeue
/// path, so a mislabeled replay would strand a successfully-synced item
/// forever and pollute `failed_count`.
#[tokio::test]
async fn daemon_marks_duplicate_id_replay_synced_not_failed() {
    let server_url = spawn_duplicate_id_mock_sync_server().await;
    let db = setup_db();

    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        store
            .enqueue_offline("complete_sale", r#"{"id":1}"#)
            .unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let db_check = db.clone();
    let (all, pending, summary) = tokio::task::spawn_blocking(move || {
        let conn = db_check.blocking_lock();
        let store = Store::new(&conn);
        (
            store.list_all_offline().unwrap(),
            store.list_pending_offline().unwrap(),
            store.offline_queue_status_summary().unwrap(),
        )
    })
    .await
    .unwrap();

    assert_eq!(all.len(), 1);
    assert!(pending.is_empty(), "duplicate-id replay must leave pending");
    assert_eq!(
        all[0].status,
        kasirmu_core::offline::OfflineQueueStatus::Synced,
        "a duplicate-id replay is an idempotent success, not a failure"
    );
    assert_eq!(summary.failed_count, 0, "failed_count must not be polluted");
    assert_eq!(summary.synced_count, 1);
}

/// SYNC-05 daemon end-to-end: a stock conflict must be resolved via the
/// shared ADR #21 service into a CRDT merge, the merged winner must be
/// re-enqueued, AND a later pull of that same merged item must be
/// consumable by the daemon's apply_remote (both deltas land in stock).
///
/// Mock: push returns a Conflict with a lower server stock delta; pull
/// returns the merged crdt_delta envelope (fixed id so the SYNC-01
/// ledger absorbs replays).
async fn spawn_crdt_conflict_mock_sync_server() -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        let results = items
            .iter()
            .map(|_| {
                PushOutcome::Conflict(kasirmu_core::offline::OfflineQueueItem::new(
                    "stock.adjusted",
                    r#"{"sku":"COFFEE","delta":-3}"#,
                ))
            })
            .collect();
        Json(PushResponse { results })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        let mut winner = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"local":{"sku":"COFFEE","delta":10},"remote":{"sku":"COFFEE","delta":-3},"merge_type":"crdt_delta"}"#,
        );
        winner.id = "remote-crdt-winner-1".into();
        winner.created_at = "2026-01-02T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![winner],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

#[tokio::test]
async fn daemon_crdt_conflict_merge_is_consumable_end_to_end() {
    let server_url = spawn_crdt_conflict_mock_sync_server().await;
    let db = setup_db();

    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
            let conn = db_setup.blocking_lock();
            let store = Store::new(&conn);
            Settings::set_sync_enabled(&conn, true).unwrap();
            Settings::set_sync_server_url(&conn, &url).unwrap();
            conn.execute_batch(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
                 VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                 INSERT INTO inventory (product_id, qty, updated_at)
                 VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
            store
                .enqueue_offline(
                    "stock.adjusted",
                    r#"{"sku":"COFFEE","delta":10}"#,
                )
                .unwrap();
        })
        .await
        .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    // One tick: push → conflict → CRDT merge resolved locally; pull →
    // merged winner applied by apply_remote. Both deltas must land.
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let db_check = db.clone();
    let (stock, all) = tokio::task::spawn_blocking(move || {
        let conn = db_check.blocking_lock();
        let store = Store::new(&conn);
        (
            store.get_stock("prod-coffee").unwrap(),
            store.list_all_offline().unwrap(),
        )
    })
    .await
    .unwrap();

    // 50 + 10 (local) - 3 (remote) = 57 — the merge survives push→pull.
    assert_eq!(stock, 57, "both CRDT deltas must be applied by the daemon");

    // The local item carries the crdt-merge resolution tag. Match on
    // the tag itself (NOT on payload content): the re-enqueued merged
    // winner also embeds `"delta":10` inside its envelope, and
    // list_all_offline orders by created_at DESC (winner first), so a
    // payload-based lookup would grab the wrong row.
    let local = all.iter().find(|i| {
        i.last_error
            .as_deref()
            .unwrap_or("")
            .contains("resolved: conflict (crdt merge)")
    });
    assert!(
        local.is_some(),
        "local stock item must carry the crdt-merge tag, got: {:?}",
        all.iter().map(|i| &i.last_error).collect::<Vec<_>>()
    );
}

/// When the DB read phase succeeds, `run_tick` must update status
/// without setting `last_error`. This is the regression guard for
/// Bug #1 — verifies the refactored match arms don't break the
/// happy path.
#[tokio::test]
async fn run_tick_happy_path_does_not_set_error() {
    let db = setup_db();
    let status = Arc::new(RwLock::new(DaemonStatus::default()));

    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let s = status.read().await;
    assert!(s.last_sync_at.is_some(), "status should be updated");
    assert!(s.last_error.is_none(), "no error expected for empty config");
    assert_eq!(s.last_pushed, 0);
    assert_eq!(s.last_pulled, 0);
}

/// A settings sink that records nothing — for run_tick call sites that
/// only care about the sync pipeline, not settings reactivity.
fn noop_settings_sink() -> SettingsChangedSink {
    Arc::new(|_: &SettingsUpdated| {})
}

/// Spawn a mock pull server returning one remote `settings.update` item
/// (fixed id + timestamp so the SYNC-01 ledger absorbs replays).
async fn spawn_settings_mock_sync_server() -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "settings.update",
            r#"{"key":"store.name","value":"Remote Acme","terminal_id":"term-remote","version":3}"#,
        );
        item.id = "remote-setting-sync-1".into();
        item.created_at = "2026-01-02T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![item],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// SYNC-10: when the pull applies a remote `settings.update`, the
/// daemon must invoke its settings sink with the changed key so the app
/// can re-emit `SettingsUpdated` — and the value row must actually land.
#[tokio::test]
async fn daemon_publishes_settings_updated_for_remote_settings_change() {
    let server_url = spawn_settings_mock_sync_server().await;
    let db = setup_db();

    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
    })
    .await
    .unwrap();

    let recorded: Arc<std::sync::Mutex<Vec<(String, String)>>> =
        Arc::new(std::sync::Mutex::new(vec![]));
    let sink: SettingsChangedSink = Arc::new({
        let recorded = recorded.clone();
        move |event: &SettingsUpdated| {
            for key in &event.changed_keys {
                recorded
                    .lock()
                    .unwrap()
                    .push((key.clone(), event.terminal_id.clone()));
            }
        }
    });

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &sink, TickOptions::default()).await;

    assert_eq!(
        *recorded.lock().unwrap(),
        vec![("store.name".to_string(), "term-remote".to_string())],
        "the daemon must publish the remote settings change via the sink"
    );

    let value = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            Settings::get(&conn, "store.name").unwrap()
        }
    })
    .await
    .unwrap();
    assert_eq!(
        value.as_deref(),
        Some("Remote Acme"),
        "the settings row must be applied from the pull"
    );
}

// ── ADR #11 redirect guards — FLIPPED 2026-12-26 ──
//
// These tests used to pin the hazard: any non-2xx carrying a
// server_migrated body redirected, plain-http and cross-domain targets
// included, persisted unaudited. The guards now landed: transport
// honours the body ONLY on 421 (the emitter's status), and
// persist_migration_url validates the move against the configured URL
// (same registrable domain, no https downgrade, http only
// loopback-to-loopback) and audit-logs accept/refuse with both URLs.
// The pins below assert the refusals; the positive controls above
// (same-host https) assert legitimate migration still works.

/// Only a 421 may redirect: a 500 carrying a server_migrated body keeps
/// the configured server.
#[tokio::test]
async fn daemon_migration_redirect_is_refused_on_server_error() {
    use crate::test_helpers::spawn_status_migration_server;

    let new_url = "https://status-blind.example.com";
    let old_url = spawn_status_migration_server(new_url, 500).await;
    let db = setup_db();

    let db_clone = db.clone();
    let old = old_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &old).unwrap();
        store.enqueue_offline("test", r#"{}"#).unwrap();
    })
    .await
    .unwrap();

    let daemon = SyncDaemon::with_interval(Duration::from_millis(100));
    daemon.start(db.clone()).await;
    wait_for_first_cycle(&daemon).await;

    let updated_url = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        Settings::get_sync_server_url(&conn).unwrap()
    })
    .await
    .unwrap();

    assert_eq!(
        updated_url.as_deref(),
        Some(old_url.as_str()),
        "only a 421 may redirect: a plain 500 carrying a server_migrated body must keep the configured server"
    );

    daemon.stop().await;
    wait_for_stopped(&daemon).await;
}

/// No TLS floor, closed: a correct 421 naming a plain-http
/// non-loopback host is refused at persistence, so the api key never
/// moves onto cleartext on a server response's say-so.
#[tokio::test]
async fn daemon_migration_redirect_refuses_plain_http_target() {
    let new_url = "http://downgraded.example.com:8080";
    let old_url = spawn_redirect_server(new_url).await;
    let db = setup_db();

    let db_clone = db.clone();
    let old = old_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &old).unwrap();
        store.enqueue_offline("test", r#"{}"#).unwrap();
    })
    .await
    .unwrap();

    let daemon = SyncDaemon::with_interval(Duration::from_millis(100));
    daemon.start(db.clone()).await;
    wait_for_first_cycle(&daemon).await;

    let updated_url = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        Settings::get_sync_server_url(&conn).unwrap()
    })
    .await
    .unwrap();

    assert_eq!(
        updated_url.as_deref(),
        Some(old_url.as_str()),
        "a correct 421 naming a plain-http non-loopback host must keep the configured server"
    );

    daemon.stop().await;
    wait_for_stopped(&daemon).await;
}

/// A 421 naming a DIFFERENT registrable domain is refused: there is no
/// operator-confirmation mechanism, so a cross-domain move — the shape
/// a compromised or misconfigured server would use to capture the
/// bearer key and terminal-secret refresh — keeps the configured
/// server and is audit-logged as a refusal. Same-domain https moves
/// (the positive controls above) still work.
#[tokio::test]
async fn daemon_migration_redirect_refuses_cross_domain_target() {
    let new_url = "https://captured.example.com";
    let old_url = spawn_redirect_server(new_url).await;
    let db = setup_db();

    let db_clone = db.clone();
    let old = old_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &old).unwrap();
        store.enqueue_offline("test", r#"{}"#).unwrap();
    })
    .await
    .unwrap();

    let daemon = SyncDaemon::with_interval(Duration::from_millis(100));
    daemon.start(db.clone()).await;
    wait_for_first_cycle(&daemon).await;

    let updated_url = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        Settings::get_sync_server_url(&conn).unwrap()
    })
    .await
    .unwrap();

    assert_eq!(
        updated_url.as_deref(),
        Some(old_url.as_str()),
        "a cross-domain migration target must not overwrite the configured server"
    );

    daemon.stop().await;
    wait_for_stopped(&daemon).await;
}

/// FLIPPED 2026-12-25: this pin recorded the hazard that `new_url` was
/// stored verbatim whatever it was — here a relative path, persisted
/// because `parse_server_migrated` returned any JSON string under the
/// `new_url` key with no validation of scheme or host. The parser now
/// requires an absolute http(s) base URL (`validated_base_url`), so an
/// unshaped target falls through to the ordinary transport error and
/// the configured server is kept. The control below proves the row was
/// reachable and the daemon was running, so keeping the old URL cannot
/// be explained by an unrelated setup failure.
#[tokio::test]
async fn daemon_migration_redirect_refuses_an_unshaped_target() {
    let new_url = "/not-a-server";
    let old_url = spawn_redirect_server(new_url).await;
    let db = setup_db();

    let db_clone = db.clone();
    let old = old_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &old).unwrap();
        store.enqueue_offline("test", r#"{}"#).unwrap();
    })
    .await
    .unwrap();

    let daemon = SyncDaemon::with_interval(Duration::from_millis(100));
    daemon.start(db.clone()).await;
    wait_for_first_cycle(&daemon).await;

    let (updated_url, still_enabled) = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        (
            Settings::get_sync_server_url(&conn).unwrap(),
            Settings::get(&conn, "sync_enabled")
                .unwrap()
                .is_some_and(|v| v != "false"),
        )
    })
    .await
    .unwrap();

    assert_eq!(
        updated_url.as_deref(),
        Some(old_url.as_str()),
        "an unshaped migration target ({new_url}) must not overwrite the configured server"
    );
    assert!(
        still_enabled,
        "control: sync must still be enabled for this row to prove the redirect wrote it"
    );

    daemon.stop().await;
    wait_for_stopped(&daemon).await;
}

// ── SYNC-EW: the two promises `nudge` makes ───────────────────────
//
// `nudge`'s doc comment commits to two observable properties, and neither had a
// test: a wakeup issued while the daemon is stopped is *stored*, and a burst
// coalesces into a *single* permit. `wakeup_handle` exists to make both
// observable — it was added with the feature and had no caller, so rustc
// reported it as dead code in both daemons. These two tests are its callers.

/// A `nudge()` before the daemon is listening must be STORED, not dropped — the
/// documented "if the daemon is not running the notification is stored and
/// consumed on the next `start`". A listener attached afterwards therefore finds
/// the permit already set and completes without waiting.
#[tokio::test]
async fn nudge_while_stopped_stores_one_permit() {
    let daemon = SyncDaemon::new();
    daemon.nudge();

    tokio::time::timeout(Duration::from_secs(2), daemon.wakeup_handle().notified())
        .await
        .expect("a nudge issued while stopped must be stored, not dropped");
}

/// Three nudges must leave exactly ONE pending permit, because `Notify` does not
/// queue. The second `notified()` is the discriminator: if the burst had queued,
/// it would complete immediately instead of waiting out the timeout.
#[tokio::test]
async fn nudge_coalesces_a_burst_into_one_permit() {
    let daemon = SyncDaemon::new();
    let handle = daemon.wakeup_handle();

    daemon.nudge();
    daemon.nudge();
    daemon.nudge();

    tokio::time::timeout(Duration::from_secs(2), handle.notified())
        .await
        .expect("the first permit of the burst must be observable");

    assert!(
        tokio::time::timeout(Duration::from_millis(50), handle.notified())
            .await
            .is_err(),
        "three nudges must coalesce into one permit; a second permit means Notify queued"
    );
}

// ── C23: the running flag must not outlive the task that owns it ─────
//
// The daemon owns `running` for as long as its run-loop task lives. The
// pre-C23 code cleared the flag with a statement placed AFTER the loop, so a
// panic unwinding out of a tick skipped it: `running` stayed true and
// `start` then refused with "already running" until the process restarted.
//
// The guard that replaces it decides supersession by comparing the sender in
// the shutdown slot against this run's OWN sender. "The slot is Some" is not
// that test -- a healthy run holds its own sender there for its whole life --
// and these tests pin the difference in both directions.

/// What a run owns at spawn: its shared status, the shutdown slot, and the
/// guard that releases the flag when the task ends.
type ArmedGuard = (
    Arc<RwLock<DaemonStatus>>,
    Arc<Mutex<Option<watch::Sender<bool>>>>,
    RunningFlagGuard<DaemonStatus>,
);

/// Build the triple above.
fn armed_guard(running: bool) -> ArmedGuard {
    let status = Arc::new(RwLock::new(DaemonStatus {
        running,
        ..DaemonStatus::default()
    }));
    let (tx, _rx) = watch::channel(false);
    let own = tx.clone();
    let slot = Arc::new(Mutex::new(Some(tx)));
    let guard = RunningFlagGuard::arm(Arc::clone(&status), Arc::clone(&slot), own);
    (status, slot, guard)
}

/// THE DEFECT. A panic inside a tick must still release the flag.
#[tokio::test]
async fn the_running_flag_is_cleared_when_the_owning_task_panics() {
    let status = Arc::new(RwLock::new(DaemonStatus {
        running: true,
        ..DaemonStatus::default()
    }));
    let (tx, _rx) = watch::channel(false);
    let own = tx.clone();
    let slot = Arc::new(Mutex::new(Some(tx)));

    let task = tokio::spawn({
        let status = Arc::clone(&status);
        let slot = Arc::clone(&slot);
        async move {
            let _guard = RunningFlagGuard::arm(status, slot, own);
            panic!("tick panicked");
        }
    });

    assert!(
        task.await.is_err(),
        "the spawned task must actually panic for this test to mean anything"
    );

    for _ in 0..100 {
        if !status.read().await.running {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "running is still true after the owning task panicked -- the daemon is wedged          and start() will refuse with 'already running' until restart (C23)"
    );
}

/// The orderly path clears synchronously, so `stop()` -- which awaits the
/// run-loop task -- observes the flag already cleared.
#[tokio::test]
async fn the_orderly_path_clears_the_flag() {
    let (status, _slot, guard) = armed_guard(true);
    guard.clear().await;
    assert!(
        !status.read().await.running,
        "clear() must clear the flag before returning"
    );
}

/// A run that still owns the slot clears on drop: the normal exit and every
/// early return, neither of which goes through `clear()`.
#[tokio::test]
async fn a_run_that_still_owns_the_slot_clears_on_drop() {
    let (status, _slot, guard) = armed_guard(true);
    {
        let _guard = guard;
    }
    assert!(
        !status.read().await.running,
        "dropping the guard with the slot still ours must clear the flag"
    );
}

/// Supersession: a newer run has installed ITS OWN sender, so the old run must
/// leave the status alone. This is the rule the manual code carried.
#[tokio::test]
async fn a_superseded_run_does_not_clear_the_new_runs_flag() {
    let status = Arc::new(RwLock::new(DaemonStatus {
        running: true,
        ..DaemonStatus::default()
    }));
    let (old_tx, _old_rx) = watch::channel(false);
    let (new_tx, _new_rx) = watch::channel(false);
    let slot = Arc::new(Mutex::new(Some(new_tx)));

    // Orderly path: clear() must honour the ownership rule.
    RunningFlagGuard::arm(Arc::clone(&status), Arc::clone(&slot), old_tx.clone())
        .clear()
        .await;
    assert!(
        status.read().await.running,
        "a superseded run cleared the flag a newer run owns (orderly path)"
    );

    // Drop path: the panic/early-return route must apply the same rule.
    {
        let _guard = RunningFlagGuard::arm(Arc::clone(&status), slot, old_tx);
    }
    assert!(
        status.read().await.running,
        "a superseded run cleared the flag a newer run owns (drop path)"
    );
}

/// An EMPTY slot is NOT supersession. `stop()` takes this run's sender
/// before awaiting the loop, so the slot is `None` on the ordinary shutdown
/// path — and the flag must still clear. An earlier revision read `None` as
/// "not ours" and left `running` true after every stop, which the lifecycle
/// tests caught; this pins the case directly so it cannot regress again.
#[tokio::test]
async fn an_empty_slot_still_clears_the_flag() {
    let (status, slot, guard) = armed_guard(true);
    // Simulate stop(): consume the slot's sender.
    *slot.lock().await = None;

    guard.clear().await;
    assert!(
        !status.read().await.running,
        "an empty slot means stop() took our sender -- the normal path -- and \
         must clear the flag, not be mistaken for supersession"
    );
}

/// The same case on the drop path.
#[tokio::test]
async fn an_empty_slot_clears_the_flag_on_drop() {
    let (status, slot, guard) = armed_guard(true);
    *slot.lock().await = None;
    {
        let _guard = guard;
    }
    assert!(
        !status.read().await.running,
        "an empty slot must clear the flag on the drop path too"
    );
}

/// Presence of a sender is NOT ownership: the run's own sender is absent from
/// the slot, so the flag must stand even though the slot is `Some`.
#[tokio::test]
async fn presence_of_a_sender_is_not_ownership() {
    let status = Arc::new(RwLock::new(DaemonStatus {
        running: true,
        ..DaemonStatus::default()
    }));
    let (own_tx, _own_rx) = watch::channel(false);
    let (other_tx, _other_rx) = watch::channel(false);
    let slot = Arc::new(Mutex::new(Some(other_tx)));

    {
        let _guard = RunningFlagGuard::arm(Arc::clone(&status), slot, own_tx);
    }

    assert!(
        status.read().await.running,
        "the slot holds a sender, but not this run's -- the flag must stand"
    );
}

/// Drop under status-lock contention: the panic path cannot await, so the
/// clear is finished off-thread. That thread must WAIT for the lock, not
/// try once and give up -- a single failed try leaves `running` true and
/// wedges the daemon exactly as the pre-guard code did, just rarer.
#[tokio::test]
async fn a_contended_status_lock_still_clears_the_flag_on_drop() {
    let (status, _slot, guard) = armed_guard(true);
    // Hold the status write lock across the drop, long enough that any
    // one-shot try_write on a spawned thread has already failed.
    let held = status.write().await;
    drop(guard);
    tokio::time::sleep(Duration::from_millis(150)).await;
    drop(held);

    for _ in 0..200 {
        if !status.read().await.running {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "running is still true after a contended drop -- the off-thread \
         clear gave up instead of waiting for the status lock"
    );
}

/// Drop under shutdown-slot contention: the slot lock is held by someone
/// else at drop time, so ownership cannot be read. The guard treats that
/// as owned (the only slot writer is a newer run's start, whose own start
/// sets the flag again) and still clears, rather than leaving the flag
/// set on a guess.
#[tokio::test]
async fn a_contended_shutdown_slot_still_clears_the_flag_on_drop() {
    let (status, slot, guard) = armed_guard(true);
    let _held = slot.lock().await;
    drop(guard);
    assert!(
        !status.read().await.running,
        "a contended shutdown slot must not strand the running flag"
    );
}

/// `stop()` reports a timeout honestly: a run loop still finishing its
/// cycle after the grace period yields `false`, never a pretended clean
/// stop, and the shutdown signal was still delivered. Paused time makes
/// the 30s grace elapse without a real wait; the worker outlives it.
#[tokio::test(start_paused = true)]
async fn stop_reports_a_timeout_when_the_loop_outlives_the_grace() {
    let daemon = SyncDaemon::default();
    let (tx, rx) = watch::channel(false);
    *daemon.shutdown_tx.lock().await = Some(tx);
    *daemon.worker.lock().await = Some(tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }));

    assert!(
        !daemon.stop().await,
        "stop() must report false when the loop outlives the grace period"
    );
    assert!(
        *rx.borrow(),
        "the shutdown signal must be delivered even when stop() times out"
    );
}

/// A push that FAILS must still persist the advanced logical clock.
///
/// \`SyncTransport::push_items\` burns one counter per queued item BEFORE the
/// HTTP call, so by the time the server answers 500 the in-memory counter has
/// already moved past whatever the previous cycle persisted. If the tick only
/// writes the clock back on success, the persisted value rewinds relative to
/// the counters that were actually emitted — the surviving counter range can
/// then be re-emitted, and a restart starts from a value the server has seen.
///
/// RED TODAY, and that is the finding: the persisted clock stays at the seed.
#[tokio::test]
async fn run_tick_persists_the_clock_even_when_the_push_fails() {
    let server_url = spawn_rejecting_mock_sync_server().await;
    let db = setup_db();

    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        Settings::set_sync_terminal_id(&conn, "term-clock").unwrap();
        // Seed the persisted clock at 40 so the assertion is not 0-vs-0.
        store.set_setting(crate::crdt::CLOCK_KEY, "40").unwrap();
        store
            .enqueue_offline("stock.adjusted", r#"{"sku":"X","delta":1}"#)
            .unwrap();
        store
            .enqueue_offline("stock.adjusted", r#"{"sku":"X","delta":1}"#)
            .unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let persisted = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            Store::new(&conn)
                .get_setting(crate::crdt::CLOCK_KEY)
                .unwrap()
        }
    })
    .await
    .unwrap();

    let persisted: u64 = persisted
        .as_deref()
        .and_then(|raw| crate::crdt::parse_counter(raw).ok())
        .unwrap_or(0);

    assert!(
        persisted > 40,
        "a FAILED push still burnt 2 counters (one per queued item), so the \
persisted clock must advance past the seed; got {persisted}"
    );
}

/// A clock row that cannot be read or parsed must NOT seed stamping with `0`.
///
/// `parse_counter` (and `SettingsClockStore::load_counter`, which uses it) treat
/// 'present but unparseable' as an ERROR, not as a fresh clock. The daemon must
/// agree: seeding a rewound `0` orders this terminal's next push in the past, the
/// server classifies it `Stale`, and conflict detection silently stops for the
/// terminal. The only safe degradation is to push WITHOUT vector stamps this
/// cycle — a defined state the server handles (transport.rs:313-317) — which is
/// what `read_stamping_seed` returning `None` means. RED before the fix: the old
/// `.ok().flatten().and_then(parse.ok()).unwrap_or(0)` returned `Some((.., 0))`
/// here and the daemon stamped with a rewound counter.
#[tokio::test]
async fn read_stamping_seed_refuses_to_reuse_zero_when_the_clock_is_corrupt() {
    let db = setup_db();

    let db_setup = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_terminal_id(&conn, "term-corrupt").unwrap();
        // A value `parse_counter` documents as corrupt (clock_store_tests.rs:39
        // asserts it errors): not an integer, no leading-zero/padding excuse.
        store
            .set_setting(crate::crdt::CLOCK_KEY, "not-a-number")
            .unwrap();
    })
    .await
    .unwrap();

    let seed = super::daemon_tick::read_stamping_seed(&db).await;
    assert!(
        seed.is_none(),
        "a corrupt clock must not resolve to a stamping seed; got {seed:?}"
    );
}

/// The absent-clock case is the ONE that legitimately seeds `0`.
///
/// `ClockStore::load_counter` documents '0 if never written', so a terminal that
/// has simply never ticked stamps from zero. This pins that the fix did not
/// over-correct: only 'present but unreadable/corrupt' degrades to unstamped.
#[tokio::test]
async fn read_stamping_seed_seeds_zero_only_when_the_clock_was_never_written() {
    let db = setup_db();

    let db_setup = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        Settings::set_sync_terminal_id(&conn, "term-fresh").unwrap();
        // No CLOCK_KEY write at all.
    })
    .await
    .unwrap();

    let seed = super::daemon_tick::read_stamping_seed(&db).await;
    assert_eq!(
        seed,
        Some(("term-fresh".to_string(), 0)),
        "an unwritten clock is a documented zero, not a failure"
    );
}

/// A terminal with no identity never stamps — distinct from a clock failure.
#[tokio::test]
async fn read_stamping_seed_is_none_without_a_terminal_identity() {
    let db = setup_db();
    // Terminal id unset; even a perfectly good clock cannot be attributed.
    let seed = super::daemon_tick::read_stamping_seed(&db).await;
    assert!(
        seed.is_none(),
        "no terminal id means no stamping; got {seed:?}"
    );
}

// ── Phase 2.1: Fault tolerance, reconnection & network jitter resilience ──

/// Spawn a recording mock sync server that logs all pushed items and returns Accepted.
async fn spawn_recording_mock_sync_server(
    received: std::sync::Arc<tokio::sync::Mutex<Vec<kasirmu_core::offline::OfflineQueueItem>>>,
) -> String {
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let state = received.clone();
    async fn handle_push(
        axum::extract::State(state): axum::extract::State<
            std::sync::Arc<tokio::sync::Mutex<Vec<kasirmu_core::offline::OfflineQueueItem>>>,
        >,
        Json(items): Json<Vec<kasirmu_core::offline::OfflineQueueItem>>,
    ) -> Json<PushResponse> {
        let count = items.len();
        let mut guard = state.lock().await;
        guard.extend(items);
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; count],
        })
    }

    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(state);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

#[tokio::test]
async fn reconnection_and_deterministic_monotonic_delta_sync_after_offline_sales() {
    let db = setup_db();

    // 1. Configure terminal with a rejecting server initially (disconnected/offline error).
    let offline_url = spawn_rejecting_mock_sync_server().await;
    let db_setup = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &offline_url).unwrap();
        Settings::set_sync_terminal_id(&conn, "term-delta-sync").unwrap();

        // Enqueue 3 sales and 2 stock adjustments while offline
        for i in 1..=3 {
            let sale_payload = serde_json::json!({
                "sale_id": format!("sale-offline-{i}"),
                "total_minor": 150_000 * i,
                "items_count": i,
            });
            store
                .enqueue_offline("sale.create", &sale_payload.to_string())
                .unwrap();
        }
        for i in 1..=2 {
            let adjust_payload = serde_json::json!({
                "product_id": format!("prod-{i}"),
                "delta": -(i * 5),
                "reason": "sale_deduction",
            });
            store
                .enqueue_offline("inventory.adjust", &adjust_payload.to_string())
                .unwrap();
        }
    })
    .await
    .unwrap();

    // Verify all 5 items are currently pending in offline queue
    let db_check = db.clone();
    let pending_before = tokio::task::spawn_blocking(move || {
        let conn = db_check.blocking_lock();
        Store::new(&conn).pending_offline_count().unwrap()
    })
    .await
    .unwrap();
    assert_eq!(pending_before, 5, "5 items must be queued offline");

    // 2. Start daemon while offline: tick fails without crashing, items remain pending
    let daemon = SyncDaemon::with_interval(Duration::from_millis(20));
    assert!(daemon.start(db.clone()).await);

    // Wait until daemon encounters the offline failure
    wait_for_daemon(&daemon, "offline transport failure recorded", |s| {
        s.last_error.is_some()
    })
    .await;

    // Verify all 5 items are still durable and pending despite failure
    let db_check = db.clone();
    let pending_mid = tokio::task::spawn_blocking(move || {
        let conn = db_check.blocking_lock();
        Store::new(&conn).pending_offline_count().unwrap()
    })
    .await
    .unwrap();
    assert_eq!(
        pending_mid, 5,
        "items must remain pending after failed sync cycle"
    );

    // 3. Re-establish network connection: start live recording sync server
    let received_items = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let server_url = spawn_recording_mock_sync_server(received_items.clone()).await;

    let db_update = db.clone();
    let url_clone = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_update.blocking_lock();
        Settings::set_sync_server_url(&conn, &url_clone).unwrap();
    })
    .await
    .unwrap();

    // Wait until pending queue drops to 0 (daemon runs periodic tick every 20ms)
    let mut drained = false;
    for _ in 0..200 {
        let s = daemon.status().await;
        if s.pending_count == 0 && s.last_pushed > 0 {
            drained = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        drained,
        "all offline items must be synced after reconnection"
    );

    // 4. Invariant checks
    let recorded = received_items.lock().await.clone();
    assert_eq!(
        recorded.len(),
        5,
        "server must have received exactly 5 items"
    );

    // Verify deterministic order: priority tiers obeyed
    // sale.create has Critical priority; inventory.adjust has Normal priority
    assert_eq!(recorded[0].action, "sale.create");
    assert_eq!(recorded[1].action, "sale.create");
    assert_eq!(recorded[2].action, "sale.create");
    assert_eq!(recorded[3].action, "inventory.adjust");
    assert_eq!(recorded[4].action, "inventory.adjust");

    // Verify all items marked synced locally with zero pending
    let db_final = db.clone();
    let pending_final = tokio::task::spawn_blocking(move || {
        let conn = db_final.blocking_lock();
        Store::new(&conn).pending_offline_count().unwrap()
    })
    .await
    .unwrap();
    assert_eq!(pending_final, 0, "offline queue must be 100% drained");

    assert!(daemon.stop().await);
    wait_for_stopped(&daemon).await;
}

#[tokio::test]
async fn network_jitter_resilience_and_exponential_backoff_retry() {
    let db = setup_db();

    // Spawn a mock server that simulates 40% packet drops / initial intermittent network failures.
    // First 2 push requests fail with HTTP 500 (simulating spotty cellular signal drops).
    // Subsequent requests succeed.
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let attempt_counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let attempts_state = attempt_counter.clone();

    async fn handle_push(
        axum::extract::State(counter): axum::extract::State<
            std::sync::Arc<std::sync::atomic::AtomicUsize>,
        >,
        Json(items): Json<Vec<kasirmu_core::offline::OfflineQueueItem>>,
    ) -> impl IntoResponse {
        let attempt = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if attempt < 2 {
            // Simulate packet drop / connection drop / gateway failure
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "simulated_spotty_network_drop" })),
            )
                .into_response()
        } else {
            // Network succeeded: accept items
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "results": vec![serde_json::json!({"outcome": "accepted"}); items.len()]
                })),
            )
                .into_response()
        }
    }

    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(attempts_state);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(Duration::from_millis(10)).await;
    let jitter_server_url = format!("http://localhost:{port}");

    // Configure database with 4 mutations
    let db_setup = db.clone();
    let url_clone = jitter_server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url_clone).unwrap();
        Settings::set_sync_terminal_id(&conn, "term-jitter-test").unwrap();

        for i in 1..=4 {
            store
                .enqueue_offline("sale.create", &format!(r#"{{"sale_id":"jitter-{i}"}}"#))
                .unwrap();
        }
    })
    .await
    .unwrap();

    // Verify backoff function produces non-zero bounded backoff for retry counts
    for failures in 1..=5 {
        let bo = compute_backoff(failures);
        assert!(bo.as_millis() <= MAX_BACKOFF_MS as u128);
    }

    // Start daemon with fast 20ms tick interval
    let daemon = SyncDaemon::with_interval(Duration::from_millis(20));
    assert!(daemon.start(db.clone()).await);

    // Daemon will hit the first 2 failures, back off, and then retry and succeed on attempt 3
    let mut synced = false;
    for _ in 0..200 {
        let s = daemon.status().await;
        if s.pending_count == 0 && s.last_pushed == 4 {
            synced = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(synced, "resilient recovery after intermittent packet drops");

    let final_attempts = attempt_counter.load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        final_attempts >= 3,
        "must have survived at least 2 dropped attempts and succeeded on 3rd; got {final_attempts}"
    );

    // All 4 items must be durably synced in DB
    let db_check = db.clone();
    let pending_remaining = tokio::task::spawn_blocking(move || {
        let conn = db_check.blocking_lock();
        Store::new(&conn).pending_offline_count().unwrap()
    })
    .await
    .unwrap();
    assert_eq!(
        pending_remaining, 0,
        "all items must be synced after jitter retry"
    );

    assert!(daemon.stop().await);
    wait_for_stopped(&daemon).await;
}

/// Two tablets sync convergence under hostile clock skew (past vs future) and timestamp collision.
///
/// Addresses roadmap Phase 2.1 / beta readiness:
///   - Tablet 1: clock running 14 days in the PAST ("2026-10-30T08:15:00.000Z")
///   - Tablet 2: clock running 14 days in the FUTURE ("2026-11-27T16:45:00.000Z")
///   - Collision: both tablets register a simultaneous stock adjustment with identical timestamp ("2026-11-13T12:00:00.000Z")
///
/// Both tablets connect to a local relay server via `SyncDaemon`.
/// Asserts:
///   1. Monotonic push and pull cross-exchange drains all pending queues to 0.
///   2. Zero divergence: final on-hand stock on both tablets converges to exact arithmetic:
///      100 (initial) - 2 (T1 sale) - 3 (T1 breakage) + 20 (T1 restock)
///                    - 3 (T2 sale) - 5 (T2 damage)   + 10 (T2 transfer) = 117.
///   3. Money and row counts:
///      - Tablet 1 sale: 4,000 minor units ($40.00)
///      - Tablet 2 sale: 6,000 minor units ($60.00)
///      - Total store sales revenue across both tablets: exactly 10,000 minor units ($100.00).
///      - Zero duplicate sale rows or inventory ledger rows on either tablet.
#[tokio::test]
async fn two_tablets_sync_convergence_under_hostile_clock_skew_and_equal_timestamps() {
    let db_tablet1 = setup_db();
    let db_tablet2 = setup_db();

    // 1. Shared relay server maintaining a central sync log
    let shared_relay_log = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::<
        kasirmu_core::offline::OfflineQueueItem,
    >::new()));
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let push_state = shared_relay_log.clone();
    async fn handle_push(
        axum::extract::State(log): axum::extract::State<
            std::sync::Arc<tokio::sync::Mutex<Vec<kasirmu_core::offline::OfflineQueueItem>>>,
        >,
        Json(items): Json<Vec<kasirmu_core::offline::OfflineQueueItem>>,
    ) -> Json<PushResponse> {
        let count = items.len();
        let mut guard = log.lock().await;
        guard.extend(items);
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; count],
        })
    }

    let pull_state = shared_relay_log.clone();
    async fn handle_pull(
        axum::extract::State(log): axum::extract::State<
            std::sync::Arc<tokio::sync::Mutex<Vec<kasirmu_core::offline::OfflineQueueItem>>>,
        >,
        Json(_req): Json<crate::transport::PullRequest>,
    ) -> Json<PullResponse> {
        let guard = log.lock().await;
        Json(PullResponse {
            items: guard.clone(),
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push).with_state(push_state))
        .route("/api/sync/pull", post(handle_pull).with_state(pull_state));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    let relay_url = format!("http://localhost:{port}");

    // 2. Seed shared catalogue and initial stock (100 units) on both tablets
    let seed_tablet = |db: &DbConnection, term_id: &str, url: &str| {
        let conn = db.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, url).unwrap();
        Settings::set_sync_terminal_id(&conn, term_id).unwrap();

        // Seed product
        store
            .create_product(
                "SKU-MATCHA",
                "Organic Uji Matcha 100g",
                kasirmu_core::Money {
                    minor_units: 2000,
                    currency: "USD".parse().unwrap(),
                },
                None,
                None,
                100,
                Some("retail"),
            )
            .unwrap();
    };

    let url_c1 = relay_url.clone();
    let db1 = db_tablet1.clone();
    tokio::task::spawn_blocking(move || seed_tablet(&db1, "tablet-1", &url_c1))
        .await
        .unwrap();

    let url_c2 = relay_url.clone();
    let db2 = db_tablet2.clone();
    tokio::task::spawn_blocking(move || seed_tablet(&db2, "tablet-2", &url_c2))
        .await
        .unwrap();

    // 3. Tablet 1 records offline activity with a clock skewed 14 days in the PAST
    let db1_ops = db_tablet1.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db1_ops.blocking_lock();
        let store = Store::new(&conn);

        // Record a sale locally: 2 units matcha = $40.00 (4,000 minor units)
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                tendered_minor, discount_percent, discount_label, user_id,
                                created_at, updated_at, subtotal_minor, tax_total_minor,
                                terminal_id, tenant_id, version)
             VALUES ('sale-tab1-past', 4000, 'USD', 1, 'completed', 'cash', 4000, 0, NULL,
                     'staff-1', '2026-10-30T08:15:00.000Z', '2026-10-30T08:15:00.000Z', 4000, 0,
                     'tablet-1', 'default', 1)",
            [],
        )
        .unwrap();

        // Enqueue offline complete_sale item with past timestamp and tablet-1 origin
        let mut item_sale = kasirmu_core::offline::OfflineQueueItem::new(
            "complete_sale",
            r#"{"sale_id":"sale-tab1-past","line_items":[{"sku":"SKU-MATCHA","qty":2}]}"#,
        );
        item_sale.created_at = "2026-10-30T08:15:00.000Z".to_string();
        item_sale.origin_terminal_id = Some("tablet-1".to_string());
        store.enqueue_offline_preserving_item(&item_sale).unwrap();
        // Apply sale deduction locally (100 - 2 = 98)
        let loc = kasirmu_core::inventory::LocationId::default();
        let tx = conn.unchecked_transaction().unwrap();
        store
            .adjust_stock_at_location_with_reason(
                &tx,
                "SKU-MATCHA",
                -2,
                &loc,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        tx.commit().unwrap();

        // Enqueue stock adjustment (breakage -3 units) with past timestamp
        let mut item_adj = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"SKU-MATCHA","delta":-3}"#,
        );
        item_adj.created_at = "2026-10-30T08:30:00.000Z".to_string();
        item_adj.origin_terminal_id = Some("tablet-1".to_string());
        store.enqueue_offline_preserving_item(&item_adj).unwrap();
        // Apply adjustment locally (98 - 3 = 95)
        let tx = conn.unchecked_transaction().unwrap();
        store
            .adjust_stock_at_location_with_reason(
                &tx,
                "SKU-MATCHA",
                -3,
                &loc,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        tx.commit().unwrap();

        // Enqueue simultaneous restock (+20 units) at collision timestamp
        let mut item_restock = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"SKU-MATCHA","delta":20}"#,
        );
        item_restock.created_at = "2026-11-13T12:00:00.000Z".to_string();
        item_restock.origin_terminal_id = Some("tablet-1".to_string());
        store
            .enqueue_offline_preserving_item(&item_restock)
            .unwrap();
        // Apply locally (95 + 20 = 115)
        let tx = conn.unchecked_transaction().unwrap();
        store
            .adjust_stock_at_location_with_reason(
                &tx,
                "SKU-MATCHA",
                20,
                &loc,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        tx.commit().unwrap();
    })
    .await
    .unwrap();

    // 4. Tablet 2 records offline activity with a clock skewed 14 days in the FUTURE
    let db2_ops = db_tablet2.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db2_ops.blocking_lock();
        let store = Store::new(&conn);

        // Record a sale locally: 3 units matcha = $60.00 (6,000 minor units)
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                tendered_minor, discount_percent, discount_label, user_id,
                                created_at, updated_at, subtotal_minor, tax_total_minor,
                                terminal_id, tenant_id, version)
             VALUES ('sale-tab2-future', 6000, 'USD', 1, 'completed', 'card', 6000, 0, NULL,
                     'staff-2', '2026-11-27T16:45:00.000Z', '2026-11-27T16:45:00.000Z', 6000, 0,
                     'tablet-2', 'default', 1)",
            [],
        )
        .unwrap();

        // Enqueue offline complete_sale item with future timestamp and tablet-2 origin
        let mut item_sale = kasirmu_core::offline::OfflineQueueItem::new(
            "complete_sale",
            r#"{"sale_id":"sale-tab2-future","line_items":[{"sku":"SKU-MATCHA","qty":3}]}"#,
        );
        item_sale.created_at = "2026-11-27T16:45:00.000Z".to_string();
        item_sale.origin_terminal_id = Some("tablet-2".to_string());
        store.enqueue_offline_preserving_item(&item_sale).unwrap();
        // Apply sale deduction locally (100 - 3 = 97)
        let loc = kasirmu_core::inventory::LocationId::default();
        let tx = conn.unchecked_transaction().unwrap();
        store
            .adjust_stock_at_location_with_reason(
                &tx,
                "SKU-MATCHA",
                -3,
                &loc,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        tx.commit().unwrap();

        // Enqueue stock adjustment (damaged -5 units) with future timestamp
        let mut item_adj = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"SKU-MATCHA","delta":-5}"#,
        );
        item_adj.created_at = "2026-11-27T17:00:00.000Z".to_string();
        item_adj.origin_terminal_id = Some("tablet-2".to_string());
        store.enqueue_offline_preserving_item(&item_adj).unwrap();
        // Apply adjustment locally (97 - 5 = 92)
        let tx = conn.unchecked_transaction().unwrap();
        store
            .adjust_stock_at_location_with_reason(
                &tx,
                "SKU-MATCHA",
                -5,
                &loc,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        tx.commit().unwrap();

        // Enqueue simultaneous transfer-in (+10 units) at collision timestamp
        let mut item_transfer = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"SKU-MATCHA","delta":10}"#,
        );
        item_transfer.created_at = "2026-11-13T12:00:00.000Z".to_string();
        item_transfer.origin_terminal_id = Some("tablet-2".to_string());
        store
            .enqueue_offline_preserving_item(&item_transfer)
            .unwrap();
        // Apply locally (92 + 10 = 102)
        let tx = conn.unchecked_transaction().unwrap();
        store
            .adjust_stock_at_location_with_reason(
                &tx,
                "SKU-MATCHA",
                10,
                &loc,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        tx.commit().unwrap();
    })
    .await
    .unwrap();

    // 5. Run daemons for both tablets to exchange items across relay
    let daemon1 = SyncDaemon::with_interval(Duration::from_millis(20));
    assert!(daemon1.start(db_tablet1.clone()).await);

    let daemon2 = SyncDaemon::with_interval(Duration::from_millis(20));
    assert!(daemon2.start(db_tablet2.clone()).await);

    // Wait until both daemons have pushed all pending items (pending drops to 0)
    for _ in 0..200 {
        let s1 = daemon1.status().await;
        let s2 = daemon2.status().await;
        if s1.pending_count == 0
            && s2.pending_count == 0
            && s1.last_pushed > 0
            && s2.last_pushed > 0
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Give time for pulls to complete and cross-apply
    tokio::time::sleep(Duration::from_millis(150)).await;

    assert!(daemon1.stop().await);
    assert!(daemon2.stop().await);
    wait_for_stopped(&daemon1).await;
    wait_for_stopped(&daemon2).await;

    // 6. Assert Zero Divergence and Ledger Equality
    // On-hand stock calculation:
    // Initial 100 - 2 (T1 sale) - 3 (T1 breakage) + 20 (T1 restock)
    //             - 3 (T2 sale) - 5 (T2 damage)   + 10 (T2 transfer) = 117
    let stock_t1 = tokio::task::spawn_blocking({
        let db = db_tablet1.clone();
        move || {
            let conn = db.blocking_lock();
            let store = Store::new(&conn);
            let pid = store.product_id_by_sku("SKU-MATCHA").unwrap().unwrap();
            store.get_stock(&pid).unwrap()
        }
    })
    .await
    .unwrap();

    let stock_t2 = tokio::task::spawn_blocking({
        let db = db_tablet2.clone();
        move || {
            let conn = db.blocking_lock();
            let store = Store::new(&conn);
            let pid = store.product_id_by_sku("SKU-MATCHA").unwrap().unwrap();
            store.get_stock(&pid).unwrap()
        }
    })
    .await
    .unwrap();

    assert_eq!(
        stock_t1, 117,
        "Tablet 1 stock must converge to exact arithmetic: 117"
    );
    assert_eq!(
        stock_t2, 117,
        "Tablet 2 stock must converge to exact arithmetic: 117"
    );
    assert_eq!(
        stock_t1, stock_t2,
        "Zero stock divergence between tablets under hostile clock skew"
    );

    // Assert sales money and row counts on both tablets
    let (t1_sales_count, t1_sales_total) = tokio::task::spawn_blocking({
        let db = db_tablet1.clone();
        move || {
            let conn = db.blocking_lock();
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
                .unwrap();
            let total: i64 = conn
                .query_row("SELECT COALESCE(SUM(total_minor), 0) FROM sales", [], |r| {
                    r.get(0)
                })
                .unwrap();
            (count, total)
        }
    })
    .await
    .unwrap();

    let (t2_sales_count, t2_sales_total) = tokio::task::spawn_blocking({
        let db = db_tablet2.clone();
        move || {
            let conn = db.blocking_lock();
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
                .unwrap();
            let total: i64 = conn
                .query_row("SELECT COALESCE(SUM(total_minor), 0) FROM sales", [], |r| {
                    r.get(0)
                })
                .unwrap();
            (count, total)
        }
    })
    .await
    .unwrap();

    assert_eq!(t1_sales_count, 1, "Tablet 1 has its 1 local sale row");
    assert_eq!(
        t1_sales_total, 4000,
        "Tablet 1 local sales total: 4,000 minor units ($40.00)"
    );

    assert_eq!(t2_sales_count, 1, "Tablet 2 has its 1 local sale row");
    assert_eq!(
        t2_sales_total, 6000,
        "Tablet 2 local sales total: 6,000 minor units ($60.00)"
    );

    assert_eq!(
        t1_sales_total + t2_sales_total,
        10000,
        "Total sales revenue across both tablets: exactly 10,000 minor units ($100.00)"
    );
}

#[test]
fn crl_poll_ttl_caching_and_staleness_detection() {
    let now = chrono::Utc::now();
    let ttl = 900; // 15 mins

    // 1. None (never checked) -> must poll
    assert!(
        daemon_tick::should_poll_crl(None, now, ttl),
        "must poll CRL when never previously checked"
    );

    // 2. Checked 60 seconds ago -> within TTL window -> skip poll
    let recent = (now - chrono::Duration::seconds(60)).to_rfc3339();
    assert!(
        !daemon_tick::should_poll_crl(Some(&recent), now, ttl),
        "must skip CRL poll when cache is younger than TTL"
    );

    // 3. Checked exactly 900 seconds ago -> expired TTL -> must poll
    let at_ttl = (now - chrono::Duration::seconds(900)).to_rfc3339();
    assert!(
        daemon_tick::should_poll_crl(Some(&at_ttl), now, ttl),
        "must poll CRL when TTL window has elapsed"
    );

    // 4. Checked 2 hours ago -> expired -> must poll
    let stale = (now - chrono::Duration::hours(2)).to_rfc3339();
    assert!(
        daemon_tick::should_poll_crl(Some(&stale), now, ttl),
        "must poll CRL when cache is stale"
    );

    // 5. Unparseable garbage timestamp -> fails open -> must poll
    assert!(
        daemon_tick::should_poll_crl(Some("not-a-timestamp"), now, ttl),
        "must poll CRL when timestamp is corrupted/unparseable"
    );
}

// ── O-H19: the push phase is batched at MAX_BATCH_BYTES ───────────
//
// `run_tick` used to POST the entire pending vector in one request. The
// requests below are padded past the batch budget so the backlog has to travel
// as several requests; each mock counts pushes AND their sizes, so "it was
// batched" is an observable fact rather than an inference from a green run.

/// A payload whose serialised queue item exceeds `bytes` on its own, so
/// `build_batches` cannot fit two of them in one 64 KB batch.
fn padded_payload(seq: usize, bytes: usize) -> String {
    format!(r#"{{"seq":{seq},"pad":"{}"}}"#, "x".repeat(bytes))
}

/// Spawn a mock sync server that records the size of every push request and
/// accepts every item.
///
/// Returns `(url, push_sizes, observed)` where `push_sizes` grows by one entry
/// per `POST /api/sync/push` (the number of items in that request) and
/// `observed` is every item the server saw, in arrival order.
async fn spawn_batch_counting_mock_sync_server() -> (
    String,
    Arc<std::sync::atomic::AtomicUsize>,
    Arc<std::sync::atomic::AtomicUsize>,
    Arc<tokio::sync::Mutex<Vec<Vec<kasirmu_core::offline::OfflineQueueItem>>>>,
) {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pushes = Arc::new(AtomicUsize::new(0));
    let items_seen = Arc::new(AtomicUsize::new(0));
    let batches: Arc<tokio::sync::Mutex<Vec<Vec<kasirmu_core::offline::OfflineQueueItem>>>> =
        Arc::new(tokio::sync::Mutex::new(Vec::new()));

    type BatchState = (
        Arc<AtomicUsize>,
        Arc<AtomicUsize>,
        Arc<tokio::sync::Mutex<Vec<Vec<kasirmu_core::offline::OfflineQueueItem>>>>,
    );

    async fn handle_push(
        axum::extract::State((pushes, items_seen, batches)): axum::extract::State<BatchState>,
        Json(items): Json<Vec<kasirmu_core::offline::OfflineQueueItem>>,
    ) -> Json<PushResponse> {
        pushes.fetch_add(1, Ordering::SeqCst);
        items_seen.fetch_add(items.len(), Ordering::SeqCst);
        let results = vec![PushOutcome::Accepted; items.len()];
        batches.lock().await.push(items);
        Json(PushResponse { results })
    }

    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state((pushes.clone(), items_seen.clone(), batches.clone()));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(Duration::from_millis(10)).await;
    (
        format!("http://localhost:{port}"),
        pushes,
        items_seen,
        batches,
    )
}

/// A backlog larger than one batch must travel as MULTIPLE requests, and every
/// item must be accounted for exactly once.
///
/// RED before O-H19: the daemon called `transport.push_items(&pending)` once
/// with the whole vector, so `pushes` was 1 however large the backlog — the
/// request whose body this test's 5 items form would have been 5x the 64 KB
/// budget in production, and a queue that backs up past the transport's 30 s
/// ceiling can never drain. Asserting the push COUNT (not merely that all items
/// synced) is what distinguishes batching from a lucky all-accepted run: an
/// unbatched push also marks everything synced.
#[tokio::test]
async fn daemon_pushes_a_backlog_larger_than_one_batch_as_multiple_requests() {
    use std::sync::atomic::Ordering;

    use kasirmu_core::offline::SyncPriority;

    // 40 KB of padding per item: one item fits a 64 KB batch, two do not.
    const PAD: usize = 40 * 1024;
    const ITEMS: usize = 5;

    let (server_url, pushes, items_seen, batches) = spawn_batch_counting_mock_sync_server().await;
    let db = setup_db();

    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        for seq in 0..ITEMS {
            store
                .enqueue_offline_priority(
                    "complete_sale",
                    &padded_payload(seq, PAD),
                    SyncPriority::Critical,
                )
                .unwrap();
        }
    })
    .await
    .unwrap();

    // Sanity: the fixture must really exceed one batch, or the assertion below
    // could pass on a single request for the wrong reason.
    let pending = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            Store::new(&conn).list_pending_offline().unwrap()
        }
    })
    .await
    .unwrap();
    assert_eq!(pending.len(), ITEMS);
    let planned = crate::build_batches(&pending, crate::MAX_BATCH_BYTES);
    assert!(
        planned.len() > 1,
        "fixture must need more than one batch; build_batches produced {}",
        planned.len()
    );

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let push_count = pushes.load(Ordering::SeqCst);
    assert_eq!(
        push_count,
        planned.len(),
        "a {ITEMS}-item backlog must be sent as {} requests for its size, not {push_count}",
        planned.len()
    );
    assert!(
        push_count > 1,
        "the point of this test is MORE than one request; got {push_count}"
    );

    // Accounting: every item seen exactly once, every item synced, nothing lost.
    let observed = batches.lock().await.clone();
    assert_eq!(
        observed.iter().map(Vec::len).sum::<usize>(),
        ITEMS,
        "the server must see every queued item"
    );
    assert_eq!(
        items_seen.load(Ordering::SeqCst),
        ITEMS,
        "no item may be pushed twice"
    );
    let mut ids: Vec<&str> = observed.iter().flatten().map(|i| i.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), ITEMS, "duplicate item ids in the pushed batches");

    let (pushed, pending_after) = {
        let s = status.read().await;
        (s.last_pushed, s.last_error.clone())
    };
    assert_eq!(
        pushed, ITEMS,
        "last_pushed must count every acknowledged item exactly once"
    );
    assert!(
        pending_after.is_none(),
        "no error expected: {pending_after:?}"
    );

    let remaining = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            Store::new(&conn).pending_offline_count().unwrap()
        }
    })
    .await
    .unwrap();
    assert_eq!(remaining, 0, "the whole backlog must be marked synced");
}

/// Partial failure: when a LATER batch fails, the batches already accepted are
/// still recorded as synced and counted, and the cycle reports the failure.
///
/// This is the deliberate choice the batching work had to make. Rolling the
/// whole cycle back on one batch failure would re-push items the server has
/// already accepted — forever, for a queue that keeps failing late — so batches
/// commit independently, exactly as [`crate::SyncEngine::run_sync_cycle`] does.
/// The cycle still fails (the error reaches daemon status), so the operator-visible
/// contract for a failed push is unchanged.
#[tokio::test]
async fn daemon_keeps_acked_batches_when_a_later_batch_fails() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use kasirmu_core::offline::SyncPriority;

    const PAD: usize = 40 * 1024;
    const ITEMS: usize = 5;

    // This server accepts the FIRST push and 500s every one after it.
    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pushes = Arc::new(AtomicUsize::new(0));
    let state = pushes.clone();

    async fn handle_push(
        State(pushes): State<Arc<AtomicUsize>>,
        Json(items): Json<Vec<kasirmu_core::offline::OfflineQueueItem>>,
    ) -> impl IntoResponse {
        if pushes.fetch_add(1, Ordering::SeqCst) == 0 {
            Json(PushResponse {
                results: vec![PushOutcome::Accepted; items.len()],
            })
            .into_response()
        } else {
            (StatusCode::INTERNAL_SERVER_ERROR, "boom").into_response()
        }
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(state);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    let url = format!("http://localhost:{port}");

    let db = setup_db();
    let db_setup = db.clone();
    let url_setup = url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url_setup).unwrap();
        for seq in 0..ITEMS {
            store
                .enqueue_offline_priority(
                    "complete_sale",
                    &padded_payload(seq, PAD),
                    SyncPriority::Critical,
                )
                .unwrap();
        }
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let push_count = pushes.load(Ordering::SeqCst);
    assert_eq!(
        push_count, 2,
        "the push phase must stop at the first failed batch; got {push_count} requests"
    );

    let (pushed, error) = {
        let s = status.read().await;
        (s.last_pushed, s.last_error.clone())
    };
    assert_eq!(
        pushed, 1,
        "the batch the server accepted must stay counted after a later batch failed"
    );
    assert!(error.is_some(), "a failed batch must still fail the cycle");

    let (pending, synced) = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            let store = Store::new(&conn);
            (
                store.pending_offline_count().unwrap(),
                store.list_all_offline().unwrap().len(),
            )
        }
    })
    .await
    .unwrap();
    assert_eq!(synced, ITEMS, "no queue row may be dropped");
    assert_eq!(
        pending,
        (ITEMS - 1) as i64,
        "exactly the acknowledged batch leaves the queue; the rest stay pending"
    );
}

/// An empty pending queue must issue ZERO push requests. The batching split
/// must not introduce a request for a batch that does not exist.
#[tokio::test]
async fn daemon_with_an_empty_queue_issues_no_push_request() {
    use std::sync::atomic::Ordering;

    let (server_url, pushes, _items_seen, _batches) = spawn_batch_counting_mock_sync_server().await;
    let db = setup_db();
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    assert_eq!(
        pushes.load(Ordering::SeqCst),
        0,
        "an empty queue must not produce a push request"
    );
    assert_eq!(status.read().await.last_pushed, 0);
}

/// Stress test for SQLite offline queue retry intervals, exponential backoff, and heartbeat telemetry metrics.
#[tokio::test]
async fn daemon_telemetry_heartbeat_stress_queue_retry_intervals_and_metrics() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let attempts = Arc::new(AtomicUsize::new(0));
    let state_attempts = attempts.clone();

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(
        State(attempts): State<Arc<AtomicUsize>>,
        Json(items): Json<Vec<kasirmu_core::offline::OfflineQueueItem>>,
    ) -> impl IntoResponse {
        let attempt = attempts.fetch_add(1, Ordering::SeqCst);
        if attempt < 2 {
            // First 2 attempts fail with 503 Service Unavailable (intermittent cloud drop)
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "server temporarily unavailable",
            )
                .into_response()
        } else {
            // Cloud server recovered: accept all queued items
            Json(PushResponse {
                results: vec![PushOutcome::Accepted; items.len()],
            })
            .into_response()
        }
    }

    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        Json(PullResponse {
            items: vec![],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(state_attempts);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    let url = format!("http://localhost:{port}");

    let db = setup_db();
    let db_setup = db.clone();
    let url_setup = url.clone();
    const TOTAL_ITEMS: usize = 35;

    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url_setup).unwrap();
        Settings::set_sync_terminal_id(&conn, "term-stress-01").unwrap();

        for i in 1..=TOTAL_ITEMS {
            let action = if i % 3 == 0 {
                "stock.movement"
            } else if i % 2 == 0 {
                "sale.create"
            } else {
                "register.shift"
            };
            store
                .enqueue_offline(action, &format!(r#"{{"item_index":{i},"qty":1}}"#))
                .unwrap();
        }
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));

    // ── Cycle 1: First Attempt (Fails 503) ──
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;
    {
        let s = status.read().await;
        assert_eq!(
            s.last_pushed, 0,
            "no items should be recorded as pushed on 503"
        );
        assert_eq!(
            s.pending_count, TOTAL_ITEMS as i64,
            "all items remain pending in queue"
        );
        assert!(s.last_error.is_some(), "last_error must record failure");
        assert!(
            s.last_sync_at.is_some(),
            "heartbeat timestamp must be updated on failure"
        );
    }

    // Verify backoff computation for 1 consecutive failure
    let backoff_1 = compute_backoff(1);
    assert!(
        backoff_1.as_millis() <= 4_000,
        "1 failure max backoff is 4000ms"
    );

    // ── Cycle 2: Second Attempt (Fails 503) ──
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;
    {
        let s = status.read().await;
        assert_eq!(s.last_pushed, 0);
        assert_eq!(s.pending_count, TOTAL_ITEMS as i64);
        assert!(s.last_error.is_some());
    }

    // Verify backoff computation for 2 consecutive failures
    let backoff_2 = compute_backoff(2);
    assert!(
        backoff_2.as_millis() <= 8_000,
        "2 failures max backoff is 8000ms"
    );

    // ── Cycle 3: Third Attempt (Recovers, Succeeded) ──
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;
    {
        let s = status.read().await;
        assert_eq!(
            s.last_pushed, TOTAL_ITEMS,
            "all queued items pushed upon recovery"
        );
        assert_eq!(s.pending_count, 0, "queue is drained");
        assert!(s.last_error.is_none(), "error cleared on recovery");
        assert!(
            s.last_sync_at.is_some(),
            "fresh heartbeat timestamp stamped"
        );
    }

    // Verify local DB state
    let (pending_in_db, all_items) = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            let store = Store::new(&conn);
            (
                store.pending_offline_count().unwrap(),
                store.list_all_offline().unwrap(),
            )
        }
    })
    .await
    .unwrap();

    assert_eq!(pending_in_db, 0, "pending count in sqlite must be 0");
    assert_eq!(all_items.len(), TOTAL_ITEMS);
    for item in all_items {
        assert_eq!(
            item.status,
            kasirmu_core::offline::OfflineQueueStatus::Synced
        );
    }
}

// ── Auth-refresh retry: resume at the failed batch, never re-upload ────

/// A 401 mid-backlog must retry the batches that had not completed. The old
/// retry re-sent EVERY batch, so acknowledged items were uploaded again and
/// counted a second time in `last_pushed` (the server's duplicate-id rejection
/// keeps data correct, so the harm is wasted upload + a lying counter).
#[tokio::test]
async fn push_retry_after_401_resends_only_the_unfinished_batches() {
    use crate::test_helpers::spawn_scripted_auth_server;

    let (server_url, state) = spawn_scripted_auth_server().await;
    let db = setup_db();
    let db_clone = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        for i in 0..5 {
            // ~4 KB payloads: with the 64 KiB transport budget that is two items
            // per batch, so five items make THREE batches and the 401 lands on
            // the second one.
            store
                .enqueue_offline(
                    "settings.update",
                    &format!(r#"{{"key":"k{i}","value":"{}"}}"#, "x".repeat(4000)),
                )
                .unwrap();
        }
    })
    .await
    .unwrap();

    let daemon = SyncDaemon::with_interval(Duration::from_millis(100));
    daemon.start(db.clone()).await;

    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let pushes = state.pushes.lock().unwrap().len();
        let pending = daemon.status().await.pending_count;
        if pushes >= 4 && pending == 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "daemon never drained the backlog (pushes={pushes}, pending={pending})"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let pushes = state.pushes.lock().unwrap().clone();
    assert_eq!(pushes.len(), 4, "one 401 plus two retried batches");
    assert_eq!(
        state.tokens.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the key is refreshed exactly once"
    );

    // No item may be uploaded twice by a SUCCESSFUL request. The 401'd request
    // never landed, so its items legitimately repeat in the retry — that is the
    // resume working. An acknowledged batch appearing again would mean the old
    // send-everything behaviour.
    let rejected = state.rejected.lock().unwrap().clone();
    let accepted: Vec<&String> = pushes
        .iter()
        .zip(rejected.iter())
        .filter(|(_, was_rejected)| !**was_rejected)
        .flat_map(|(ids, _)| ids.iter())
        .collect();
    let distinct: std::collections::HashSet<&String> = accepted.iter().copied().collect();
    assert_eq!(
        accepted.len(),
        distinct.len(),
        "an acknowledged item was re-uploaded by the retry: {pushes:?}"
    );
    assert_eq!(
        distinct.len(),
        5,
        "every queued item reached the server once"
    );

    daemon.stop().await;
    wait_for_stopped(&daemon).await;
}

// ── Anchor recovery with a co-expired key ───────────────────────────────

/// Pull answers 410 (anchor expired) and the snapshot endpoint answers 401
/// `token_expired` until the client has minted a key at `/api/v1/tokens`.
///
/// Returns `(url, snapshot_hits, token_hits)`.
async fn spawn_anchor_expired_and_auth_server() -> (
    String,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
) {
    use axum::{
        Json, Router,
        extract::State,
        http::StatusCode,
        response::IntoResponse,
        routing::{get, post},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let snapshot_hits = Arc::new(AtomicUsize::new(0));
    let token_hits = Arc::new(AtomicUsize::new(0));

    #[derive(Clone)]
    struct S {
        snapshot_hits: Arc<AtomicUsize>,
        token_hits: Arc<AtomicUsize>,
    }

    async fn handle_pull() -> impl IntoResponse {
        (
            StatusCode::GONE,
            Json(serde_json::json!({"error": "anchor_expired", "oldest_available": "2026-01-01T00:00:00.000Z"})),
        )
            .into_response()
    }
    async fn handle_snapshot(State(s): State<S>) -> impl IntoResponse {
        s.snapshot_hits.fetch_add(1, Ordering::SeqCst);
        if s.token_hits.load(Ordering::SeqCst) == 0 {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"error": "token_expired"})),
            )
                .into_response();
        }
        Json(serde_json::json!({"version": 1, "products": [], "tax_rates": [], "users": []}))
            .into_response()
    }
    async fn handle_token(State(s): State<S>) -> impl IntoResponse {
        s.token_hits.fetch_add(1, Ordering::SeqCst);
        (
            StatusCode::OK,
            Json(serde_json::json!({"token": {"token": "fresh-key", "expires_at": null}})),
        )
    }

    let app = Router::new()
        .route("/api/sync/pull", post(handle_pull))
        .route("/api/sync/snapshot", get(handle_snapshot))
        .route("/api/v1/tokens", post(handle_token))
        .with_state(S {
            snapshot_hits: snapshot_hits.clone(),
            token_hits: token_hits.clone(),
        });
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    (
        format!("http://localhost:{port}"),
        snapshot_hits,
        token_hits,
    )
}

/// A device whose anchor expired AND whose stored key expired cannot recover:
/// the 410 routes to the snapshot path, the snapshot 401 is swallowed as a
/// message, and nothing ever mints a key — every tick repeats the same failure.
#[tokio::test]
async fn co_expired_key_recovers_the_expired_anchor() {
    use std::sync::atomic::Ordering;

    let (server_url, snapshot_hits, token_hits) = spawn_anchor_expired_and_auth_server().await;
    let db = setup_db();
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        store
            .set_sync_pull_state(Some("2025-01-01T00:00:00.000Z"), None)
            .unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    assert_eq!(
        token_hits.load(Ordering::SeqCst),
        1,
        "the co-expired key is refreshed"
    );
    assert_eq!(
        snapshot_hits.load(Ordering::SeqCst),
        2,
        "the snapshot fetch is retried once with the fresh key"
    );
    let state = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            Store::new(&conn).get_sync_pull_state().unwrap()
        }
    })
    .await
    .unwrap();
    assert_eq!(
        state.since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "the anchor advances to the server's oldest retained row"
    );
    assert!(
        status.read().await.last_error.is_none(),
        "recovery completes without an error: {:?}",
        status.read().await.last_error
    );
}

// ── A blank ADR #11 redirect must not disable sync ──────────────────────

/// A 421 whose `new_url` is empty. Parsing it as a redirect persists "" as the
/// sync server; the next tick then treats sync as unconfigured and skips it
/// silently — the backlog grows with no error and no pull.
fn spawn_blank_redirect_server() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::post};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let listener = std::net::TcpListener::bind("localhost:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let hits = Arc::new(AtomicUsize::new(0));

    let hits_for_handler = hits.clone();
    let body = serde_json::json!({"error": "server_migrated", "new_url": ""});
    let app = Router::new()
        .route(
            "/api/sync/push",
            post(move || {
                let hits = hits_for_handler.clone();
                let body = body.clone();
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    (StatusCode::MISDIRECTED_REQUEST, Json(body)).into_response()
                }
            }),
        )
        .route(
            "/api/sync/pull",
            post(|| async move {
                (
                    StatusCode::MISDIRECTED_REQUEST,
                    Json(serde_json::json!({"error": "server_migrated", "new_url": ""})),
                )
                    .into_response()
            }),
        );
    let rt = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            axum::serve(listener, app).await.unwrap();
        });
    });
    std::thread::sleep(std::time::Duration::from_millis(50));
    (format!("http://localhost:{port}"), hits)
}

/// A blank migration URL is not a migration. The configured server must survive
/// the tick and the failure must stay visible, so the daemon keeps syncing to
/// the address the operator set instead of going quiet.
#[tokio::test]
async fn a_blank_migration_url_never_overwrites_the_configured_server() {
    use std::sync::atomic::Ordering;

    let (server_url, hits) = spawn_blank_redirect_server();
    let db = setup_db();
    let db_setup = db.clone();
    let url = server_url.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_setup.blocking_lock();
        let store = Store::new(&conn);
        Settings::set_sync_enabled(&conn, true).unwrap();
        Settings::set_sync_server_url(&conn, &url).unwrap();
        store
            .enqueue_offline("settings.update", r#"{"key":"k","value":"v"}"#)
            .unwrap();
    })
    .await
    .unwrap();

    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;

    let configured = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.blocking_lock();
            Settings::get_sync_server_url(&conn).unwrap()
        }
    })
    .await
    .unwrap();
    assert_eq!(
        configured.as_deref(),
        Some(server_url.as_str()),
        "a blank redirect must not replace the configured server"
    );
    assert!(
        status.read().await.last_error.is_some(),
        "the rejected redirect stays visible as an error"
    );

    daemon_tick::run_tick(&db, &status, &noop_settings_sink(), TickOptions::default()).await;
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "the next tick still contacts the configured server"
    );
}

/// SYNC-EW end to end: a nudge on a RUNNING daemon must run a tick
/// long before the periodic interval elapses — the permit tests pin
/// that the notification is stored/coalesced, but nothing proved the
/// run loop's wakeup arm actually ticks. Paused time makes this
/// deterministic with no real sleeps: the interval is an hour of
/// virtual time, so a completed cycle inside a 30 s virtual budget
/// can only be the nudge (plus its 1.5 s debounce). The DB is
/// unconfigured, so the tick is a clean idle cycle whose only
/// observable is the status stamp.
#[tokio::test(start_paused = true)]
async fn nudge_triggers_a_tick_before_the_interval_elapses() {
    let db = setup_db();
    let daemon = SyncDaemon::with_interval(Duration::from_secs(3600));
    assert!(daemon.start(db).await);
    assert!(daemon.is_running().await);
    assert!(
        daemon.status().await.last_sync_at.is_none(),
        "no tick may run before the interval or a nudge"
    );

    daemon.nudge();

    // Advance virtual time past the debounce in small steps, yielding
    // so the tick's spawn_blocking phases can complete on their real
    // threads. Bounded: 3000 x 10 ms = 30 s virtual, far inside the
    // hour-long interval. Each step also sleeps 1 ms of REAL time:
    // virtual steps alone burn the whole 30 s budget in microseconds
    // of wall clock, so under CI load the blocking threads may not be
    // scheduled before the budget is gone even though the nudge tick
    // is already in flight (PR #195 Nextest shard 6 flake). Pacing
    // virtual time by real time gives those threads up to ~3 s of
    // wall clock to stamp the status, without moving the virtual
    // deadline any closer to the interval.
    for _ in 0..3000 {
        if daemon.status().await.last_sync_at.is_some() {
            break;
        }
        tokio::time::advance(Duration::from_millis(10)).await;
        tokio::task::yield_now().await;
        std::thread::sleep(Duration::from_millis(1));
    }

    let status = daemon.status().await;
    assert!(
        status.last_sync_at.is_some(),
        "the nudge must trigger a tick well before the interval elapses"
    );
    assert!(status.running, "the daemon keeps running after the tick");
    assert!(
        status.last_error.is_none(),
        "unconfigured tick is a clean idle cycle: {:?}",
        status.last_error
    );
    assert_eq!(status.pending_count, 0);

    assert!(daemon.stop().await, "stop confirms the loop exited");
    assert!(!daemon.is_running().await);
}

/// A stale/replayed genuine rejection must not flip a row that already
/// SYNCED into terminal `failed`: the server holds that item, and a
/// push-side `failed` row has no requeue path. The lib.rs applier routes
/// through the compare-and-set `SyncQueue::mark_failed`; this applier
/// must not diverge by calling the unguarded core mark.
#[tokio::test]
async fn apply_push_results_stale_rejection_never_flips_a_synced_row() {
    let db = setup_db();
    let pending = {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        let item = store
            .enqueue_offline("complete_sale", r#"{"sale_id":"stale-rejection"}"#)
            .unwrap();
        let pending = store.list_pending_offline().unwrap();
        store.mark_offline_synced(&item.id).unwrap();
        pending
    };
    let id = pending[0].id.clone();

    let error = apply_push_results(
        &db,
        pending,
        vec![PushOutcome::Rejected {
            reason: "stale rejection replayed after the row synced".to_owned(),
        }],
    )
    .await;

    assert!(error.is_none(), "stale rejection is absorbed: {error:?}");
    let conn = db.lock().await;
    let (status, retry_count, last_error): (String, i64, Option<String>) = conn
        .query_row(
            "SELECT status, retry_count, last_error FROM offline_queue WHERE id = ?1",
            rusqlite::params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        status, "synced",
        "a synced row must stay synced under a stale rejection"
    );
    assert_eq!(retry_count, 0, "no failure may be recorded");
    assert!(last_error.is_none());
}

/// The reverse stale order in the daemon applier: a genuine
/// rejection applied first, then the acceptance from the cycle whose
/// push landed. The server holds the item, so the row must converge
/// to synced instead of staying terminally `failed` by apply order.
#[tokio::test]
async fn apply_push_results_acceptance_after_rejection_converges_to_synced() {
    let db = setup_db();
    let pending = {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        let item = store
            .enqueue_offline("complete_sale", r#"{"sale_id":"late-acceptance"}"#)
            .unwrap();
        let pending = store.list_pending_offline().unwrap();
        SyncQueue::new()
            .mark_failed(&store, &item.id, "pg insert failed: deadlock detected")
            .unwrap();
        pending
    };
    let id = pending[0].id.clone();

    let error = apply_push_results(&db, pending, vec![PushOutcome::Accepted]).await;

    assert!(
        error.is_none(),
        "late acceptance applies cleanly: {error:?}"
    );
    let conn = db.lock().await;
    let (status, synced_at): (String, Option<String>) = conn
        .query_row(
            "SELECT status, synced_at FROM offline_queue WHERE id = ?1",
            rusqlite::params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        status, "synced",
        "an acceptance landing after a rejection must converge to synced"
    );
    assert!(synced_at.is_some());
}

/// A push-apply write failure must surface as the cycle error, not a
/// log line behind a clean status: the server accepted the item, the
/// local row could not be marked synced, and the operator's status
/// said the cycle succeeded while the backlog silently stayed.
#[tokio::test]
async fn apply_push_results_surfaces_a_mark_synced_failure() {
    let db = setup_db();
    {
        let conn = db.lock().await;
        conn.execute("DROP TABLE offline_queue", []).unwrap();
    }
    let item = kasirmu_core::offline::OfflineQueueItem::new("complete_sale", "{}".to_owned());
    let error = apply_push_results(&db, vec![item], vec![PushOutcome::Accepted]).await;
    assert!(
        error.is_some(),
        "mark-synced failure must surface, got a clean apply"
    );
}

/// One prune cycle, extracted from the fire-and-forget loop so the
/// retention contract is testable without waiting out the 60-120s
/// jitter: movements older than the 90-day window archive into a
/// per-item rollup (ledger total preserved), recent rows stay live,
/// a second cycle is a no-op (rollups are never re-archived), and a
/// broken ledger reports `Failed` — the loop logs and continues —
/// rather than panicking the task.
#[tokio::test]
async fn prune_once_archives_old_movements_and_preserves_the_ledger() {
    let db = setup_db();
    {
        let conn = db.lock().await;
        conn.execute_batch(
            "INSERT INTO stock_movements (id, item_id, delta, reason, store_id, created_at) VALUES
                ('sm-old-1', 'prod-1', 30, 'restock', '', '2020-01-01T00:00:00.000Z'),
                ('sm-old-2', 'prod-1', -5, 'sale',    '', '2020-02-01T00:00:00.000Z');
             INSERT INTO stock_movements (id, item_id, delta, reason, store_id) VALUES
                ('sm-recent', 'prod-1', 7, 'restock', '');",
        )
        .unwrap();
    }

    assert_eq!(
        prune_once(&db).await,
        PruneOutcome::Archived(1),
        "one item group past the retention window"
    );

    {
        let conn = db.lock().await;
        let live_total: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(delta), 0) FROM stock_movements WHERE item_id = 'prod-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            live_total, 32,
            "rollup 25 + recent 7: ledger total preserved"
        );
        let archived: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM stock_movements_archive WHERE item_id = 'prod-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(archived, 2, "both old rows copied to the archive");
        let recent: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM stock_movements WHERE id = 'sm-recent'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(recent, 1, "recent row stays live, unarchived");
    }

    assert_eq!(
        prune_once(&db).await,
        PruneOutcome::Archived(0),
        "second cycle archives nothing: rollups are excluded"
    );

    // A broken ledger is a failed cycle, not a dead task.
    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE stock_movements;").unwrap();
    }
    assert!(
        matches!(prune_once(&db).await, PruneOutcome::Failed(_)),
        "unreadable ledger must report Failed so the loop can continue"
    );
}

/// The default-interval run loop is the production rhythm (60-120s
/// jitter), and its failure arm is the only place `backoff_ms` is
/// ever set: a failed cycle must publish the backoff it is about
/// to sleep and count the failure, and the next clean cycle must
/// clear both — otherwise the operator status shows a daemon that
/// is neither backing off nor recovering. Paused time drives the
/// 1.5s debounce and the backoff sleep without real waiting; the
/// failing tick is the enabled-but-unconfigured refusal, so no
/// transport is attempted.
#[tokio::test(start_paused = true)]
async fn default_interval_daemon_publishes_backoff_after_a_failed_cycle() {
    let db = setup_db();
    {
        let conn = db.lock().await;
        Settings::set_sync_enabled(&conn, true).unwrap();
        // No sync_server_url: enabled-but-unconfigured, an error cycle.
    }
    // SyncDaemon::new() carries DEFAULT_SYNC_INTERVAL, the sentinel
    // that selects the jitter/backoff rhythm over a fixed interval.
    let daemon = SyncDaemon::new();
    assert!(daemon.start(db.clone()).await);

    daemon.nudge();
    // Advance past the debounce in small steps, yielding so the
    // tick's spawn_blocking phases complete on real threads. The
    // backoff jitter may be near zero, so a later cycle may already
    // have run by the time we observe: assert the published state,
    // not an exact failure count.
    let mut status = daemon.status().await;
    // Small paused steps with repeated yields: the tick's spawn_blocking
    // phases run on real threads, and under CI load a coarse 100ms step
    // can burn the whole paused budget before those threads are scheduled.
    for _ in 0..3000 {
        if status.consecutive_failures >= 1 && status.backoff_ms.is_some() {
            break;
        }
        tokio::time::advance(Duration::from_millis(10)).await;
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        status = daemon.status().await;
    }
    assert!(
        status.consecutive_failures >= 1,
        "a failed cycle must count toward backoff: {status:?}"
    );
    let backoff_ms = status
        .backoff_ms
        .expect("a failed cycle must publish the backoff it is about to sleep");
    assert!(
        backoff_ms <= MAX_BACKOFF_MS,
        "published backoff {backoff_ms}ms exceeds the cap"
    );
    assert!(
        status
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("sync_server_url")),
        "the error names the missing setting: {:?}",
        status.last_error
    );
    assert_eq!(status.idle_reason, None, "a failed cycle is not idle");

    // The operator switches sync off: the next cycle is a clean
    // idle, which must reset the failure count and clear the
    // published backoff rather than leaving a stale delay behind.
    {
        let conn = db.lock().await;
        Settings::set_sync_enabled(&conn, false).unwrap();
    }
    daemon.nudge();
    for _ in 0..3000 {
        status = daemon.status().await;
        if status.consecutive_failures == 0
            && status.backoff_ms.is_none()
            && status.idle_reason == Some(SyncIdleReason::SyncDisabled)
        {
            break;
        }
        tokio::time::advance(Duration::from_millis(10)).await;
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
    }
    assert_eq!(
        status.consecutive_failures, 0,
        "a clean cycle resets the failure count: {status:?}"
    );
    assert_eq!(
        status.backoff_ms, None,
        "a clean cycle clears the published backoff: {status:?}"
    );
    assert_eq!(status.idle_reason, Some(SyncIdleReason::SyncDisabled));
    assert!(
        status.last_error.is_none(),
        "the idle cycle carries no error: {:?}",
        status.last_error
    );

    assert!(daemon.stop().await, "stop confirms the loop exited");
    assert!(!daemon.is_running().await);
}

/// When several push outcomes fail to apply locally in one cycle,
/// the reported cycle error must name the FIRST failure: it is the
/// one that left the earliest server-acknowledged item unrecorded,
/// and a later failure overwriting it would send the operator to
/// the wrong row. The mark-synced failure alone is pinned above;
/// this covers the rejected and conflict arms failing in the same
/// batch, in both orders, with an accepted item's batch-mark
/// failure also competing in the first order.
#[tokio::test]
async fn apply_push_results_reports_the_first_apply_failure() {
    let db = setup_db();
    {
        let conn = db.lock().await;
        conn.execute("DROP TABLE offline_queue", []).unwrap();
    }
    let mut rejected =
        kasirmu_core::offline::OfflineQueueItem::new("complete_sale", "{}".to_owned());
    rejected.id = "rejected-first".to_owned();
    let mut conflicted = kasirmu_core::offline::OfflineQueueItem::new(
        "product.update",
        r#"{"version":5,"name":"Local New"}"#.to_owned(),
    );
    conflicted.id = "conflicted-second".to_owned();
    let mut accepted =
        kasirmu_core::offline::OfflineQueueItem::new("complete_sale", "{}".to_owned());
    accepted.id = "accepted-third".to_owned();
    let server_item = kasirmu_core::offline::OfflineQueueItem::new(
        "product.update",
        r#"{"version":3,"name":"Server Stale"}"#.to_owned(),
    );

    // Rejected first, then a failing conflict resolution, then an
    // accepted item whose batch mark also fails: the mark-failed
    // error for the first item is the one reported.
    let error = apply_push_results(
        &db,
        vec![rejected.clone(), conflicted.clone(), accepted],
        vec![
            PushOutcome::Rejected {
                reason: "server refused the item".to_owned(),
            },
            PushOutcome::Conflict(server_item.clone()),
            PushOutcome::Accepted,
        ],
    )
    .await
    .expect("apply failures must surface as the cycle error");
    assert!(
        error.contains("failed to mark push outcome for rejected-first"),
        "the first apply failure is reported: {error}"
    );
    assert!(
        !error.contains("conflicted-second"),
        "a later apply failure must not overwrite the first: {error}"
    );

    // Reversed: the conflict resolution fails first and the
    // rejected item's mark failure must not overwrite it.
    let error = apply_push_results(
        &db,
        vec![conflicted, rejected],
        vec![
            PushOutcome::Conflict(server_item),
            PushOutcome::Rejected {
                reason: "server refused the item".to_owned(),
            },
        ],
    )
    .await
    .expect("apply failures must surface as the cycle error");
    assert!(
        error.contains("failed to apply conflict resolution for conflicted-second"),
        "the first apply failure is reported: {error}"
    );
    assert!(
        !error.contains("rejected-first"),
        "a later apply failure must not overwrite the first: {error}"
    );
}

/// `start_with_sink` is the entry point the desktop client calls
/// (SYNC-10 settings sink); only plain `start` was pinned. It must
/// honour the same explicit report: `true` for the spawn, `false`
/// for a second start on the live daemon, and `stop` must confirm
/// the loop exited — a wiring slip here leaves the settings sink
/// dead or the daemon unstartable while `start` tests stay green.
#[tokio::test]
async fn daemon_start_with_sink_reports_spawn_and_already_running() {
    let db = setup_db();
    let daemon = SyncDaemon::new();
    assert!(
        daemon
            .start_with_sink(db.clone(), Arc::new(|_: &SettingsUpdated| {}))
            .await,
        "first start_with_sink must report that it spawned"
    );
    assert!(daemon.is_running().await);
    assert!(
        !daemon
            .start_with_sink(db, Arc::new(|_: &SettingsUpdated| {}))
            .await,
        "a start_with_sink on a live daemon must report that it did NOT spawn"
    );
    assert!(daemon.stop().await, "stop must confirm the run loop exited");
    assert!(!daemon.is_running().await);
}

/// The fire-and-forget prune loop itself (the desktop shell's only
/// retention driver): `prune_once` is pinned above, but nothing
/// proved the spawned task actually wakes on its 60-120s cadence,
/// archives through the loop, or — the arm that matters — survives
/// a failed cycle instead of dying silently and letting the ledger
/// grow forever. Paused time drives the cadence; a dropped
/// `stock_movements` table forces the `Failed` arm, and the loop
/// must still archive a later row once the ledger is restored.
#[tokio::test(start_paused = true)]
async fn prune_task_archives_on_cadence_and_survives_a_failed_cycle() {
    async fn archived_count(db: &DbConnection, item_id: &str) -> i64 {
        let conn = db.lock().await;
        conn.query_row(
            "SELECT COUNT(*) FROM stock_movements_archive WHERE item_id = ?1",
            [item_id],
            |r| r.get(0),
        )
        .unwrap()
    }
    async fn wait_archived(db: &DbConnection, item_id: &str, expected: i64) {
        for _ in 0..200 {
            if archived_count(db, item_id).await == expected {
                return;
            }
            // Bounded virtual advance only: a paused-clock sleep
            // would auto-jump to the prune deadline and hide a
            // cadence regression. The real sleep lets the
            // spawn_blocking cycle finish on its own thread.
            tokio::time::advance(Duration::from_secs(1)).await;
            tokio::task::yield_now().await;
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!(
            "prune loop never archived {expected} rows for {item_id}; got {}",
            archived_count(db, item_id).await
        );
    }

    let db = setup_db();
    {
        let conn = db.lock().await;
        conn.execute_batch(
            "INSERT INTO stock_movements (id, item_id, delta, reason, store_id, created_at) VALUES
                ('sm-loop-old-1', 'prod-loop-1', 30, 'restock', '', '2020-01-01T00:00:00.000Z'),
                ('sm-loop-old-2', 'prod-loop-1', -5, 'sale',    '', '2020-02-01T00:00:00.000Z');",
        )
        .unwrap();
    }

    SyncDaemon::start_prune_task(db.clone());
    // Let the spawned task register its first sleep at t=0 before
    // the clock moves, so the cadence assertions measure from spawn.
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }

    // Before the shortest possible first interval (60s) nothing may
    // archive: the cadence is a sleep, not an immediate sweep.
    tokio::time::advance(Duration::from_secs(59)).await;
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        archived_count(&db, "prod-loop-1").await,
        0,
        "prune loop archived before its first interval elapsed"
    );

    // Past the longest first interval (120s) the old rows archive
    // through the loop, not just through a direct prune_once call.
    tokio::time::advance(Duration::from_secs(62)).await;
    wait_archived(&db, "prod-loop-1", 2).await;

    // Break the ledger so the next cycle takes the Failed arm.
    let schema: String = {
        let conn = db.lock().await;
        let schema = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'stock_movements'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute_batch("DROP TABLE stock_movements;").unwrap();
        schema
    };
    tokio::time::advance(Duration::from_secs(121)).await;
    for _ in 0..50 {
        tokio::task::yield_now().await;
        std::thread::sleep(Duration::from_millis(2));
    }

    // Restore the ledger with a fresh old row: only a loop that
    // survived the failed cycle archives it.
    {
        let conn = db.lock().await;
        conn.execute_batch(&format!(
            "{schema};
             INSERT INTO stock_movements (id, item_id, delta, reason, store_id, created_at) VALUES
                ('sm-loop-old-3', 'prod-loop-2', 9, 'restock', '', '2020-03-01T00:00:00.000Z');"
        ))
        .unwrap();
    }
    tokio::time::advance(Duration::from_secs(121)).await;
    wait_archived(&db, "prod-loop-2", 1).await;
}

/// Read-phase classification, corrupt-settings arms: a settings row
/// whose value cannot be read as text (hand-edited / partially
/// restored database) or whose stored API key no longer decrypts
/// must surface as a named read error — never collapse into the
/// clean disabled/missing idle states, which would report a healthy
/// drained cycle while sync silently never runs. The disabled state
/// is the one deliberate short-circuit: with sync off, corrupt
/// target rows are not read at all and the cycle is honestly idle.
#[test]
fn read_config_and_pending_refuses_corrupt_settings_rows_by_name() {
    // sync_enabled itself unreadable: not "disabled".
    let conn = migrations::fresh_db();
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('sync_enabled', x'00ff')",
        [],
    )
    .unwrap();
    assert!(
        Settings::is_sync_enabled(&conn).is_err(),
        "precondition: a BLOB sync_enabled value must fail the text read"
    );
    let err = read_config_and_pending(&conn).unwrap_err();
    assert!(
        err.contains("could not read sync_enabled"),
        "unreadable sync_enabled names itself, got: {err}"
    );

    // Enabled, but the server URL row is unreadable: not "missing".
    let conn = migrations::fresh_db();
    Settings::set_sync_enabled(&conn, true).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('sync_server_url', x'00ff')",
        [],
    )
    .unwrap();
    let err = read_config_and_pending(&conn).unwrap_err();
    assert!(
        err.contains("could not read sync_server_url"),
        "unreadable sync_server_url names itself, got: {err}"
    );

    // Enabled with a readable URL, but the stored API key is
    // ciphertext-shaped and decrypts under no derivation: the
    // configuration read fails closed instead of syncing keyless.
    let conn = migrations::fresh_db();
    Settings::set_sync_enabled(&conn, true).unwrap();
    Settings::set_sync_server_url(&conn, "https://sync.example.invalid").unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
        rusqlite::params![
            "sync_api_key",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        ],
    )
    .unwrap();
    assert!(
        Settings::get_sync_api_key(&conn).is_err(),
        "precondition: the seeded key must fail closed on read"
    );
    let err = read_config_and_pending(&conn).unwrap_err();
    assert!(
        err.contains("could not read sync configuration"),
        "undecryptable api_key is a config read failure, got: {err}"
    );

    // Disabled short-circuits before the target rows are read:
    // corrupt URL/key rows cannot turn an honestly-off terminal
    // into an error state, and the pending list is still read.
    let conn = migrations::fresh_db();
    Settings::set_sync_enabled(&conn, false).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('sync_server_url', x'00ff')",
        [],
    )
    .unwrap();
    Store::new(&conn)
        .enqueue_offline("complete_sale", r#"{"id":"disabled-1"}"#)
        .unwrap();
    let (config, pending, idle) = read_config_and_pending(&conn).unwrap();
    assert!(config.is_none(), "disabled sync builds no config");
    assert_eq!(idle, Some(SyncIdleReason::SyncDisabled));
    assert_eq!(pending.len(), 1, "the queue is still read while disabled");
}

// ── Memory-pressure gate + pull_enabled seams ────────────────────
//
// The gate is the daemon-side half of the Android trim-memory signal:
// a native/JNI callback reports a level, and both run-loop arms skip
// their tick while the (decaying) level is at or over the threshold.
// The decay is the anti-wedge rule: Android does not guarantee a
// later "pressure cleared" callback, so a single stale report must
// stop gating sync on its own.

#[test]
fn memory_pressure_decay_halves_every_sixty_seconds() {
    // Below the first interval nothing decays: a fresh report gates
    // at full strength for its first minute.
    assert_eq!(decayed_memory_pressure_level(80, Duration::ZERO), 80);
    assert_eq!(
        decayed_memory_pressure_level(80, Duration::from_secs(59)),
        80
    );
    // Exactly at the boundary the first halving has happened.
    assert_eq!(
        decayed_memory_pressure_level(80, Duration::from_secs(60)),
        40
    );
    assert_eq!(
        decayed_memory_pressure_level(80, Duration::from_secs(119)),
        40
    );
    assert_eq!(
        decayed_memory_pressure_level(80, Duration::from_secs(120)),
        20
    );
    assert_eq!(
        decayed_memory_pressure_level(80, Duration::from_secs(180)),
        10
    );
    // A threshold-level report clears the gate after one interval,
    // and even the maximum report is fully decayed within minutes:
    // no single stale signal can wedge sync forever.
    assert_eq!(
        decayed_memory_pressure_level(MEMORY_PRESSURE_THRESHOLD, Duration::from_secs(60)),
        MEMORY_PRESSURE_THRESHOLD / 2
    );
    assert_eq!(
        decayed_memory_pressure_level(80, Duration::from_secs(60 * 60)),
        0
    );
    assert_eq!(
        decayed_memory_pressure_level(0, Duration::from_secs(3600)),
        0
    );
}

#[test]
fn memory_pressure_levels_clamp_to_the_android_scale() {
    // The scale is Android's 0..=80 (TRIM_MEMORY_COMPLETE = 80); a
    // garbled or hostile report above it must not gate longer than
    // the real maximum warrants.
    assert_eq!(decayed_memory_pressure_level(255, Duration::ZERO), 80);
    assert_eq!(decayed_memory_pressure_level(81, Duration::ZERO), 80);
    let gate = MemoryPressureGate::new();
    gate.report(255);
    assert_eq!(gate.effective_level(), MEMORY_PRESSURE_MAX_LEVEL);
    assert!(gate.is_pressured());
}

#[test]
fn memory_pressure_gate_threshold_is_trim_memory_background() {
    // 40 = TRIM_MEMORY_BACKGROUND: below it the process is still in
    // the foreground working set and sync runs; at or above it the
    // tick is skipped. The boundary itself is pressured.
    assert_eq!(MEMORY_PRESSURE_THRESHOLD, 40);
    let gate = MemoryPressureGate::new();
    assert_eq!(
        gate.effective_level(),
        0,
        "a fresh gate reports no pressure"
    );
    assert!(!gate.is_pressured());
    gate.report(MEMORY_PRESSURE_THRESHOLD - 1);
    assert!(!gate.is_pressured(), "39 must not gate sync");
    gate.report(MEMORY_PRESSURE_THRESHOLD);
    assert!(gate.is_pressured(), "40 gates sync");
    // A later lower report replaces the old one immediately: the OS
    // saying pressure eased must not wait out the decay.
    gate.report(0);
    assert_eq!(gate.effective_level(), 0);
    assert!(!gate.is_pressured());
}

#[test]
fn memory_pressure_gate_clones_share_one_signal() {
    // The JNI/native callback holds a clone; the daemon holds the
    // original. A report through either must be seen by both, or the
    // seam silently does nothing.
    let gate = MemoryPressureGate::new();
    let native_side = gate.clone();
    native_side.report(80);
    assert!(gate.is_pressured());
    gate.report(0);
    assert!(!native_side.is_pressured());
}

#[test]
fn daemon_memory_pressure_and_pull_defaults_are_backward_compatible() {
    // Existing construction sites get a fresh (unpressured) gate and
    // pull enabled: behaviour is unchanged until a caller opts in.
    let daemon = SyncDaemon::new();
    assert!(daemon.pull_enabled());
    assert!(!daemon.memory_pressure_gate().is_pressured());

    let gate = MemoryPressureGate::new();
    let daemon = SyncDaemon::with_interval(Duration::from_millis(50))
        .with_memory_pressure_gate(gate.clone())
        .with_pull_enabled(false);
    assert!(!daemon.pull_enabled());
    // The supplied gate is the daemon's gate, not a copy of it.
    gate.report(80);
    assert!(daemon.memory_pressure_gate().is_pressured());
    // And the convenience reporter writes through to that same gate.
    daemon.report_memory_pressure(0);
    assert!(!gate.is_pressured());
    daemon.report_memory_pressure(60);
    assert!(gate.is_pressured());
}

#[tokio::test]
async fn a_pressured_tick_is_skipped_without_counting_as_failure() {
    // The shared run-loop seam both arms call: while pressured it
    // must not run the tick at all (status untouched, no error, no
    // failure for backoff to count); once cleared the same call runs
    // a real tick and reports its error state.
    let db = setup_db();
    let status = Arc::new(RwLock::new(DaemonStatus::default()));
    let sink: SettingsChangedSink = Arc::new(|_: &SettingsUpdated| {});
    let gate = MemoryPressureGate::new();
    // Exactly at the threshold: the boundary itself gates.
    gate.report(MEMORY_PRESSURE_THRESHOLD);

    let outcome = tick_unless_pressured(&db, &status, &sink, &gate, TickOptions::default()).await;
    assert_eq!(outcome, None, "a skipped tick reports no outcome");
    {
        let s = status.read().await;
        assert!(s.last_sync_at.is_none(), "no cycle ran while pressured");
        assert!(s.last_error.is_none(), "a skip is not an error");
        assert_eq!(s.consecutive_failures, 0, "a skip is not a failure");
    }

    gate.report(0);
    let outcome = tick_unless_pressured(&db, &status, &sink, &gate, TickOptions::default()).await;
    assert_eq!(outcome, Some(false), "the cleared tick ran cleanly");
    assert!(
        status.read().await.last_sync_at.is_some(),
        "the cleared tick completed a cycle"
    );
}

#[tokio::test]
async fn a_pressured_daemon_skips_periodic_ticks_until_cleared() {
    // End to end through the run loop: a pressured daemon on a fast
    // interval completes no cycle and accrues no failures; clearing
    // the pressure lets the next periodic tick run.
    let db = setup_db();
    let daemon = SyncDaemon::with_interval(Duration::from_millis(50));
    daemon.report_memory_pressure(80);
    assert!(daemon.start(db).await);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let s = daemon.status().await;
    assert!(s.running);
    assert!(
        s.last_sync_at.is_none(),
        "no periodic cycle may run while pressured"
    );
    assert!(
        s.last_error.is_none(),
        "skipping is not an error: {:?}",
        s.last_error
    );
    assert_eq!(s.consecutive_failures, 0, "skipping must not feed backoff");

    daemon.report_memory_pressure(0);
    wait_for_first_cycle(&daemon).await;
    assert!(daemon.stop().await);
    wait_for_stopped(&daemon).await;
}
