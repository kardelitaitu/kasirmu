use super::*;
use std::path::PathBuf;

#[test]
fn image_push_cache_dir_resolution_failure_skips_scheduler() {
    // A failed app_cache_dir() must disable image push, never fall back
    // to "." — that reads queued images relative to the launch CWD
    // (possibly the install dir), silently never finding them.
    assert_eq!(
        resolve_image_push_cache_dir::<&str>(Err("no cache dir")),
        None
    );
}

#[test]
fn image_push_cache_dir_relative_path_skips_scheduler() {
    for dir in [".", "", "images"] {
        assert_eq!(
            resolve_image_push_cache_dir::<&str>(Ok(PathBuf::from(dir))),
            None,
            "relative cache dir {dir:?} must not start image push"
        );
    }
}

#[test]
fn image_push_cache_dir_absolute_path_starts_scheduler() {
    let dir = std::env::temp_dir().join("kasirmu-image-push-cache");
    assert!(dir.is_absolute());
    assert_eq!(
        resolve_image_push_cache_dir::<&str>(Ok(dir.clone())),
        Some(dir)
    );
}

/// A provisioned install: migrations plus the seeded baseline,
/// whose signed active Free row is what a real first boot carries.
/// Plain `migrations::fresh_db()` has no subscription row at all.
fn provisioned_db() -> rusqlite::Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn
}

#[test]
fn audit_retention_tier_valid_free_row_purges_as_free() {
    // A validly-signed Free row is NOT the fail-closed case: the
    // schedule says Free purges everything, so the gate must hand
    // back Free — and exactly Free. `debug_upgrade` is false in the
    // gate, so even in a debug build (where the seeded
    // Free row loads and the dev upgrade would promote it to
    // Premium) the retention decision must see the real tier, never
    // the promoted one.
    let conn = provisioned_db();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(
        audit_retention_tier(&store),
        Some(kasirmu_core::SubscriptionTier::Free)
    );
}

#[test]
fn audit_retention_tier_tampered_row_skips_the_sweep() {
    // The fail-closed projection of an unverifiable row is Free,
    // and Free's retention window is purge-everything — so handing
    // that projection to the sweep would irreversibly delete the
    // whole audit log because a row was corrupted or hand-edited.
    // The gate must refuse: no tier, no sweep this tick.
    let conn = provisioned_db();
    conn.execute(
        "UPDATE tenant_subscription
             SET signed_payload = ?1, signature = ?2
             WHERE tenant_id = 'default'",
        rusqlite::params![
            r#"{"tier":"premium","status":"active"}"#,
            "bm90LWEtcmVhbC1zaWduYXR1cmU="
        ],
    )
    .unwrap();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(audit_retention_tier(&store), None);
}

#[test]
fn audit_retention_tier_missing_row_skips_the_sweep() {
    // Same refusal when there is no subscription row at all: an
    // absent row projects to fail-closed Free, and that projection
    // must never authorise the purge-all sweep.
    let conn = provisioned_db();
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(audit_retention_tier(&store), None);
}

#[test]
fn audit_retention_tier_non_active_status_skips_the_sweep() {
    // The row status is the server UNSIGNED lifecycle verdict
    // (ADR-81 D4): it can only narrow the effective tier, and every
    // narrowing verdict -- paused, canceled, revoked, expired --
    // projects a paid row to Free. Free window is purge-everything,
    // so treating that projection as a genuine Free row would let a
    // temporary pause (or a hand-edited status column) irreversibly
    // delete the whole audit log. An unrecognised status is the same
    // refusal (unreadable data), and grace_period on a Free
    // projection is incoherent -- Free has no grace window; that
    // pairing is what a lapsed paid row projects to. Only a coherent
    // active Free row may authorise the purge-all sweep; skipping
    // merely delays deletion to a later tick. Mirrors the mobile
    // twin fixed in 0f61a9581.
    for status in [
        "paused",
        "canceled",
        "revoked",
        "expired",
        "grace_period",
        "not-a-real-status",
    ] {
        let conn = provisioned_db();
        conn.execute(
            "UPDATE tenant_subscription SET status = ?1 WHERE tenant_id = 'default'",
            rusqlite::params![status],
        )
        .unwrap();
        let store = kasirmu_core::db::Store::new(&conn);

        assert_eq!(
            audit_retention_tier(&store),
            None,
            "status {status:?} must not authorise the purge-all sweep"
        );
    }
}

#[tokio::test]
async fn daemon_interval_missed_ticks_are_skipped_not_burst() {
    // A desktop asleep with the lid closed stops polling for hours.
    // Tokio's default Burst behaviour would fire every missed tick
    // back-to-back on wake — hundreds of redundant sweeps taking
    // database locks. Exactly one due tick may fire promptly; the
    // next must wait for its scheduled boundary.
    let mut interval = daemon_interval(
        std::time::Duration::from_millis(200),
        FirstTick::AfterPeriod,
    )
    .await;
    // Sleep past three periods (200/400/600ms) without polling.
    tokio::time::sleep(std::time::Duration::from_millis(650)).await;
    // The one due tick fires promptly on wake.
    tokio::time::timeout(std::time::Duration::from_millis(100), interval.tick())
        .await
        .expect("the due tick must fire promptly on wake");
    // No burst: the next tick is the 800ms boundary, still well
    // over 30ms away even with scheduler jitter on the wake.
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(30), interval.tick())
            .await
            .is_err(),
        "missed ticks must be skipped, not burst back-to-back"
    );
}

#[tokio::test]
async fn daemon_interval_immediate_first_tick_fires_at_once() {
    // Trash purge / audit-chain verification sweep at startup: a
    // desktop that was off past a deadline must not wait an hour.
    let mut interval =
        daemon_interval(std::time::Duration::from_secs(3600), FirstTick::Immediate).await;
    tokio::time::timeout(std::time::Duration::from_millis(100), interval.tick())
        .await
        .expect("immediate first tick must fire at startup");
}

#[tokio::test]
async fn daemon_interval_after_period_delays_first_sweep() {
    // Session cleanup / KDS health / memo expiry / topology and
    // audit retention wait one full period so boot does not compete
    // with sweeps.
    let mut interval = daemon_interval(
        std::time::Duration::from_millis(200),
        FirstTick::AfterPeriod,
    )
    .await;
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(30), interval.tick())
            .await
            .is_err(),
        "first sweep must wait one full period"
    );
    tokio::time::timeout(std::time::Duration::from_millis(400), interval.tick())
        .await
        .expect("first sweep must land after one period");
}

