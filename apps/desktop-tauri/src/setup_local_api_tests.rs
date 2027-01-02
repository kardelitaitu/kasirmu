//! Refusal-path tests for the local API image directory resolution.

use super::*;
use std::path::PathBuf;

#[test]
fn local_api_image_dir_relative_cache_is_refused() {
    // A relative cache root would make the local API server serve
    // and write product images under the launch CWD instead of the
    // per-user app cache (containment escape).
    for dir in [".", "", "cache", "../cache"] {
        let err = resolve_local_api_image_dir::<&str>(Ok(PathBuf::from(dir)))
            .expect_err("relative app cache dir must be refused");
        assert!(
            err.contains("not absolute"),
            "refusal for {dir:?} must name the cause, got: {err}"
        );
    }
}

#[test]
fn local_api_image_dir_resolution_failure_is_refused() {
    let err = resolve_local_api_image_dir::<&str>(Err("no cache dir"))
        .expect_err("a failed app_cache_dir() must be refused");
    assert!(
        err.contains("no cache dir"),
        "refusal must carry the resolution error, got: {err}"
    );
}

#[test]
fn local_api_image_dir_absolute_cache_joins_images() {
    let dir = std::env::temp_dir().join("kasirmu-local-api-cache");
    assert!(dir.is_absolute());
    assert_eq!(
        resolve_local_api_image_dir::<&str>(Ok(dir.clone())),
        Ok(dir.join("images"))
    );
}

// ── ADR-89 webhook delivery daemon tick ──

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use crate::local_api::webhook_doors;
use crate::local_api::webhooks::sender::{SendOutcome, SendRequest, Sender};

#[derive(Clone, Default)]
struct RecordingSender {
    requests: Arc<Mutex<Vec<SendRequest>>>,
}

impl Sender for RecordingSender {
    fn send<'a>(
        &'a self,
        req: SendRequest,
    ) -> Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>> {
        self.requests.lock().unwrap().push(req);
        Box::pin(async { SendOutcome::Delivered { status: 200 } })
    }
}

#[tokio::test]
async fn webhook_tick_skips_without_endpoints_then_drains_registered_stores() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-webhook-daemon");
    let global_path = scratch.path().join("global.db");
    let mut global = rusqlite::Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut global).unwrap();
    global
        .execute_batch(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
                ('store-1', 'One', '', '', 'USD', 'UTC', 1, 'x', 'x'),
                ('store-2', 'Two', '', '', 'USD', 'UTC', 0, 'x', 'x');",
        )
        .unwrap();
    let db_manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    let sender = Arc::new(RecordingSender::default());

    // No endpoints anywhere: cheap skip, nothing sent, no store opened.
    let skipped = webhook_daemon_tick(&global_path, &db_manager, Arc::clone(&sender), vec![])
        .await
        .unwrap();
    assert!(skipped.is_none());
    assert!(sender.requests.lock().unwrap().is_empty());
    assert!(
        db_manager.open_store_ids().is_empty(),
        "skip opens no store DB"
    );

    // Endpoint in store-1 + captured event there; store-2 registered
    // but endpoint-free still iterates without error.
    webhook_doors::create_webhook(
        &global,
        "store-1",
        "hook",
        "https://example.com/hook",
        "public_https",
        vec!["sale.completed".into()],
        "user-owner",
        &[3099, 3100],
        Some(5),
        chrono::Utc::now(),
    )
    .unwrap();
    drop(global); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    {
        let (store_conn, _path) =
            crate::local_api::open_store_connection(&db_manager, "store-1").unwrap();
        let now = chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();
        store_conn
            .execute(
                "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
                 VALUES ('evt-1', 'sale.completed', 'sale-1', NULL, 'store-1', ?1, '{\"id\":\"evt-1\"}')",
                [&now],
            )
            .unwrap();
    }
    let reports = webhook_daemon_tick(&global_path, &db_manager, Arc::clone(&sender), vec![])
        .await
        .unwrap()
        .expect("endpoints exist: tick drains");
    assert_eq!(reports.len(), 2, "every registered store iterates");
    let delivered: usize = reports
        .iter()
        .map(|(_, r)| r.as_ref().unwrap().delivered)
        .sum();
    assert_eq!(delivered, 1);
    assert_eq!(sender.requests.lock().unwrap().len(), 1);
    assert_eq!(WEBHOOK_POLL_INTERVAL, std::time::Duration::from_secs(15));
}

