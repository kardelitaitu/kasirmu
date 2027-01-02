//! Pins for the tablet daemon schedule/prune logic extracted from
//! `setup_daemons::configure`. The daemon bodies themselves are
//! wiring (spawn + sweep call); what is pinned here is the
//! decision logic that used to be compiled out of every test
//! build with the module.

use super::*;
use kasirmu_core::session::SessionContext;
use std::collections::HashMap;
use std::time::Duration;

#[tokio::test]
async fn daemon_interval_skips_missed_ticks_instead_of_bursting() {
    // A tablet asleep or in Android doze stops polling for hours.
    // On wake exactly one sweep is due: tokio's default Burst
    // behaviour would fire every missed tick back-to-back, each
    // sweep taking the single database lock to redo work the
    // first one already did.
    let mut interval = daemon_interval(Duration::from_millis(200), FirstTick::Immediate).await;
    interval.tick().await;
    // Polling stops for more than three periods (200/400/600ms).
    tokio::time::sleep(Duration::from_millis(650)).await;
    // The one due tick fires promptly on wake.
    tokio::time::timeout(Duration::from_millis(100), interval.tick())
        .await
        .expect("the due tick must fire promptly on wake");
    // No burst: the next tick is the 800ms boundary, still well
    // over 30ms away even with scheduler jitter on the wake.
    assert!(
        tokio::time::timeout(Duration::from_millis(30), interval.tick())
            .await
            .is_err(),
        "missed ticks must be skipped, not burst back-to-back"
    );
}

#[tokio::test]
async fn daemon_interval_immediate_first_tick_fires_at_once() {
    // Trash purge / audit-chain verification sweep at startup: a
    // tablet that was off past a deadline must not wait an hour.
    let mut interval = daemon_interval(Duration::from_secs(3600), FirstTick::Immediate).await;
    tokio::time::timeout(Duration::from_millis(100), interval.tick())
        .await
        .expect("immediate first tick must fire at startup");
}

#[tokio::test]
async fn daemon_interval_after_period_delays_first_sweep() {
    // Session cleanup / memo expiry / audit retention wait one
    // full period so boot does not compete with sweeps.
    let mut interval = daemon_interval(Duration::from_millis(200), FirstTick::AfterPeriod).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(30), interval.tick())
            .await
            .is_err(),
        "first sweep must wait one full period"
    );
    tokio::time::timeout(Duration::from_millis(400), interval.tick())
        .await
        .expect("first sweep must land after one period");
}

fn session(expires_at: Option<i64>) -> SessionContext {
    SessionContext::new(
        "user".to_string(),
        "role".to_string(),
        "terminal".to_string(),
        "store".to_string(),
        "instance".to_string(),
        "store-pos".to_string(),
        expires_at,
        0,
    )
}

#[test]
fn prune_expired_sessions_removes_only_expired_and_counts_them() {
    let mut store: HashMap<String, SessionContext> = HashMap::new();
    store.insert("expired".to_string(), session(Some(1)));
    store.insert("live".to_string(), session(Some(i64::MAX)));
    // No expiry is the documented dev-mode switch: never pruned.
    store.insert("never".to_string(), session(None));

    assert_eq!(prune_expired_sessions(&mut store), 1);
    assert!(!store.contains_key("expired"));
    assert!(store.contains_key("live"));
    assert!(store.contains_key("never"));
}

#[test]
fn prune_expired_sessions_with_nothing_expired_removes_nothing() {
    let mut store: HashMap<String, SessionContext> = HashMap::new();
    assert_eq!(prune_expired_sessions(&mut store), 0);

    store.insert("live".to_string(), session(Some(i64::MAX)));
    assert_eq!(prune_expired_sessions(&mut store), 0);
    assert_eq!(store.len(), 1);
}

#[test]
fn sweep_expired_sessions_prunes_a_healthy_store() {
    let store = std::sync::RwLock::new(HashMap::from([
        ("expired".to_string(), session(Some(1))),
        ("live".to_string(), session(Some(i64::MAX))),
    ]));

    assert_eq!(sweep_expired_sessions(&store), 1);
    let guard = store.read().expect("healthy store remains readable");
    assert!(!guard.contains_key("expired"));
    assert!(guard.contains_key("live"));
}

#[test]
fn sweep_expired_sessions_recovers_a_poisoned_store_to_prune() {
    // Pruning is a removal path: it must recover from lock poison
    // like the state removal paths, not skip every cycle forever
    // (std RwLock poison never clears on its own, so skipping
    // leaves expired sessions in the store for the process life).
    // Recovery cannot grant access -- it only drops expired
    // entries -- and the poison must NOT be cleared, so session
    // resolution keeps failing closed on the same store.
    let store = std::sync::Arc::new(std::sync::RwLock::new(HashMap::from([
        ("expired".to_string(), session(Some(1))),
        ("live".to_string(), session(Some(i64::MAX))),
        ("never".to_string(), session(None)),
    ])));
    let writer = std::sync::Arc::clone(&store);
    let poisoner = std::thread::spawn(move || {
        let _guard = writer.write().expect("a fresh lock is unpoisoned");
        panic!("poison the session store");
    });
    assert!(poisoner.join().is_err(), "the writer panicked on purpose");
    assert!(store.write().is_err(), "precondition: store is poisoned");

    assert_eq!(
        sweep_expired_sessions(&store),
        1,
        "a poisoned store must still prune its expired sessions"
    );
    {
        let guard = store
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(!guard.contains_key("expired"));
        assert!(guard.contains_key("live"));
        assert!(guard.contains_key("never"));
    }
    assert!(
        store.write().is_err(),
        "recovery must not clear the poison: resolution stays closed"
    );
}