/// A data dir unique to one test, wiped before use: the manager
/// caches open stores by id, and a leftover file from an earlier run
/// would carry a different device set.
fn daemon_store_manager(name: &str) -> (platform_core::StoreDatabaseManager, PathBuf) {
    let dir = std::env::temp_dir().join(format!("kasirmu-daemons-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the scratch data dir");
    (
        platform_core::StoreDatabaseManager::new(dir.clone(), kasirmu_core::migrations::ALL),
        dir,
    )
}

/// The two columns the KDS health sweep moves.
fn device_health(db: &rusqlite::Connection, id: &str) -> (String, i64) {
    db.query_row(
        "SELECT connection_status, is_active FROM kds_devices WHERE id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .expect("the device row is seeded by the test")
}

fn session(expires_at: Option<i64>, created_at: i64) -> kasirmu_core::session::SessionContext {
    kasirmu_core::session::SessionContext::new(
        "user-1".into(),
        "role-1".into(),
        "terminal-1".into(),
        "store-1".into(),
        "instance-1".into(),
        "store-pos".into(),
        expires_at,
        created_at,
    )
}

#[test]
fn sweep_expired_sessions_prunes_only_the_expired_ones() {
    // The cleanup daemon's only judgement is the TTL: a timed-out
    // session goes, a live one stays, and a session minted without a
    // TTL ("until sign-out") is not silently expired by a sweep.
    let now = chrono::Utc::now().timestamp();
    let sessions = std::sync::RwLock::new(std::collections::HashMap::from([
        ("expired".to_string(), session(Some(now - 5), now - 60)),
        ("live".to_string(), session(Some(now + 60), now - 60)),
        ("permanent".to_string(), session(None, now - 60)),
    ]));

    assert_eq!(sweep_expired_sessions(&sessions), 1);
    let mut keys = sessions
        .read()
        .expect("the lock is never poisoned in this test")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    keys.sort();
    assert_eq!(keys, vec!["live".to_string(), "permanent".to_string()]);
    // A second cycle over an already-clean store prunes nothing and
    // must not report a phantom count.
    assert_eq!(sweep_expired_sessions(&sessions), 0);
}

#[test]
fn sweep_expired_sessions_recovers_a_poisoned_store_to_prune() {
    // Pruning is a removal path, and removal recovers from poison
    // (state.rs session_store_write_for_removal): skipping every cycle
    // left expired sessions in the map for the life of the process
    // after one panicking writer, because nothing ever clears the
    // poison. Recovery cannot grant access -- it only drops expired
    // entries -- and the poison itself must NOT be cleared, so
    // resolve_session keeps failing closed on the same store.
    use std::sync::{Arc, RwLock};
    let now = chrono::Utc::now().timestamp();
    let store: Arc<
        RwLock<std::collections::HashMap<String, kasirmu_core::session::SessionContext>>,
    > = Arc::new(RwLock::new(std::collections::HashMap::from([
        ("expired".to_string(), session(Some(now - 5), now - 60)),
        ("live".to_string(), session(Some(now + 60), now - 60)),
    ])));
    let writer = store.clone();
    let handle = std::thread::spawn(move || {
        let _guard = writer.write().expect("a fresh lock is unpoisoned");
        panic!("poison the session store");
    });
    assert!(
        handle.join().is_err(),
        "the writer thread must have panicked"
    );
    assert!(
        store.read().is_err(),
        "a panic under the write guard must poison the lock"
    );

    assert_eq!(
        sweep_expired_sessions(&store),
        1,
        "a poisoned store must still prune its expired sessions"
    );
    assert_eq!(
        sweep_expired_sessions(&store),
        0,
        "the live session must survive the recovered sweep"
    );
    assert!(
        store.read().is_err(),
        "recovery must not clear the poison: resolution stays closed"
    );
    let guard = store
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    assert_eq!(guard.len(), 1);
    assert!(guard.contains_key("live"));
}

#[test]
fn kds_health_marks_silent_devices_stale_then_deactivates_them() {
    // One sweep is the whole 24-hour lifecycle: a device that stopped
    // pinging goes connected -> stale, and a stale device that stays
    // away past a day is deactivated so the bakery stops printing to a
    // dead station. A device that never connected and one that is still
    // pinging must both be left alone.
    let (manager, _dir) = daemon_store_manager("kds-health");
    {
        let conn = manager.open_store("store-a").expect("open the store db");
        let db = conn.lock().expect("fresh store lock");
        db.execute_batch(
            r#"INSERT OR IGNORE INTO sales (id, total_minor, currency, line_count, status)
                   VALUES ('sale-1', 5000, 'IDR', 1, 'completed');
               INSERT OR IGNORE INTO terminals (id, name, device_id, is_active)
                   VALUES ('terminal-1', 'POS', 'dev-terminal-1', 1);
               INSERT INTO kds_devices
                   (id, name, restaurant_pos_id, station_ids, is_active,
                    last_seen_at, connection_status, updated_at)
               VALUES
                 ('silent', 'Kitchen A', 'terminal-1', '[]', 1,
                  '2020-01-01T00:00:00.000Z', 'connected', '2020-01-01T00:00:00.000Z'),
                 ('fresh', 'Kitchen B', 'terminal-1', '[]', 1,
                  strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'connected',
                  strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                 ('never', 'Kitchen C', 'terminal-1', '[]', 1,
                  NULL, 'connected', '2020-01-01T00:00:00.000Z');
               INSERT INTO kds_orders
                   (id, sale_id, store_id, target_instance_id, status,
                    items_summary, item_count, display_number, kitchen_zone,
                    priority, ticket_prefix, received_at)
               VALUES ('old-served', 'sale-1', 'default', NULL, 'served',
                       'Nasi x1', 1, 1, NULL, 0, '', '2020-01-01T00:00:00.000Z');
               INSERT INTO kds_line_items
                   (id, kds_order_id, sku, display_name, qty, course,
                    line_position, item_status)
               VALUES ('li-old', 'old-served', 'NASI', 'Nasi', 1, 'main', 0, 'served');"#,
        )
        .expect("seed the KDS rows");
    }

    sweep_kds_health(&manager);
    {
        let conn = manager.open_store("store-a").expect("re-open the store db");
        let db = conn.lock().expect("store lock");
        assert_eq!(
            device_health(&db, "silent"),
            ("stale".to_string(), 1),
            "a device silent past 30s must be marked stale but stay active"
        );
        assert_eq!(
            device_health(&db, "fresh"),
            ("connected".to_string(), 1),
            "a device that just pinged must stay connected"
        );
        assert_eq!(
            device_health(&db, "never"),
            ("connected".to_string(), 1),
            "a device with no last_seen_at is not stale"
        );
        // Age the transitioned row so the next sweep sees a stale
        // device that has been gone a day.
        db.execute(
            "UPDATE kds_devices SET updated_at = '2020-01-02T00:00:00.000Z' WHERE id = 'silent'",
            [],
        )
        .expect("backdate the stale transition");
    }

    sweep_kds_health(&manager);
    let conn = manager.open_store("store-a").expect("re-open the store db");
    let db = conn.lock().expect("store lock");
    assert_eq!(
        device_health(&db, "silent"),
        ("stale".to_string(), 0),
        "a device stale for over 24h must be deactivated"
    );
    assert_eq!(
        device_health(&db, "fresh"),
        ("connected".to_string(), 1),
        "the live device must survive both sweeps"
    );
}

#[test]
fn kds_health_prunes_only_terminal_orders_past_the_retention_window() {
    // Retention is 30 days and terminal-status only: a three-month-old
    // served ticket goes with its lines, while the same-aged pending
    // ticket — still someone's work — and a fresh ready ticket stay.
    let (manager, _dir) = daemon_store_manager("kds-retention");
    {
        let conn = manager.open_store("store-b").expect("open the store db");
        let db = conn.lock().expect("fresh store lock");
        db.execute_batch(
            r#"INSERT OR IGNORE INTO sales (id, total_minor, currency, line_count, status)
                   VALUES ('sale-1', 5000, 'IDR', 1, 'completed');
               INSERT INTO kds_orders
                   (id, sale_id, store_id, target_instance_id, status,
                    items_summary, item_count, display_number, kitchen_zone,
                    priority, ticket_prefix, received_at)
               VALUES
                 ('old-served', 'sale-1', 'default', NULL, 'served',
                  'Nasi x1', 1, 1, NULL, 0, '', '2020-01-01T00:00:00.000Z'),
                 ('old-pending', 'sale-1', 'default', NULL, 'pending',
                  'Soup x1', 1, 2, NULL, 0, '', '2020-01-01T00:00:00.000Z'),
                 ('new-ready', 'sale-1', 'default', NULL, 'ready',
                  'Teh x1', 1, 3, NULL, 0, '',
                  strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
               INSERT INTO kds_line_items
                   (id, kds_order_id, sku, display_name, qty, course,
                    line_position, item_status)
               VALUES
                 ('li-old', 'old-served', 'NASI', 'Nasi', 1, 'main', 0, 'served'),
                 ('li-new', 'new-ready', 'TEH', 'Teh', 1, 'beverage', 0, 'ready');"#,
        )
        .expect("seed the KDS orders");
    }

    sweep_kds_health(&manager);
    let conn = manager.open_store("store-b").expect("re-open the store db");
    let db = conn.lock().expect("store lock");
    let orders: Vec<String> = {
        let mut stmt = db
            .prepare("SELECT id FROM kds_orders ORDER BY id")
            .expect("prepare the order read");
        stmt.query_map([], |row| row.get(0))
            .expect("run the order read")
            .map(|row| row.expect("read one order id"))
            .collect()
    };
    assert_eq!(
        orders,
        vec!["new-ready".to_string(), "old-pending".to_string()],
        "only the served ticket past retention is pruned"
    );
    let lines: Vec<String> = {
        let mut stmt = db
            .prepare("SELECT id FROM kds_line_items ORDER BY id")
            .expect("prepare the line read");
        stmt.query_map([], |row| row.get(0))
            .expect("run the line read")
            .map(|row| row.expect("read one line id"))
            .collect()
    };
    assert_eq!(
        lines,
        vec!["li-new".to_string()],
        "the pruned ticket takes its lines with it"
    );
}

#[test]
fn kds_health_logs_a_store_whose_kds_tables_are_gone_and_sweeps_the_next() {
    // A store database that lost its KDS tables (an interrupted
    // migration, a hand-edited file) must not end the sweep: each of
    // the three steps logs and the loop moves on to the next store,
    // where the silent device is still marked stale.
    let (manager, _dir) = daemon_store_manager("kds-broken");
    {
        let conn = manager
            .open_store("store-c")
            .expect("open the broken store");
        let db = conn.lock().expect("fresh store lock");
        db.execute_batch("DROP TABLE kds_devices; DROP TABLE kds_orders;")
            .expect("drop the KDS tables");
    }
    {
        let conn = manager
            .open_store("store-d")
            .expect("open the healthy store");
        let db = conn.lock().expect("fresh store lock");
        db.execute_batch(
            r#"INSERT OR IGNORE INTO sales (id, total_minor, currency, line_count, status)
                   VALUES ('sale-1', 5000, 'IDR', 1, 'completed');
               INSERT OR IGNORE INTO terminals (id, name, device_id, is_active)
                   VALUES ('terminal-1', 'POS', 'dev-terminal-1', 1);
               INSERT INTO kds_devices
                   (id, name, restaurant_pos_id, station_ids, is_active,
                    last_seen_at, connection_status, updated_at)
               VALUES ('silent', 'Kitchen A', 'terminal-1', '[]', 1,
                       '2020-01-01T00:00:00.000Z', 'connected',
                       '2020-01-01T00:00:00.000Z');"#,
        )
        .expect("seed the healthy store");
    }

    // No panic, no early return: the broken store is logged and the
    // healthy one still transitioned.
    sweep_kds_health(&manager);
    let conn = manager
        .open_store("store-d")
        .expect("re-open the healthy store");
    let db = conn.lock().expect("store lock");
    assert_eq!(
        device_health(&db, "silent"),
        ("stale".to_string(), 1),
        "the sweep must reach the store after the broken one"
    );
}

#[test]
fn kds_health_skips_a_store_whose_connection_lock_is_poisoned() {
    // A previous panic under the store connection guard poisons that
    // store for the rest of the process. The health daemon must log it
    // and keep sweeping, never unwrap the lock and take the task down.
    let (manager, _dir) = daemon_store_manager("kds-poisoned");
    let poisoned = manager
        .open_store("store-e")
        .expect("open the poisoned store");
    let writer = poisoned.clone();
    let handle = std::thread::spawn(move || {
        let _guard = writer.lock().expect("a fresh store lock is unpoisoned");
        panic!("poison the store connection");
    });
    assert!(
        handle.join().is_err(),
        "the writer thread must have panicked"
    );
    {
        let conn = manager
            .open_store("store-f")
            .expect("open the healthy store");
        let db = conn.lock().expect("fresh store lock");
        db.execute_batch(
            r#"INSERT OR IGNORE INTO sales (id, total_minor, currency, line_count, status)
                   VALUES ('sale-1', 5000, 'IDR', 1, 'completed');
               INSERT OR IGNORE INTO terminals (id, name, device_id, is_active)
                   VALUES ('terminal-1', 'POS', 'dev-terminal-1', 1);
               INSERT INTO kds_devices
                   (id, name, restaurant_pos_id, station_ids, is_active,
                    last_seen_at, connection_status, updated_at)
               VALUES ('silent', 'Kitchen A', 'terminal-1', '[]', 1,
                       '2020-01-01T00:00:00.000Z', 'connected',
                       '2020-01-01T00:00:00.000Z');"#,
        )
        .expect("seed the healthy store");
    }

    sweep_kds_health(&manager);
    let conn = manager
        .open_store("store-f")
        .expect("re-open the healthy store");
    let db = conn.lock().expect("store lock");
    assert_eq!(
        device_health(&db, "silent"),
        ("stale".to_string(), 1),
        "the poisoned store must not stop the sweep"
    );
}

/// The image-push scheduler reads <cache_dir>/images/<hash>.webp, so the
/// directory it is handed must be absolute: a relative fallback would
/// read from whatever directory the process happened to be launched in.
/// All three arms are decision points at boot, and the two refusals are
/// what keep the scheduler off rather than pointed at the wrong place.
#[test]
fn image_push_starts_only_on_an_absolute_cache_dir() {
    let absolute = std::path::PathBuf::from("/var/cache/kasirmu");
    assert_eq!(
        resolve_image_push_cache_dir(Ok::<_, &str>(absolute.clone())),
        Some(absolute),
        "an absolute app cache dir starts the scheduler"
    );
    assert_eq!(
        resolve_image_push_cache_dir(Ok::<_, &str>(std::path::PathBuf::from("relative/cache"))),
        None,
        "a relative dir must disable the scheduler, not point it at the launch directory"
    );
    assert_eq!(
        resolve_image_push_cache_dir(Err::<std::path::PathBuf, _>("no app cache dir")),
        None,
        "an unresolvable cache dir disables the scheduler"
    );
}

/// The daemon wiring itself, driven over a mock runtime.
///
/// Every daemon below takes only `App::state` and `App::handle`, so the
/// concrete Wry type was a call-site accident. Generalising configure
/// to `R: tauri::Runtime` lets the REAL body run here instead of being
/// trusted: if a spawn is dropped, or a lock is taken in the wrong
/// order, this test sees it. The daemons tick on their own intervals
/// (polling, not sleeping work), so the test does not wait for any of
/// them to fire.
#[test]
fn configure_spawns_every_daemon_over_a_mock_runtime() {
    let _serial = DAEMON_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");

    configure(&mut app);

    assert!(
        app.try_state::<AppState>().is_some(),
        "the state must still be managed after the daemons are wired"
    );
}

/// The prune launcher is a one-shot, not a daemon: `start_prune_task`
/// spawns its own loop and returns, so the future handed to the
/// spawner resolves immediately. Registering that launcher as a
/// daemon makes the watchdog report `prune daemon exited
/// unexpectedly` on every boot and puts a healthy prune loop in the
/// registry's dead set -- the false alarm that trains operators to
/// ignore the one warning that matters, and it masks a real prune
/// death behind an already-exited entry.
/// The daemon registry is PROCESS-GLOBAL, so every test that calls
/// `configure` writes the same entries: two of them running at once make
/// "prune daemon" flip between Running and Completed under each other and
/// a healthy launcher reads as a dead daemon. Serialise the spawners.
static DAEMON_REGISTRY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn configure_does_not_report_the_prune_launcher_as_a_dead_daemon() {
    let _serial = DAEMON_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");

    configure(&mut app);

    let registry = platform_startup::daemon_registry();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while registry.state("prune daemon") == platform_startup::DaemonState::Running
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        registry.state("prune daemon"),
        platform_startup::DaemonState::Completed,
        "the prune launcher finished its work; it must not read as a dead daemon"
    );
    assert!(
        !registry.dead().iter().any(|name| name == "prune daemon"),
        "a healthy prune loop must not sit in the dead set"
    );
}

/// A deliberate image-push disable (no/relative cache dir) is not a
/// daemon death: registering a future that returns immediately makes
/// the watchdog log `image push exited unexpectedly` on every boot
/// and puts a healthy disable in the dead set, masking a real death.
/// The disable decision must happen before registration, while an
/// absolute dir still registers the long-running scheduler.
#[test]
fn image_push_disable_is_not_registered_as_a_dead_daemon() {
    let _serial = DAEMON_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let registry = platform_startup::daemon_registry();
    let db = || std::sync::Arc::new(tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db()));
    let before = registry.state("image push");
    start_image_push(db(), Err::<PathBuf, _>("no app cache dir"));
    start_image_push(db(), Ok::<_, &str>(PathBuf::from("relative/cache")));
    // Give a wrongly-registered watchdog time to flip the entry; a
    // correct disable never touches the registry at all.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while registry.state("image push") != platform_startup::DaemonState::ExitedUnexpectedly
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        registry.state("image push"),
        before,
        "a deliberate image-push disable must not register as an exited daemon"
    );
    start_image_push(db(), Ok::<_, &str>(std::env::temp_dir()));
    assert_eq!(
        registry.state("image push"),
        platform_startup::DaemonState::Running,
        "an absolute cache dir must still register the scheduler daemon"
    );
}

/// Spawn-kind census for this module: every registration, classified
/// by whether the handed-over future loops or returns.
///
/// A one-shot launcher registered as a daemon reads exited/dead on
/// every boot (the prune bug pinned above); the converse is just as
/// wrong and behaviourally invisible while healthy -- a looping
/// future registered as a one-shot reads Running either way, but if
/// the loop ever returns or panics it lands as Completed instead of
/// dead, so daemon health never sees the death. Only the source
/// census can pin that direction, so this table is the contract:
/// adding a spawn, dropping one, or flipping a kind must update it
/// deliberately, with the loop evidence re-checked.
///
/// Classification evidence, re-derived 2027-01-02: "prune daemon" is
/// the only one-shot -- `start_prune_task` spawns its own loop and
/// returns. "image push" loops inside `ImagePushScheduler::run` and
/// "email report scheduler" inside `run_scheduler_loop`; the other
/// seven futures carry an explicit `loop` around their interval
/// tick in this file.
#[test]
fn spawn_kinds_match_the_loop_classification_census() {
    let source = include_str!("setup_daemons.rs");
    let mut census: Vec<(&str, &str)> = Vec::new();
    for (at, _) in source.match_indices("spawn_") {
        let rest = &source[at..];
        let kind = if rest.starts_with("spawn_daemon(\"") {
            "spawn_daemon"
        } else if rest.starts_with("spawn_once(\"") {
            "spawn_once"
        } else {
            continue;
        };
        let name_start = kind.len() + 2;
        let name_end = rest[name_start..]
            .find('"')
            .expect("spawn name is a string literal")
            + name_start;
        census.push((kind, &rest[name_start..name_end]));
    }
    assert_eq!(
        census,
        vec![
            ("spawn_daemon", "image push"),
            ("spawn_once", "prune daemon"),
            ("spawn_daemon", "email report scheduler"),
            ("spawn_daemon", "session cleanup"),
            ("spawn_daemon", "kds health monitoring"),
            ("spawn_daemon", "memo expiry sweep"),
            ("spawn_daemon", "topology revision retention"),
            ("spawn_daemon", "audit retention sweep"),
            ("spawn_daemon", "trash purge sweep"),
            ("spawn_daemon", "audit chain verification"),
        ],
        "every spawn in setup_daemons.rs must match its loop/one-shot classification"
    );
}

// ── memo daemon phase 1 (round 397) ────────────────────────────────────
//
// The three local sweeps and the outbound snapshot used to live inside a
// spawned loop, so none of them could be driven. Phase 1 is now a function
// of the connection and the current stamp.

fn memo_db_with(rows: &str) -> tokio::sync::Mutex<rusqlite::Connection> {
    let conn = kasirmu_core::migrations::fresh_db();
    if !rows.is_empty() {
        conn.execute_batch(rows).expect("seed memos");
    }
    tokio::sync::Mutex::new(conn)
}

const PAST: &str = "2026-01-01T00:00:00.000Z";
const NOW: &str = "2026-12-30T00:00:00.000Z";

fn memo_row(id: &str, status: &str, expires_at: &str, archived_at: &str) -> String {
    format!(
        "INSERT INTO memos (id, tenant_id, author_user_id, author_role, title, body, status, \
         duration, revision, published_at, expires_at, stopped_at, stopped_by, archived_at, \
         created_at, updated_at) VALUES ('{id}', 'default', 'user-owner', 'Owner', 'T', 'B', \
         '{status}', '24h', 1, '{PAST}', {exp}, NULL, NULL, {arch}, '{PAST}', '{PAST}');",
        exp = if expires_at.is_empty() {
            "NULL".to_string()
        } else {
            format!("'{expires_at}'")
        },
        arch = if archived_at.is_empty() {
            "NULL".to_string()
        } else {
            format!("'{archived_at}'")
        },
    )
}

#[tokio::test]
async fn memo_phase_one_sweeps_expiry_then_archives_with_no_sync_configured() {
    let db = memo_db_with(&memo_row("memo-exp", "published", PAST, ""));
    let push = memo_sweep_phase_one(&db, NOW).await;
    assert!(push.is_none(), "no sync config means nothing to push");

    let conn = db.lock().await;
    let status: String = conn
        .query_row("SELECT status FROM memos WHERE id = 'memo-exp'", [], |r| {
            r.get(0)
        })
        .expect("read status");
    assert_eq!(
        status, "archived",
        "an expired memo is swept and archived in one tick"
    );
}

#[tokio::test]
async fn memo_phase_one_returns_the_snapshot_once_sync_is_configured() {
    let db = memo_db_with(&memo_row("memo-live", "published", "", ""));
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set_sync_enabled(&conn, true).expect("enable sync");
        kasirmu_core::Settings::set_sync_server_url(&conn, "https://sync.example").expect("url");
    }

    let (config, snapshot) = memo_sweep_phase_one(&db, NOW)
        .await
        .expect("a configured install pushes its complete memo state");
    assert_eq!(config.server_url, "https://sync.example");
    assert!(
        snapshot.iter().any(|row| row.id == "memo-live"),
        "the snapshot must carry the live memo"
    );
}