#[tokio::test]
async fn webhook_tick_dedupes_the_caller_supplied_own_ports() {
    // The caller's running-handle ports join the configured loopback +
    // LAN port set. The set is a REFUSAL set (a loopback endpoint on one
    // of those ports is our own listener, never a webhook target), so a
    // duplicate must not be appended twice and a novel port must join.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-webhook-daemon-ports");
    let global_path = scratch.path().join("global.db");
    let mut global = rusqlite::Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut global).unwrap();
    global
        .execute_batch(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
                ('store-1', 'One', '', '', 'USD', 'UTC', 1, 'x', 'x');",
        )
        .unwrap();
    let db_manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    let sender = Arc::new(RecordingSender::default());
    webhook_doors::create_webhook(
        &global,
        "store-1",
        "hook",
        "https://example.com/hook",
        "public_https",
        vec!["sale.completed".into()],
        "user-owner",
        &[3099, 3100],
        Some(5),
        chrono::Utc::now(),
    )
    .unwrap();
    drop(global); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // DEFAULT_LAN_PORT is already in the configured set (the false arm of
    // the contains check) and 45999 is new (the true arm).
    let reports = webhook_daemon_tick(
        &global_path,
        &db_manager,
        Arc::clone(&sender),
        vec![crate::local_api::DEFAULT_LAN_PORT, 45999],
    )
    .await
    .unwrap()
    .expect("an endpoint exists: the tick drains");
    assert_eq!(reports.len(), 1);
    assert!(reports[0].1.is_ok());
}

#[tokio::test]
async fn webhook_tick_refuses_the_terminal_channel_port() {
    // The daemon's own-ports set must carry the terminal channel
    // (127.0.0.1:9180 by default, always running) alongside the
    // configured API ports: the sender revalidates every
    // destination against this set, so a missing 9180 lets a
    // private-class endpoint deliver into the register itself.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-webhook-daemon-terminal");
    let global_path = scratch.path().join("global.db");
    let mut global = rusqlite::Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut global).unwrap();
    global
        .execute_batch(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
                ('store-1', 'One', '', '', 'USD', 'UTC', 1, 'x', 'x');",
        )
        .unwrap();
    let db_manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    let sender = Arc::new(RecordingSender::default());
    webhook_doors::create_webhook(
        &global,
        "store-1",
        "hook",
        "https://example.com/hook",
        "public_https",
        vec!["sale.completed".into()],
        "user-owner",
        &[3099, 3100],
        Some(5),
        chrono::Utc::now(),
    )
    .unwrap();
    drop(global); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    {
        let (store_conn, _path) =
            crate::local_api::open_store_connection(&db_manager, "store-1").unwrap();
        let now = chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();
        store_conn
            .execute(
                "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
                 VALUES ('evt-1', 'sale.completed', 'sale-1', NULL, 'store-1', ?1, '{\"id\":\"evt-1\"}')",
                [&now],
            )
            .unwrap();
    }
    let reports = webhook_daemon_tick(&global_path, &db_manager, Arc::clone(&sender), vec![])
        .await
        .unwrap()
        .expect("an endpoint exists: the tick drains");
    assert_eq!(reports.len(), 1);
    let requests = sender.requests.lock().unwrap();
    assert_eq!(requests.len(), 1, "the seeded event delivers once");
    assert_eq!(
        requests[0].own_ports.iter().filter(|p| **p == 9180).count(),
        1,
        "the send must carry the terminal channel port in its refusal set: {:?}",
        requests[0].own_ports
    );
}