/// The tablet must run the ledger prune loop like the desktop
/// shell: `start_prune_task` archives stock movements past the
/// 90-day retention window (ADR #6 Q4 / P-1), and nothing else on
/// the tablet calls `archive_stock_movements`, so a tablet-only
/// deployment without it grows its stock-movement ledger without
/// bound on the most storage-constrained device in the fleet.
/// The launcher is a one-shot (`start_prune_task` spawns its own
/// loop and returns), so it must register as `Completed`, never
/// as a dead daemon. The registry is process-global; nextest
/// process isolation keeps this test the only `configure` caller
/// in its process.
#[test]
fn configure_starts_the_ledger_prune_loop_as_a_completed_one_shot() {
    let state = AppState::for_test();
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");

    configure(&mut app).expect("configure spawns every daemon");

    let registry = platform_startup::daemon_registry();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while registry.state("tablet prune daemon") == platform_startup::DaemonState::Running
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        registry.state("tablet prune daemon"),
        platform_startup::DaemonState::Completed,
        "the prune launcher must be registered and finish as a one-shot,          not be absent (Unknown) or read as a dead daemon"
    );
    assert!(
        !registry
            .dead()
            .iter()
            .any(|name| name == "tablet prune daemon"),
        "a healthy prune loop must not sit in the dead set"
    );
}

/// A second `configure` in the same process (in-process rebuild)
/// installs a NEW sync daemon, so the WorkManager wakeup hook must
/// follow it: with the old `OnceLock` the second install was
/// silently dropped (`let _ = ...set(...)`) and every Android
/// nudge kept firing the first daemon's `Notify` — the live
/// daemon only ever woke on its own period. nextest process
/// isolation keeps the process-global hook private to this test.
#[tokio::test]
async fn second_sync_wakeup_install_replaces_the_first() {
    let first = std::sync::Arc::new(tokio::sync::Notify::new());
    let second = std::sync::Arc::new(tokio::sync::Notify::new());
    crate::install_sync_wakeup_hook(first.clone());
    crate::install_sync_wakeup_hook(second.clone());

    crate::nudge_sync_daemon();

    tokio::time::timeout(Duration::from_millis(100), second.notified())
        .await
        .expect("the nudge must reach the most recently installed daemon");
    assert!(
        tokio::time::timeout(Duration::from_millis(50), first.notified())
            .await
            .is_err(),
        "the replaced daemon must not receive the nudge"
    );
}

#[test]
fn configure_with_a_migrated_state_runs_immediate_daemon_ticks() {
    let conn = kasirmu_core::migrations::fresh_db();
    let state = AppState::for_test_with_conn(conn);
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");
    configure(&mut app).expect("configured daemons");
    std::thread::sleep(std::time::Duration::from_millis(25));
}

/// WorkManager can fire before setup installs the hook (or after a
/// failed boot): nudging with nothing installed is a no-op, never
/// a panic across the JNI boundary.
#[test]
fn nudge_sync_daemon_without_an_installed_hook_is_a_no_op() {
    crate::nudge_sync_daemon();
}

/// Every daemon captures the handle it needs (session store, db)
/// at configure time via `state()`, per the module invariant.
/// If setup ordering ever regresses so state is not yet managed,
/// configure must fail loudly at boot — the old per-tick
/// `try_state()` sweeps instead skipped silently every cycle,
/// leaving memo/audit/trash/chain daemons dead for the process
/// life with no log line.
#[test]
#[should_panic]
fn configure_without_managed_state_fails_loudly_at_boot() {
    let mut app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");
    let _ = configure(&mut app);
}