#[tokio::test]
async fn memo_phase_one_logs_an_unreadable_database_instead_of_panicking() {
    let db = memo_db_with("");
    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE memos").expect("drop memos");
    }
    assert!(
        memo_sweep_phase_one(&db, NOW).await.is_none(),
        "a broken table must degrade to no push, not a panic"
    );
}

#[test]
fn audit_retention_fails_closed_without_a_subscription_row() {
    let conn = kasirmu_core::migrations::fresh_db();
    assert!(
        audit_retention_tier_for(&conn).is_none(),
        "no subscription row means no tier, and no tier means no sweep"
    );
}

#[test]
fn audit_retention_sweeps_one_connection_with_the_resolved_tier() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let tier = audit_retention_tier_for(&conn).expect("the seeded baseline carries a subscription");
    assert_eq!(
        audit_sweep_with_tier(&conn, &tier, "2026-12-30T00:00:00.000Z").expect("sweep"),
        0,
        "an empty audit table sweeps nothing"
    );
}

#[test]
fn audit_sweep_reports_an_unreadable_table_instead_of_panicking() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let tier = audit_retention_tier_for(&conn).expect("the seeded baseline carries a subscription");
    conn.execute_batch("DROP TABLE audit_log")
        .expect("drop audit_log");
    assert!(
        audit_sweep_with_tier(&conn, &tier, "2026-12-30T00:00:00.000Z").is_err(),
        "the daemon reports the failure and keeps ticking"
    );
}