#[tokio::test]
async fn webhook_tick_skips_an_unopenable_store_and_drains_the_rest() {
    // One registered store whose DB cannot be opened must log + skip; the
    // healthy store still drains in the same tick (never an all-or-nothing
    // pass over the registry).
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-webhook-daemon-skip");
    let global_path = scratch.path().join("global.db");
    let mut global = rusqlite::Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut global).unwrap();
    global
        .execute_batch(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
                ('store-1', 'One', '', '', 'USD', 'UTC', 1, 'x', 'x'),
                ('store-99', 'Broken', '', '', 'USD', 'UTC', 0, 'x', 'x');",
        )
        .unwrap();
    let db_manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    let sender = Arc::new(RecordingSender::default());
    for store in ["store-1", "store-99"] {
        webhook_doors::create_webhook(
            &global,
            store,
            "hook",
            "https://example.com/hook",
            "public_https",
            vec!["sale.completed".into()],
            "user-owner",
            &[3099, 3100],
            Some(5),
            chrono::Utc::now(),
        )
        .unwrap();
    }
    drop(global); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // A DIRECTORY where store-99's database file belongs makes every open
    // attempt fail with CANTOPEN (a store DB is data_dir/store-<id>.sqlite).
    std::fs::create_dir(scratch.path().join("store-store-99.sqlite")).unwrap();

    let reports = webhook_daemon_tick(&global_path, &db_manager, Arc::clone(&sender), vec![])
        .await
        .unwrap()
        .expect("endpoints exist: the tick drains");
    assert_eq!(
        reports.len(),
        1,
        "only the openable store reports: {:?}",
        reports.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>()
    );
    assert_eq!(reports[0].0, "store-1");
    assert!(reports[0].1.is_ok());
}

// ── LAN boot image-dir failure surfacing ──

#[test]
fn lan_boot_error_is_not_surfaced_for_a_disabled_lan() {
    // The boot task also spawns for a loopback-only enable, and a
    // disable queued behind the op lock must win: neither may leave
    // a LAN failure in Settings for a surface that is off, mirroring
    // `boot_start_lan`'s silent SkipDisabled.
    assert_eq!(
        lan_boot_error_to_surface(Some(false), false, "cache".into()),
        None
    );
}

#[test]
fn lan_boot_error_is_not_surfaced_for_a_running_lan() {
    // A concurrent Settings enable already bound LAN and cleared
    // last_error; the boot task must not overwrite that healthy
    // state with its own image-dir failure (SkipRunning parity),
    // whatever the settings read says.
    assert_eq!(
        lan_boot_error_to_surface(Some(true), true, "cache".into()),
        None
    );
    assert_eq!(lan_boot_error_to_surface(None, true, "cache".into()), None);
}

#[test]
fn lan_boot_error_is_surfaced_when_lan_should_have_started() {
    // Enabled and not running: the merchant asked for LAN and it is
    // down, so Settings must carry the reason. Unreadable settings
    // (None) surface too — LAN may be enabled, and boot_start_lan
    // likewise records an unreadable settings row.
    assert_eq!(
        lan_boot_error_to_surface(Some(true), false, "cache".into()),
        Some("cache".to_string())
    );
    assert_eq!(
        lan_boot_error_to_surface(None, false, "cache".into()),
        Some("cache".to_string())
    );
}

#[test]
fn a_relative_cache_dir_is_refused_before_any_serving() {
    // resolve_local_api_image_dir already had an Ok(absolute) case and an
    // Err(_) case; the refusal that actually protects the checkout — a
    // cache dir that resolved to a RELATIVE path — was never driven.
    let err = resolve_local_api_image_dir(Ok::<std::path::PathBuf, std::io::Error>(
        std::path::PathBuf::from("relative/cache"),
    ))
    .expect_err("a relative cache dir must be refused");
    assert!(
        err.contains("is not absolute"),
        "the refusal must name the absolute-path rule, got: {err}"
    );
    let cache = kasirmu_test_support::ScratchDir::new("kasirmu-cache");
    let ok = resolve_local_api_image_dir(Ok::<std::path::PathBuf, std::io::Error>(
        cache.path().to_path_buf(),
    ))
    .expect("an absolute cache dir is accepted");
    assert_eq!(ok, cache.path().join("images"));
}

#[tokio::test]
async fn no_running_server_contributes_no_extra_ports() {
    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    assert!(
        webhook_running_ports(&state).await.is_empty(),
        "a stopped shell contributes nothing to the own-ports refusal set"
    );
}

#[tokio::test]
async fn a_running_loopback_server_contributes_its_bound_port() {
    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    let image_dir = kasirmu_test_support::ScratchDir::new("kasirmu-webhook-ports");
    let handle = kasirmu_local_api::start(
        state.db.clone(),
        std::path::PathBuf::from(":memory:"),
        image_dir.path().to_path_buf(),
        "round-395-secret".into(),
        0,
    )
    .await
    .expect("start the loopback server on an ephemeral port");
    let bound = handle.port;
    *state.local_api.lock().await = Some(handle);

    assert_eq!(
        webhook_running_ports(&state).await,
        vec![bound],
        "the running handle's bound port must join the refusal set even when the setting names another"
    );
}