/// The trash purge daemon's first tick is Immediate, unlike the
/// session/memo/audit-retention sweeps: a tablet that was off past
/// the 90-day erasure deadline must erase on boot, not an hour
/// later. The generic interval tests pin `FirstTick` in isolation
/// and core pins `purge_expired_trash` itself; nothing pinned that
/// `configure` wires this daemon to sweep at startup, so flipping
/// it to `AfterPeriod` (or dropping the spawn) would have passed
/// every existing test while expired trash survived another hour
/// on a tablet-only deployment. nextest process isolation keeps
/// the process-global daemon registry private to this test.
#[tokio::test]
async fn configure_purges_expired_trash_at_startup_not_after_an_hour() {
    let conn = kasirmu_core::migrations::fresh_db();
    let expired = (chrono::Utc::now() - chrono::Duration::days(91))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let in_window = (chrono::Utc::now() - chrono::Duration::days(1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute_batch(&format!(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at, deleted_at) VALUES
            ('role-expired-trash', 'Expired', 'past the window', '[]',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '{expired}'),
            ('role-in-window-trash', 'In window', 'still restorable', '[]',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '{in_window}');"
    ))
    .expect("seed trashed roles");

    let state = AppState::for_test_with_conn(conn);
    let db = state.db.clone();
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");
    configure(&mut app).expect("configure spawns every daemon");

    // The startup sweep runs detached; poll briefly for the erasure
    // rather than sleeping a fixed span. An AfterPeriod wiring would
    // not sweep for an hour, so any deadline well under that proves
    // the Immediate first tick.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let (expired_left, in_window_left): (i64, i64) = {
            let conn = db.lock().await;
            conn.query_row(
                "SELECT
                    (SELECT COUNT(*) FROM roles WHERE id = 'role-expired-trash'),
                    (SELECT COUNT(*) FROM roles WHERE id = 'role-in-window-trash')",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("count seeded roles")
        };
        if expired_left == 0 {
            assert_eq!(
                in_window_left, 1,
                "the startup sweep must leave in-window trash restorable"
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expired trash must be erased at startup, not after the hourly period"
        );
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

/// The full tablet daemon roster and its schedules. Each daemon
/// is the only thing performing its protection on a tablet-only
/// deployment (session TTL expiry, memo expiry/retention, audit
/// retention, 90-day trash erasure, audit hash-chain tamper
/// detection, ledger pruning, offline-queue sync), so dropping
/// or renaming a spawn, stretching a period, or flipping a
/// first tick must fail a test rather than silently disable a
/// protection. Trash purge's Immediate tick is also pinned end
/// to end above; audit-chain verification's tick is log-only
/// (read-only chain walk), so its Immediate timing can only be
/// pinned at the schedule `configure` consumes. The registry is
/// process-global; nextest process isolation keeps this test the
/// only `configure` caller in its process.
#[test]
fn configure_registers_the_full_daemon_roster_on_its_schedules() {
    let schedules = [
        SESSION_CLEANUP_SCHEDULE,
        MEMO_EXPIRY_SCHEDULE,
        AUDIT_RETENTION_SCHEDULE,
        TRASH_PURGE_SCHEDULE,
        AUDIT_CHAIN_SCHEDULE,
    ]
    .map(|schedule| (schedule.name, schedule.period, schedule.first));
    assert_eq!(
        schedules,
        [
            (
                "tablet session cleanup",
                Duration::from_secs(300),
                FirstTick::AfterPeriod
            ),
            (
                "tablet memo expiry sweep",
                Duration::from_secs(300),
                FirstTick::AfterPeriod
            ),
            (
                "tablet audit retention sweep",
                Duration::from_secs(900),
                FirstTick::AfterPeriod
            ),
            (
                "tablet trash purge sweep",
                Duration::from_secs(3600),
                FirstTick::Immediate
            ),
            (
                "tablet audit chain verification",
                Duration::from_secs(3600),
                FirstTick::Immediate
            ),
        ],
        "periodic daemon schedules must not drift"
    );

    let state = AppState::for_test();
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");
    configure(&mut app).expect("configure spawns every daemon");

    let registry = platform_startup::daemon_registry();
    // The prune and sync launchers are one-shots (each spawns its
    // own loop and returns); give them a bounded window to finish
    // before asserting the roster's states. Registering the sync
    // launcher as a daemon instead marked the healthy sync loop
    // exited-unexpectedly and dead on every boot.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while (registry.state("tablet prune daemon") == platform_startup::DaemonState::Running
        || registry.state("tablet sync daemon") == platform_startup::DaemonState::Running)
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for name in [
        "tablet session cleanup",
        "tablet memo expiry sweep",
        "tablet audit retention sweep",
        "tablet trash purge sweep",
        "tablet audit chain verification",
    ] {
        assert_eq!(
            registry.state(name),
            platform_startup::DaemonState::Running,
            "{name} must be registered and running after configure"
        );
    }
    assert_eq!(
        registry.state("tablet prune daemon"),
        platform_startup::DaemonState::Completed,
        "the prune launcher must finish as a one-shot"
    );
    assert_eq!(
        registry.state("tablet sync daemon"),
        platform_startup::DaemonState::Completed,
        "the sync launcher must finish as a one-shot, not read as a dead daemon"
    );
    // A completed launcher alone does not prove sync started:
    // the worker loop it spawned must report itself running.
    use tauri::Manager as _;
    let sync_running = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build a test runtime")
        .block_on(app.state::<AppState>().sync_daemon.is_running());
    assert!(sync_running, "the sync worker loop must be running");
    let dead = registry.dead();
    for name in [
        "tablet session cleanup",
        "tablet memo expiry sweep",
        "tablet audit retention sweep",
        "tablet trash purge sweep",
        "tablet audit chain verification",
        "tablet prune daemon",
        "tablet sync daemon",
    ] {
        assert!(
            !dead.iter().any(|dead_name| dead_name == name),
            "{name} must not sit in the dead set after configure"
        );
    }
}