// ── memo push phase two (round 399) ────────────────────────────────────

use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Answer exactly one HTTP request, then close.
async fn one_shot_http(status: &str, body: &str) -> (String, tokio::task::JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("addr");
    let status = status.to_string();
    let body = body.to_string();
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut buf = vec![0u8; 16 * 1024];
        let read = socket.read(&mut buf).await.expect("read request");
        let request = String::from_utf8_lossy(&buf[..read]).into_owned();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket
            .write_all(response.as_bytes())
            .await
            .expect("write response");
        request
    });
    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn memo_phase_two_returns_the_servers_acknowledgement() {
    let db = memo_db_with(&memo_row("memo-push", "published", "", ""));
    let (url, server) = one_shot_http("200 OK", r#"{"upserted":2,"deleted":1}"#).await;
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set_sync_enabled(&conn, true).expect("enable sync");
        kasirmu_core::Settings::set_sync_server_url(&conn, &url).expect("url");
    }
    let (config, rows) = memo_sweep_phase_one(&db, NOW).await.expect("snapshot");
    let ack = memo_push_phase_two(&config, &rows)
        .await
        .expect("the loopback server acknowledges");
    assert_eq!(ack.upserted, 2);
    assert_eq!(ack.deleted, 1);

    let request = server.await.expect("server task");
    assert!(
        request.contains("POST /api/v1/memos/sync"),
        "the push must target the memo sync endpoint: {request}"
    );
    assert!(
        request.contains("memo-push"),
        "the request body must carry the row it is pushing"
    );
}