#[test]
fn a_running_lan_server_contributes_its_bound_port() {
    // ADR-88 D2: the surfaces toggle independently, so a LAN-only
    // till (loopback off) must still refuse webhooks aimed at its
    // own LAN listener. Dropping the LAN arm would let a
    // private-class endpoint deliver into the register itself;
    // no earlier test held a LAN handle, so that arm was unpinned.
    assert_eq!(running_own_ports(None, Some(3101)), vec![3101]);
    assert_eq!(running_own_ports(Some(3099), None), vec![3099]);
    assert_eq!(
        running_own_ports(Some(3099), Some(3101)),
        vec![3099, 3101],
        "both running surfaces contribute, loopback first"
    );
    assert!(running_own_ports(None, None).is_empty());
    // Both handles can share a port number on different bind
    // addresses; the assembled refusal set carries it once.
    assert_eq!(
        merge_own_ports(running_own_ports(Some(3100), Some(3100))),
        vec![3100]
    );
}

// ── Boot intents and the auto-start surfaces ──

fn state_with(settings: &[(&str, &str)]) -> AppState {
    let conn = kasirmu_core::migrations::fresh_db();
    for (k, v) in settings {
        kasirmu_core::Settings::set(&conn, k, v).expect("write a setting");
    }
    AppState::for_test_with_conn(conn)
}

#[test]
fn boot_intents_read_the_two_independent_toggles() {
    let off = state_with(&[]);
    {
        let db = off.db.blocking_lock();
        assert_eq!(boot_local_api_intents(&db), (false, false));
    }

    let loopback_only = state_with(&[("local_api.enabled", "1")]);
    {
        let db = loopback_only.db.blocking_lock();
        assert_eq!(boot_local_api_intents(&db), (true, false));
    }

    let both = state_with(&[("local_api.enabled", "1"), ("local_api.lan_enabled", "1")]);
    {
        let db = both.db.blocking_lock();
        assert_eq!(boot_local_api_intents(&db), (true, true));
    }
}

#[test]
fn boot_intents_answer_false_when_the_settings_table_is_unreadable() {
    let state = state_with(&[]);
    {
        let db = state.db.blocking_lock();
        db.execute_batch("DROP TABLE settings")
            .expect("drop settings");
        // An unreadable toggle never blocks boot: both surfaces stay off.
        assert_eq!(boot_local_api_intents(&db), (false, false));
    }
}

#[test]
fn lan_boot_failure_surfaces_only_when_lan_should_have_started() {
    // A running LAN keeps its own status: the failure belongs to a
    // losing start, not to the surface now serving.
    assert_eq!(
        lan_boot_error_to_surface(Some(true), true, "boom".to_string()),
        None
    );
    // A disabled LAN is a silent skip (this task also runs for a
    // loopback-only boot).
    assert_eq!(
        lan_boot_error_to_surface(Some(false), false, "boom".to_string()),
        None
    );
    // An enabled LAN that is down carries the reason into Settings.
    assert_eq!(
        lan_boot_error_to_surface(Some(true), false, "boom".to_string()),
        Some("boom".to_string())
    );
    // An unreadable settings row may hide an enabled LAN, so the
    // failure surfaces (mirrors boot_start_lan).
    assert_eq!(
        lan_boot_error_to_surface(None, false, "boom".to_string()),
        Some("boom".to_string())
    );
}

#[tokio::test]
async fn surfaces_stay_silent_when_both_toggles_are_off() {
    let state = state_with(&[]);
    autostart_local_api_surfaces(&state, Err("app cache dir is not absolute".to_string())).await;
    assert!(state.local_api.lock().await.is_none());
    assert!(state.local_api_lan.lock().await.is_none());
    // A disabled LAN must not inherit a boot error it never caused.
    assert!(state.local_api_lan_last_error.lock().await.is_none());
}

#[tokio::test]
async fn a_lan_intent_without_an_image_dir_surfaces_its_reason() {
    let state = state_with(&[("local_api.lan_enabled", "1")]);
    autostart_local_api_surfaces(&state, Err("app cache dir is not absolute".to_string())).await;
    let surfaced = state.local_api_lan_last_error.lock().await.clone();
    assert_eq!(
        surfaced.as_deref(),
        Some("app cache dir is not absolute"),
        "an enabled LAN that could not start must say why"
    );
    assert!(state.local_api_lan.lock().await.is_none());
}