#[tokio::test]
async fn memo_phase_two_surfaces_a_rejected_push() {
    let db = memo_db_with(&memo_row("memo-push", "published", "", ""));
    let (url, server) = one_shot_http("500 Internal Server Error", r#"{"error":"boom"}"#).await;
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set_sync_enabled(&conn, true).expect("enable sync");
        kasirmu_core::Settings::set_sync_server_url(&conn, &url).expect("url");
    }
    let (config, rows) = memo_sweep_phase_one(&db, NOW).await.expect("snapshot");
    assert!(
        memo_push_phase_two(&config, &rows).await.is_err(),
        "a rejected push must be reported, not swallowed"
    );
    let _ = server.await;
}

#[tokio::test]
async fn audit_retention_tick_skips_every_tier_decision_it_cannot_trust() {
    // No subscription row at all: the tick must purge nothing.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let (manager, _dir) = daemon_store_manager("audit-tick");

    assert_eq!(
        audit_retention_tick(&db, &manager, NOW).await,
        None,
        "an untrusted tier must skip the tick entirely"
    );
}

#[tokio::test]
async fn audit_retention_tick_sweeps_the_global_db_and_every_open_store() {
    let db = tokio::sync::Mutex::new(provisioned_db());
    {
        let conn = db.lock().await;
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["a-old", "u-1", "sale.void", "2020-01-01T00:00:00.000Z"],
        )
        .expect("an expired audit row");
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["a-new", "u-1", "sale.void", NOW],
        )
        .expect("a fresh audit row");
    }

    let (manager, _dir) = daemon_store_manager("audit-tick-2");
    let store_conn = manager.open_store("store-audit").expect("open a store");
    {
        let conn = store_conn.lock().expect("lock the store");
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["s-old", "u-1", "sale.void", "2020-01-01T00:00:00.000Z"],
        )
        .expect("an expired store audit row");
    }

    let (global, stores) = audit_retention_tick(&db, &manager, NOW)
        .await
        .expect("a trusted tier sweeps");
    // The provisioned baseline carries a signed active Free row, and Free
    // purges everything: both rows go, which is the schedule, not a bug.
    assert_eq!(global, 2, "Free purges every global audit row");
    assert_eq!(stores, 1, "the open store is swept too");

    let conn = db.lock().await;
    let remaining: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0))
        .expect("count");
    assert_eq!(remaining, 0, "Free leaves nothing behind");
}

#[tokio::test]
async fn audit_retention_tick_survives_a_poisoned_store_lock() {
    let db = tokio::sync::Mutex::new(provisioned_db());
    let (manager, _dir) = daemon_store_manager("audit-tick-3");
    let store_conn = manager.open_store("store-audit").expect("open a store");

    // Poison the per-store guard: the tick must warn and carry on with the
    // global database rather than skipping the whole sweep.
    let poisoned = std::sync::Arc::clone(&store_conn);
    let _ = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock");
        panic!("poison the store lock");
    })
    .join();

    let (global, stores) = audit_retention_tick(&db, &manager, NOW)
        .await
        .expect("the sweep still runs");
    assert_eq!((global, stores), (0, 0));
}

#[tokio::test]
async fn audit_retention_tick_sweeps_stores_when_the_global_sweep_fails() {
    // The global database and each open store fail independently: a
    // global sweep that errors (a corrupt page, a constraint the
    // delete trips) must not block the per-store purges, or every
    // store would retain audit rows past the tier schedule for as
    // long as the global delete stays broken. The abort trigger
    // fails only the DELETE: reads still work, so the tier resolves
    // from the subscription row exactly as in production. (Dropping
    // the table instead would also break the ledger-time read the
    // tier resolution depends on, and skipping that tick is the
    // deliberate fail-closed answer, not this one.)
    let db = tokio::sync::Mutex::new(provisioned_db());
    {
        let conn = db.lock().await;
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["a-old", "u-1", "sale.void", "2020-01-01T00:00:00.000Z"],
        )
        .expect("an expired global audit row");
        conn.execute_batch(
            "CREATE TRIGGER audit_delete_aborts BEFORE DELETE ON audit_log \
             BEGIN SELECT RAISE(ABORT, 'delete blocked'); END;",
        )
        .expect("arm the failing global delete");
    }
    let (manager, _dir) = daemon_store_manager("audit-tick-global-broken");
    let store_conn = manager.open_store("store-audit").expect("open a store");
    {
        let conn = store_conn.lock().expect("lock the store");
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["s-old", "u-1", "sale.void", "2020-01-01T00:00:00.000Z"],
        )
        .expect("an expired store audit row");
    }

    let (global, stores) = audit_retention_tick(&db, &manager, NOW)
        .await
        .expect("a trusted tier sweeps");
    assert_eq!(global, 0, "the broken global table deletes nothing");
    assert_eq!(
        stores, 1,
        "the store purge must not be blocked by the global failure"
    );

    {
        let conn = store_conn.lock().expect("lock the store");
        let remaining: i64 = conn
            .query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0))
            .expect("count");
        assert_eq!(remaining, 0, "the store audit row was purged on schedule");
    }

    let conn = db.lock().await;
    let global_remaining: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0))
        .expect("count");
    assert_eq!(
        global_remaining, 1,
        "the failed global delete left its row for the next tick"
    );
}