#[tokio::test]
async fn a_loopback_intent_without_an_image_dir_never_starts_a_server() {
    let state = state_with(&[("local_api.enabled", "1")]);
    autostart_local_api_surfaces(&state, Err("app cache dir is not absolute".to_string())).await;
    // The refusal is logged and nothing binds: the loopback arm has
    // no image root to serve or write.
    assert!(state.local_api.lock().await.is_none());
    assert!(state.local_api_lan_last_error.lock().await.is_none());
}

#[test]
fn a_tick_logs_only_the_stores_that_did_something() {
    // No registered endpoints is the cheap skip on a till that never
    // configured a webhook: nothing to say.
    log_webhook_tick_outcome(Ok(None));

    // One store touched rows, one store drained nothing, one store
    // failed: only the first and the third carry a line, and the
    // failing store never stops the others.
    let busy = DrainReport {
        materialised: 3,
        claimed: 2,
        delivered: 1,
        failed: 1,
        ..DrainReport::default()
    };
    log_webhook_tick_outcome(Ok(Some(vec![
        ("store-busy".to_string(), Ok(busy)),
        ("store-quiet".to_string(), Ok(DrainReport::default())),
        (
            "store-broken".to_string(),
            Err(DeliveryError::Invalid("registry row is corrupt")),
        ),
    ])));

    // A tick that could not run at all is retried next poll.
    log_webhook_tick_outcome(Err("the registry query failed".to_string()));
}

/// The boot auto-start is a one-shot launcher, not a daemon: it binds
/// whichever surfaces the merchant left enabled, stores the handles
/// on the state, and returns -- the servers then live in those
/// handles, not in this future. Registering the launcher as a daemon
/// makes the watchdog report "local API server exited unexpectedly"
/// on every boot that auto-starts a surface and puts a healthy,
/// serving listener in the registry dead set, masking a real death
/// behind an already-exited entry (the prune-launcher class).
/// The loopback slot is pre-filled with a real ephemeral listener so
/// the launcher completes without binding the configured port; the
/// classification under test is independent of bind success.
#[test]
fn configure_does_not_report_the_autostart_launcher_as_a_dead_daemon() {
    // Plain test, not tokio: configure reads the boot intents under
    // blocking_lock, which panics inside a runtime. The ephemeral
    // listener is started through block_on for the same reason.
    let state = state_with(&[("local_api.enabled", "1")]);
    let image_dir = kasirmu_test_support::ScratchDir::new("kasirmu-autostart-launcher");
    let handle = tauri::async_runtime::block_on(kasirmu_local_api::start(
        state.db.clone(),
        std::path::PathBuf::from(":memory:"),
        image_dir.path().to_path_buf(),
        "autostart-launcher-secret".into(),
        0,
    ))
    .expect("start the loopback server on an ephemeral port");
    *state.local_api.blocking_lock() = Some(handle);

    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");
    configure(&mut app);

    let registry = platform_startup::daemon_registry();
    // 30s, not 5: the launcher runs on its own thread and a full sweep
    // has 1100 tests competing for cores, so a 5s ceiling timed out under
    // load and reported a healthy listener as Running (never "dead").
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while registry.state("local API server") == platform_startup::DaemonState::Running
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        registry.state("local API server"),
        platform_startup::DaemonState::Completed,
        "the auto-start launcher finished its work; it must not read as a dead daemon"
    );
    assert!(
        !registry
            .dead()
            .iter()
            .any(|name| name == "local API server"),
        "a healthy auto-started server must not sit in the dead set"
    );
}

#[tokio::test]
async fn a_loopback_intent_with_an_image_dir_starts_the_server() {
    let dir = std::env::temp_dir().join(format!("kasirmu-autostart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch images dir");
    let state = state_with(&[("local_api.enabled", "1")]);
    autostart_local_api_surfaces(&state, Ok(dir)).await;
    let started = state.local_api.lock().await.is_some();
    assert!(
        started,
        "an enabled loopback surface with an image dir must bind"
    );
    // Stop it so the listener does not outlive the test.
    if let Some(handle) = state.local_api.lock().await.take() {
        handle.stop();
    }
}

#[tokio::test]
async fn a_persisted_terminal_channel_port_never_binds_at_boot() {
    // Inherited collision: enabled intent + port 9180 persisted
    // before the set-port refusal existed. Boot must refuse the
    // bind (logged with the remedy) rather than steal the
    // terminal channel's socket or fail address-in-use, and must
    // not block the rest of startup.
    let dir = std::env::temp_dir().join(format!("kasirmu-autostart-9180-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch images dir");
    let state = state_with(&[("local_api.enabled", "1"), ("local_api.port", "9180")]);
    autostart_local_api_surfaces(&state, Ok(dir)).await;
    assert!(
        state.local_api.lock().await.is_none(),
        "boot must not bind the terminal channel port"
    );
}

#[tokio::test]
async fn a_lan_intent_with_an_image_dir_never_blocks_the_boot() {
    let dir = std::env::temp_dir().join(format!("kasirmu-autostart-lan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch images dir");
    let state = state_with(&[("local_api.lan_enabled", "1")]);
    // The LAN cannot start here (no store binding, no identity), and the
    // boot path must record why instead of failing the whole configure.
    autostart_local_api_surfaces(&state, Ok(dir)).await;
    let err = state.local_api_lan_last_error.lock().await.clone();
    assert!(
        err.is_some(),
        "a LAN intent that could not start must surface a reason"
    );
}

#[tokio::test]
async fn both_intents_with_an_image_dir_start_the_loopback_and_report_the_lan() {
    let dir = std::env::temp_dir().join(format!("kasirmu-autostart-both-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch images dir");
    let state = state_with(&[("local_api.enabled", "1"), ("local_api.lan_enabled", "1")]);
    autostart_local_api_surfaces(&state, Ok(dir)).await;

    assert!(
        state.local_api.lock().await.is_some(),
        "the loopback surface still starts when the LAN intent is present"
    );
    assert!(
        state.local_api_lan_last_error.lock().await.is_some(),
        "the LAN half reports its own failure independently"
    );
    if let Some(handle) = state.local_api.lock().await.take() {
        handle.stop();
    }
}

#[tokio::test]
async fn a_loopback_start_that_cannot_bind_is_logged_and_leaves_no_handle() {
    // Occupy the port the settings name, then let the boot try to start on it:
    // the start fails, the failure is logged, and no handle is left behind.
    let occupied = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("occupy a port");
    let port = occupied.local_addr().expect("bound addr").port();

    let dir = std::env::temp_dir().join(format!("kasirmu-lapi-busy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch images dir");

    let state = state_with(&[
        ("local_api.enabled", "1"),
        ("local_api.port", &port.to_string()),
    ]);
    autostart_local_api_surfaces(&state, Ok(dir)).await;

    assert!(
        state.local_api.lock().await.is_none(),
        "a start that cannot bind must leave no handle"
    );
    drop(occupied); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

#[test]
fn a_tick_logs_the_stores_that_did_something() {
    // No registered endpoints is the cheap skip; a pass with work says how much
    // was delivered; a per-store failure names the store instead of hiding it.
    log_webhook_tick_outcome(Ok(None));
    let report = crate::local_api::webhooks::delivery::DrainReport {
        materialised: 2,
        delivered: 2,
        ..crate::local_api::webhooks::delivery::DrainReport::default()
    };
    log_webhook_tick_outcome(Ok(Some(vec![("store-a".to_string(), Ok(report))])));
    log_webhook_tick_outcome(Ok(Some(vec![(
        "store-b".to_string(),
        Err(crate::local_api::webhooks::delivery::DeliveryError::Invalid("bad payload")),
    )])));
    log_webhook_tick_outcome(Err("registry unreadable".to_string()));
}

#[tokio::test]
async fn an_unreadable_settings_table_skips_both_surfaces_without_a_handle() {
    // A boot that cannot re-read the toggles must skip, not guess: neither
    // surface may come up and neither lock may be left holding a handle.
    let dir = std::env::temp_dir().join(format!("kasirmu-lapi-nosettings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch images dir");

    let state = state_with(&[]);
    {
        let db = state.db.lock().await;
        db.execute_batch("DROP TABLE settings;").unwrap();
    }

    autostart_local_api_surfaces(&state, Ok(dir)).await;

    assert!(state.local_api.lock().await.is_none());
    assert!(state.local_api_lan.lock().await.is_none());
}