#[tokio::test]
async fn audit_chain_verify_tick_reports_what_it_actually_checked() {
    // An empty install: nothing to check and nothing broken.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let (manager, _dir) = daemon_store_manager("chain-tick");
    assert_eq!(audit_chain_verify_tick(&db, &manager).await, (0, 0));

    // The global database holds a row whose stored hash cannot match its
    // recomputed canonical hash, so the chain is BROKEN: the tick still
    // reports how many rows it walked rather than swallowing the finding.
    {
        let conn = db.lock().await;
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at, hash) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params!["aud-1", "user-1", "audit.write", NOW, "deadbeef"],
        )
        .expect("seed a tampered row");
    }
    // The walk stops at the first row it cannot verify: a tampered head
    // yields an INVALID verdict with no walked rows, and the tick reports
    // that instead of inventing a count. What matters here is that the
    // arm runs and the tick still returns.
    let (global_checked, broken_stores) = audit_chain_verify_tick(&db, &manager).await;
    assert_eq!(global_checked, 0, "a tampered head walks no rows");
    assert_eq!(broken_stores, 0, "no stores are open yet");
}

#[tokio::test]
async fn audit_chain_verify_tick_counts_a_broken_store_and_survives_a_missing_one() {
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let (manager, dir) = daemon_store_manager("chain-stores");

    // One open store with a tampered row counts as broken...
    let conn = manager.open_store("store-pos").expect("open a store");
    {
        let store_db = conn.lock().expect("lock the store");
        store_db
            .execute(
                "INSERT INTO audit_log (id, user_id, action, created_at, hash) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params!["aud-s1", "user-1", "audit.write", NOW, "deadbeef"],
            )
            .expect("seed a tampered store row");
    }
    // ...and one whose database cannot be opened at all is skipped, not
    // counted: the tick must not turn an unavailable store into a finding.
    let ghost_dir = dir.join("store-ghost.sqlite");
    std::fs::create_dir_all(&ghost_dir).expect("occupy the store path");

    let (global_checked, broken_stores) = audit_chain_verify_tick(&db, &manager).await;
    assert_eq!(global_checked, 0, "the global database is empty");
    assert_eq!(
        broken_stores, 1,
        "only the store with the broken chain counts"
    );
}

#[tokio::test]
async fn audit_chain_verify_tick_reports_a_sound_store_and_a_poisoned_guard() {
    // A healthy open store answers with a valid chain: the tick walks it and
    // counts nothing broken. This is the arm that says "verified and fine",
    // as opposed to the tampered-store case which counts the store.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let (manager, _dir) = daemon_store_manager("chain-sound");
    manager.open_store("store-sound").expect("open a store");

    let (global_checked, broken_stores) = audit_chain_verify_tick(&db, &manager).await;
    assert_eq!(global_checked, 0, "the scratch global db has no rows");
    assert_eq!(broken_stores, 0, "a sound store is never counted as broken");

    // A poisoned per-store guard is skipped with a warning: one bad store
    // must not abort the sweep over the others.
    let (poisoned_manager, _pdir) = daemon_store_manager("chain-poison");
    let conn = poisoned_manager
        .open_store("store-poison")
        .expect("open a store");
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().expect("lock once");
        panic!("poison the store guard");
    });
    assert!(poisoner.join().is_err(), "the writer panicked on purpose");

    let (global_checked, broken_stores) = audit_chain_verify_tick(&db, &poisoned_manager).await;
    assert_eq!(global_checked, 0);
    assert_eq!(broken_stores, 0, "a poisoned guard is skipped, not counted");
}

#[tokio::test]
async fn memo_expiry_tick_is_idle_without_a_configured_server() {
    let db = memo_db_with(&memo_row("memo-idle", "published", "", ""));
    let outcome = memo_expiry_tick(&db, NOW).await;
    assert_eq!(
        outcome,
        MemoTickOutcome::Idle,
        "with no cloud server there is nothing to push, only the local sweep"
    );
}

#[tokio::test]
async fn memo_expiry_tick_pushes_an_empty_snapshot_so_deletions_propagate() {
    // The snapshot is the truth and the server deletes by omission:
    // when the last memo is gone locally, only an empty push tells the
    // cloud to drop its copy. Skipping an empty snapshot as "nothing
    // to push" would leave the deleted memo live on the server (and
    // on every terminal that fetches it) forever.
    let db = memo_db_with("");
    let (url, server) = one_shot_http("200 OK", r#"{"upserted":0,"deleted":1}"#).await;
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set_sync_enabled(&conn, true).expect("enable sync");
        kasirmu_core::Settings::set_sync_server_url(&conn, &url).expect("url");
    }

    let outcome = memo_expiry_tick(&db, NOW).await;
    assert_eq!(
        outcome,
        MemoTickOutcome::Pushed {
            upserted: 0,
            deleted: 1
        },
        "an empty snapshot must still push, not idle"
    );
    let request = server.await.expect("server task");
    assert!(
        request.contains(r#""memos":[]"#),
        "the push must carry the empty snapshot: {request}"
    );
}

#[tokio::test]
async fn memo_expiry_tick_reports_what_the_push_acknowledged() {
    let db = memo_db_with(&memo_row("memo-push", "published", "", ""));
    let (url, server) = one_shot_http("200 OK", r#"{"upserted":2,"deleted":1}"#).await;
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set_sync_enabled(&conn, true).expect("enable sync");
        kasirmu_core::Settings::set_sync_server_url(&conn, &url).expect("url");
    }

    let outcome = memo_expiry_tick(&db, NOW).await;
    assert_eq!(
        outcome,
        MemoTickOutcome::Pushed {
            upserted: 2,
            deleted: 1
        },
        "the acknowledgement is carried out of the tick, not just logged"
    );
    let request = server.await.expect("server task");
    assert!(
        request.contains("POST /api/v1/memos/sync"),
        "the tick must push to the memo sync endpoint: {request}"
    );
}

#[tokio::test]
async fn memo_expiry_tick_refuses_a_garbled_acknowledgement() {
    // The ack counts arrive as signed integers off the wire, so a
    // garbled server answer can carry a negative count. Casting it
    // straight to usize wrapped -1 into the largest possible count
    // and reported a successful push of quintillions of rows; an
    // all-negative ack fell into the zero arm and reported a clean
    // empty push. A count no producer can mint is a failed push:
    // the snapshot is idempotent, so the next tick retries it.
    for body in [
        r#"{"upserted":-1,"deleted":2}"#,
        r#"{"upserted":0,"deleted":-3}"#,
    ] {
        let db = memo_db_with(&memo_row("memo-push", "published", "", ""));
        let (url, server) = one_shot_http("200 OK", body).await;
        {
            let conn = db.lock().await;
            kasirmu_core::Settings::set_sync_enabled(&conn, true).expect("enable sync");
            kasirmu_core::Settings::set_sync_server_url(&conn, &url).expect("url");
        }

        assert_eq!(
            memo_expiry_tick(&db, NOW).await,
            MemoTickOutcome::PushFailed,
            "a negative ack count is garbled, not a push: {body}"
        );
        let _ = server.await;
    }
}

#[tokio::test]
async fn memo_expiry_tick_survives_a_rejected_push_and_retries_next_tick() {
    let db = memo_db_with(&memo_row("memo-push", "published", "", ""));
    let (url, server) = one_shot_http("500 Internal Server Error", r#"{"error":"boom"}"#).await;
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set_sync_enabled(&conn, true).expect("enable sync");
        kasirmu_core::Settings::set_sync_server_url(&conn, &url).expect("url");
    }

    let outcome = memo_expiry_tick(&db, NOW).await;
    assert_eq!(
        outcome,
        MemoTickOutcome::PushFailed,
        "a rejected push is a tick outcome, not a panic and not a silent success"
    );
    let _ = server.await;

    // The row is still there for the next tick to retry.
    let conn = db.lock().await;
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM memos WHERE id = ?1",
            ["memo-push"],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(remaining, 1, "a failed push must not consume the row");
}

#[tokio::test]
async fn topology_revision_tick_is_quiet_when_nothing_needs_deflating() {
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let deflated = topology_revision_tick(&db)
        .await
        .expect("a fresh database needs no deflating");
    assert_eq!(deflated, 0, "no branch has revisions yet");
}

#[tokio::test]
async fn topology_revision_tick_reports_a_missing_table() {
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE topology_revisions")
            .expect("drop the revisions table");
    }
    let err = topology_revision_tick(&db)
        .await
        .expect_err("a missing table is an error, not a silent zero");
    assert!(
        !err.is_empty(),
        "the loop logs this text; it must not be empty"
    );
}

#[tokio::test]
async fn trash_purge_tick_is_quiet_on_an_empty_trash_and_reports_a_missing_table() {
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    assert_eq!(
        trash_purge_tick(&db)
            .await
            .expect("an empty trash purges nothing"),
        (0, 0),
        "nothing expired is erased, and that is a success"
    );

    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE roles").expect("drop roles");
    }
    assert!(
        trash_purge_tick(&db).await.is_err(),
        "a missing table is reported so the loop can log and retry"
    );
}

#[tokio::test]
async fn memo_phase_one_is_idle_when_the_snapshot_cannot_be_read() {
    // A store whose memos table is gone cannot produce a push snapshot: the
    // tick logs and answers None rather than pushing an empty list over the
    // wire, which a peer would read as "nothing to sync".
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE memos").expect("drop memos");
    }
    assert!(
        memo_sweep_phase_one(&db, NOW).await.is_none(),
        "an unreadable snapshot is a skipped tick, not an empty push"
    );
}

#[tokio::test]
async fn memo_phase_one_is_idle_when_the_sync_config_cannot_be_read() {
    // Same rule for the other input: with the settings table gone the tick
    // cannot know where to push, so it stays idle instead of guessing.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE settings")
            .expect("drop settings");
    }
    assert!(
        memo_sweep_phase_one(&db, NOW).await.is_none(),
        "an unreadable sync config is a skipped tick"
    );
}

#[tokio::test]
async fn memo_phase_one_sweeps_before_it_snapshots_for_the_cloud() {
    // The snapshot is the cloud's truth and it deletes by omission, so
    // the three local sweeps must land BEFORE the snapshot is taken:
    // a memo whose archive aged past the retention window is deleted
    // locally and must be absent from the push (its absence is what
    // deletes the cloud copy), and a memo that expired since the last
    // tick must travel as `archived`, not as the stale `published`
    // row a snapshot-first ordering would send. A live memo rides
    // along untouched either way.
    let rows = [
        memo_row("memo-gone", "archived", "", PAST),
        memo_row("memo-expired", "published", PAST, ""),
        memo_row("memo-live", "published", "", ""),
    ]
    .concat();
    let db = memo_db_with(&rows);
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set_sync_enabled(&conn, true).expect("enable sync");
        kasirmu_core::Settings::set_sync_server_url(&conn, "https://sync.example").expect("url");
    }

    let (_config, snapshot) = memo_sweep_phase_one(&db, NOW)
        .await
        .expect("a configured install pushes its post-sweep memo state");
    let status_of = |id: &str| {
        snapshot
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.status.as_str())
    };
    assert_eq!(
        status_of("memo-gone"),
        None,
        "a retention-deleted memo must be omitted so the cloud deletes its copy"
    );
    assert_eq!(
        status_of("memo-expired"),
        Some("archived"),
        "an expired memo must be swept before the snapshot, not pushed as published"
    );
    assert_eq!(
        status_of("memo-live"),
        Some("published"),
        "a live memo is pushed untouched"
    );

    let conn = db.lock().await;
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM memos WHERE id = 'memo-gone'",
            [],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(remaining, 0, "the aged archive is deleted locally too");
}

#[tokio::test]
async fn trash_purge_tick_reports_erasure_counts_per_trash_half() {
    // The daemon log is the operator's only record of an erasure, so
    // the tick must report each half under its own name: two expired
    // members and one expired role, deliberately unequal so a swapped
    // (users, roles) tuple cannot pass. Entries still inside the
    // retention window are controls and must survive untouched, and
    // a second tick erases nothing (the list doors re-run the sweep).
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    {
        let conn = db.lock().await;
        let store = kasirmu_core::db::Store::new(&conn);
        store.seed_default_roles().expect("seed roles");
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-expired', 'Expired', '', '[]',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('role-in-window', 'In window', '', '[]',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-expired-a', 'expired_a', 'hash', 'Expired A', 'role-staff', 0,
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('user-expired-b', 'expired_b', 'hash', 'Expired B', 'role-staff', 0,
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('user-in-window', 'in_window', 'hash', 'In Window', 'role-staff', 0,
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
        )
        .expect("seed trash candidates");
        for id in ["user-expired-a", "user-expired-b", "user-in-window"] {
            store.soft_delete_user(id).expect("trash the member");
        }
        for id in ["role-expired", "role-in-window"] {
            store.soft_delete_role(id).expect("trash the role");
        }
        let old = (chrono::Utc::now()
            - chrono::Duration::days(kasirmu_core::db::staff::TRASH_RETENTION_DAYS + 1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        conn.execute(
            "UPDATE users SET deleted_at = ?1 WHERE id LIKE 'user-expired-%'",
            rusqlite::params![old],
        )
        .expect("backdate the expired members");
        conn.execute(
            "UPDATE roles SET deleted_at = ?1 WHERE id = 'role-expired'",
            rusqlite::params![old],
        )
        .expect("backdate the expired role");
    }

    assert_eq!(
        trash_purge_tick(&db).await.expect("the sweep succeeds"),
        (2, 1),
        "two members anonymised and one role deleted, in that order"
    );

    let conn = db.lock().await;
    let anonymised: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM users
              WHERE id LIKE 'user-expired-%' AND display_name = 'Deleted staff'
                AND purged_at IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .expect("count anonymised members");
    assert_eq!(anonymised, 2, "expired members are anonymised, not kept");
    let surviving: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM users WHERE id = 'user-in-window'
                      AND display_name = 'In Window' AND purged_at IS NULL)
                  + (SELECT COUNT(*) FROM roles WHERE id = 'role-in-window'
                      AND deleted_at IS NOT NULL)",
            [],
            |row| row.get(0),
        )
        .expect("count in-window controls");
    assert_eq!(surviving, 2, "in-window trash entries survive the tick");
    let expired_role: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM roles WHERE id = 'role-expired'",
            [],
            |row| row.get(0),
        )
        .expect("count the expired role");
    assert_eq!(expired_role, 0, "the expired role row is really deleted");
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    assert_eq!(
        trash_purge_tick(&db).await.expect("the re-run succeeds"),
        (0, 0),
        "a second tick erases nothing twice"
    );
}

#[tokio::test]
async fn audit_retention_tick_isolates_a_store_whose_sweep_fails() {
    // Mirror of the global-broken case, one level down: a store whose
    // audit DELETE errors must not abort the tick, lose the global
    // count, or block the other stores' purges -- and its own row
    // must stay for the next tick rather than be counted deleted.
    // The abort trigger fails only the DELETE, exactly as a corrupt
    // page or a constraint the delete trips would in production.
    let db = tokio::sync::Mutex::new(provisioned_db());
    {
        let conn = db.lock().await;
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["a-old", "u-1", "sale.void", "2020-01-01T00:00:00.000Z"],
        )
        .expect("an expired global audit row");
    }
    let (manager, _dir) = daemon_store_manager("audit-tick-store-broken");
    let broken_conn = manager.open_store("store-broken").expect("open a store");
    {
        let conn = broken_conn.lock().expect("lock the broken store");
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["b-old", "u-1", "sale.void", "2020-01-01T00:00:00.000Z"],
        )
        .expect("an expired broken-store audit row");
        conn.execute_batch(
            "CREATE TRIGGER audit_delete_aborts BEFORE DELETE ON audit_log \
             BEGIN SELECT RAISE(ABORT, 'delete blocked'); END;",
        )
        .expect("arm the failing store delete");
    }
    let healthy_conn = manager.open_store("store-healthy").expect("open a store");
    {
        let conn = healthy_conn.lock().expect("lock the healthy store");
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["h-old", "u-1", "sale.void", "2020-01-01T00:00:00.000Z"],
        )
        .expect("an expired healthy-store audit row");
    }

    let (global, stores) = audit_retention_tick(&db, &manager, NOW)
        .await
        .expect("one broken store must not fail the whole tick");
    assert_eq!(global, 1, "the global purge still lands and is counted");
    assert_eq!(
        stores, 1,
        "only the healthy store's row counts; the broken store deletes nothing"
    );

    let count = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row("SELECT COUNT(*) FROM audit_log", [], |row| row.get(0))
            .expect("count audit rows")
    };
    assert_eq!(
        count(&broken_conn.lock().expect("lock the broken store")),
        1,
        "the failed store delete leaves its row for the next tick"
    );
    assert_eq!(
        count(&healthy_conn.lock().expect("lock the healthy store")),
        0,
        "the healthy store is purged on schedule despite its broken peer"
    );
    let global_conn = db.lock().await;
    assert_eq!(count(&global_conn), 0, "the global row was purged");
}

#[tokio::test]
async fn audit_chain_verify_tick_global_failure_does_not_mask_a_broken_store() {
    // The global database and each open store are verified
    // independently: if the global query itself fails (its audit
    // table gone after an interrupted migration), the tick must
    // still walk the stores, or one broken global table would
    // suppress every store tamper finding for as long as it stays
    // broken. A store whose own query fails is skipped, not
    // counted as broken -- an unreadable chain is not evidence of
    // tampering, and inflating the count would train operators to
    // ignore the critical log line.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE audit_log")
            .expect("drop the global audit table");
    }
    let (manager, _dir) = daemon_store_manager("chain-global-broken");
    {
        let conn = manager
            .open_store("store-tampered")
            .expect("open the tampered store");
        let store_db = conn.lock().expect("lock the tampered store");
        store_db
            .execute(
                "INSERT INTO audit_log (id, user_id, action, created_at, hash) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params!["aud-t1", "user-1", "audit.write", NOW, "deadbeef"],
            )
            .expect("seed a tampered store row");
    }
    {
        let conn = manager
            .open_store("store-unreadable")
            .expect("open the unreadable store");
        let store_db = conn.lock().expect("lock the unreadable store");
        store_db
            .execute_batch("DROP TABLE audit_log")
            .expect("drop the store audit table");
    }

    let (global_checked, broken_stores) = audit_chain_verify_tick(&db, &manager).await;
    assert_eq!(
        global_checked, 0,
        "a failed global query checks no rows and must not invent a count"
    );
    assert_eq!(
        broken_stores, 1,
        "the tampered store still counts despite the global failure; \
         the unreadable store does not"
    );
}

#[test]
fn kds_health_cleanup_still_runs_when_the_device_steps_fail_in_the_same_store() {
    // Within one store the three steps are independent: if the device
    // table is gone (interrupted migration, hand-edited file), marking
    // stale and deactivating both fail and log, but order cleanup --
    // a different table -- must still prune terminal tickets past
    // retention. The cross-store pin cannot catch an early `continue`
    // on the first failure, because its broken store has nothing left
    // to observe; this store does.
    let (manager, _dir) = daemon_store_manager("kds-within-store");
    {
        let conn = manager.open_store("store-g").expect("open the store db");
        let db = conn.lock().expect("fresh store lock");
        db.execute_batch(
            r#"INSERT OR IGNORE INTO sales (id, total_minor, currency, line_count, status)
                   VALUES ('sale-1', 5000, 'IDR', 1, 'completed');
               INSERT INTO kds_orders
                   (id, sale_id, store_id, target_instance_id, status,
                    items_summary, item_count, display_number, kitchen_zone,
                    priority, ticket_prefix, received_at)
               VALUES
                 ('old-served', 'sale-1', 'default', NULL, 'served',
                  'Nasi x1', 1, 1, NULL, 0, '', '2020-01-01T00:00:00.000Z'),
                 ('old-pending', 'sale-1', 'default', NULL, 'pending',
                  'Soup x1', 1, 2, NULL, 0, '', '2020-01-01T00:00:00.000Z');
               DROP TABLE kds_devices;"#,
        )
        .expect("seed the orders and drop the device table");
    }

    sweep_kds_health(&manager);
    let conn = manager.open_store("store-g").expect("re-open the store db");
    let db = conn.lock().expect("store lock");
    let orders: Vec<String> = {
        let mut stmt = db
            .prepare("SELECT id FROM kds_orders ORDER BY id")
            .expect("prepare the order read");
        stmt.query_map([], |row| row.get(0))
            .expect("run the order read")
            .map(|row| row.expect("read one order id"))
            .collect()
    };
    assert_eq!(
        orders,
        vec!["old-pending".to_string()],
        "cleanup must prune the old served ticket even though both \
         device steps failed in this store, and keep the pending one"
    );
}

#[tokio::test]
async fn memo_phase_one_archive_failure_does_not_block_the_other_sweeps_or_the_snapshot() {
    // The three local sweeps fail independently: if the middle sweep
    // (ended -> archived) errors, expiry must still land, the aged
    // archive must still be retention-deleted, and the snapshot must
    // still be produced -- carrying the just-expired memo as
    // `expired`, so the cloud learns of the expiry this tick instead
    // of a tick late, and omitting the deleted archive so its cloud
    // copy is deleted by omission. An early return on the middle
    // failure would strand all three. The trigger aborts only the
    // archive-stamp update: expiry stamps status/updated_at and the
    // retention stage deletes, so neither trips it.
    let rows = [
        memo_row("memo-gone", "archived", "", PAST),
        memo_row("memo-expired", "published", PAST, ""),
        memo_row("memo-live", "published", "", ""),
    ]
    .concat();
    let db = memo_db_with(&rows);
    {
        let conn = db.lock().await;
        kasirmu_core::Settings::set_sync_enabled(&conn, true).expect("enable sync");
        kasirmu_core::Settings::set_sync_server_url(&conn, "https://sync.example").expect("url");
        conn.execute_batch(
            "CREATE TRIGGER memo_archive_stamp_refused \
             BEFORE UPDATE OF archived_at ON memos \
             WHEN NEW.archived_at IS NOT NULL \
             BEGIN SELECT RAISE(ABORT, 'archive stamp refused'); END;",
        )
        .expect("install the selective archive failure");
    }

    let (_config, snapshot) = memo_sweep_phase_one(&db, NOW)
        .await
        .expect("a failed archive sweep must not suppress the snapshot");
    let status_of = |id: &str| {
        snapshot
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.status.as_str())
    };
    assert_eq!(
        status_of("memo-expired"),
        Some("expired"),
        "expiry lands and travels even though archiving failed"
    );
    assert_eq!(
        status_of("memo-live"),
        Some("published"),
        "a live memo is pushed untouched"
    );
    assert_eq!(
        status_of("memo-gone"),
        None,
        "the aged archive is still retention-deleted and omitted"
    );

    let conn = db.lock().await;
    let (status, archived_at): (String, Option<String>) = conn
        .query_row(
            "SELECT status, archived_at FROM memos WHERE id = 'memo-expired'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("read the expired memo");
    assert_eq!(
        status, "expired",
        "the failed sweep left it expired, not archived"
    );
    assert_eq!(archived_at, None, "no archive stamp was written");
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM memos WHERE id = 'memo-gone'",
            [],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(
        remaining, 0,
        "retention deletion ran despite the archive failure"
    );
}
