//! Desktop sync shim tests — the seventeen `_scoped` doors in `sync.rs`.
//!
//! The module doc says thirteen of sixteen commands "live in the headless
//! `kasirmu_bridge::sync`", and the bridge suite covers those bodies. What no test
//! ever entered is this file: the shell doors that resolve the session, enforce the
//! per-door permission, hand the bridge its `BridgeCtx` and map the answer back. The
//! three `pg_sync_*` doors and `settings_changed_sink` keep their bodies HERE, so
//! they are the only part of the surface whose logic is not mirrored in the bridge.
//!
//! Every case runs against an unconfigured store: the doors must answer without a
//! server, and a test that needed one would be measuring the network, not the shim.

use super::*;
use kasirmu_core::Store;
use kasirmu_core::events::SettingsUpdated;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const SYNC_TOKEN: &str = "tok-sync-shim";
/// A session that resolves but holds no `sync:manage`: the gate every door here
/// shares, proven from the refusing side once.
const VIEWER_TOKEN: &str = "tok-sync-viewer-shim";
const STORE: &str = "store-a";

fn sync_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-sync', 'Sync', 'Sync administration', '["sync:manage"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('role-sync-viewer', 'Sync viewer', 'Reads only', '["reports:view"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-sync', 'sync', 'hash-not-a-real-pin', 'Sync', 'role-sync', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-sync-viewer', 'sync-viewer', 'hash-not-a-real-pin', 'Sync Viewer', 'role-sync-viewer', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    let mut sessions = state.session_store.write().unwrap();
    sessions.insert(
        SYNC_TOKEN.into(),
        SessionContext::new(
            "user-sync".into(),
            "role-sync".into(),
            "terminal-1".into(),
            STORE.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    sessions.insert(
        VIEWER_TOKEN.into(),
        SessionContext::new(
            "user-sync-viewer".into(),
            "role-sync-viewer".into(),
            "terminal-2".into(),
            STORE.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    drop(sessions); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    (state, temp_dir)
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

/// One recorded emission: the event name and its payload.
type Emitted = (&'static str, serde_json::Value);

/// The `EventSink` the daemons broadcast through when the shell supplies one.
#[derive(Default)]
struct RecordingSink {
    emitted: std::sync::Mutex<Vec<Emitted>>,
}

impl EventSink for RecordingSink {
    fn emit(&self, event: &'static str, payload: serde_json::Value) {
        self.emitted.lock().unwrap().push((event, payload));
    }
}

#[tokio::test]
async fn sync_settings_round_trip_and_the_targets_they_refuse() {
    let (state, _temp_dir) = sync_state();
    let app = mock_app(state);
    let t = SYNC_TOKEN.to_string();

    let before = ok(
        "get_sync_settings_scoped",
        get_sync_settings_scoped(t.clone(), app.state()).await,
    );
    assert!(before.server_url.is_none(), "a fresh store has no sync URL");
    assert!(!before.has_api_key);
    assert!(!before.enabled);
    assert!(
        !before.resolved_origin.is_empty(),
        "the DTO always names the origin the app resolved, even unconfigured"
    );

    // Enabled-with-no-target is the refusal that keeps the toggle honest: the row
    // must not say "on" while the daemon would skip every tick.
    let no_target = update_sync_settings_scoped(
        UpdateSyncSettingsArgs {
            server_url: None,
            api_key: Some("unused".into()),
            enabled: true,
        },
        t.clone(),
        app.state(),
    )
    .await;
    assert!(
        matches!(no_target, Err(AppError::Invalid(_))),
        "enabling sync without a URL must be refused, got {no_target:?}"
    );

    ok(
        "update_sync_settings_scoped",
        update_sync_settings_scoped(
            UpdateSyncSettingsArgs {
                server_url: Some("https://sync.example.test".into()),
                api_key: Some("super-secret-sync-key".into()),
                enabled: true,
            },
            t.clone(),
            app.state(),
        )
        .await,
    );
    let after = ok(
        "get_sync_settings_scoped",
        get_sync_settings_scoped(t.clone(), app.state()).await,
    );
    assert_eq!(
        after.server_url.as_deref(),
        Some("https://sync.example.test")
    );
    assert!(after.has_api_key, "the stored key reads as a presence bool");
    assert!(after.enabled);
    let wire = serde_json::to_string(&after).unwrap();
    assert!(
        !wire.contains("super-secret-sync-key"),
        "the API key itself must never cross IPC: {wire}"
    );

    let pg_before = ok(
        "get_pg_sync_settings_scoped",
        get_pg_sync_settings_scoped(t.clone(), app.state()).await,
    );
    assert!(!pg_before.enabled);
    assert!(pg_before.host.is_none());
    assert!(!pg_before.has_password);
    assert!(!pg_before.require_tls);

    let pg_no_host = update_pg_sync_settings_scoped(
        UpdatePgSyncSettingsArgs {
            enabled: true,
            host: None,
            port: None,
            dbname: None,
            user: None,
            password: None,
            require_tls: None,
        },
        t.clone(),
        app.state(),
    )
    .await;
    assert!(
        matches!(pg_no_host, Err(AppError::Invalid(_))),
        "enabling PG sync with no connection target must be refused, got {pg_no_host:?}"
    );

    ok(
        "update_pg_sync_settings_scoped",
        update_pg_sync_settings_scoped(
            UpdatePgSyncSettingsArgs {
                enabled: true,
                host: Some("pg.example.test".into()),
                port: Some("5432".into()),
                dbname: Some("kasirmu".into()),
                user: Some("sync".into()),
                password: Some("pg-secret".into()),
                require_tls: Some(true),
            },
            t.clone(),
            app.state(),
        )
        .await,
    );
    let pg_after = ok(
        "get_pg_sync_settings_scoped",
        get_pg_sync_settings_scoped(t.clone(), app.state()).await,
    );
    assert!(pg_after.enabled);
    assert_eq!(pg_after.host.as_deref(), Some("pg.example.test"));
    assert_eq!(pg_after.port.as_deref(), Some("5432"));
    assert_eq!(pg_after.dbname.as_deref(), Some("kasirmu"));
    assert_eq!(pg_after.user.as_deref(), Some("sync"));
    assert!(
        pg_after.has_password,
        "the password reads as a presence bool"
    );
    assert!(
        pg_after.require_tls,
        "the TLS requirement survives the save"
    );
    assert!(
        !serde_json::to_string(&pg_after)
            .unwrap()
            .contains("pg-secret")
    );
}

#[tokio::test]
async fn the_settings_sink_reemits_the_ui_event_and_tolerates_no_listener() {
    let sink = std::sync::Arc::new(RecordingSink::default());
    let forwarded = settings_changed_sink(Some(sink.clone()));
    forwarded(&SettingsUpdated {
        changed_keys: vec!["receipt.footer".into(), "store.name".into()],
        terminal_id: "terminal-9".into(),
    });

    let emitted = sink.emitted.lock().unwrap();
    assert_eq!(emitted.len(), 1, "one settings event, one emission");
    let (event, payload) = &emitted[0];
    assert_eq!(*event, "settings_updated");
    assert_eq!(payload["terminal_id"], "terminal-9");
    assert_eq!(payload["changed_keys"][0], "receipt.footer");
    assert_eq!(payload["changed_keys"][1], "store.name");
    drop(emitted); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Headless: the daemons still run with no Tauri handle, and the module doc
    // says that broadcast is a no-op rather than a failure.
    let headless = settings_changed_sink(None);
    headless(&SettingsUpdated {
        changed_keys: vec!["brand.primary_colour".into()],
        terminal_id: "terminal-1".into(),
    });
}

#[tokio::test]
async fn the_pg_daemon_doors_gate_on_sync_manage_and_report_their_state() {
    let (state, _temp_dir) = sync_state();
    let app = mock_app(state);
    let t = SYNC_TOKEN.to_string();

    let denied = pg_sync_status_scoped(VIEWER_TOKEN.to_string(), app.state()).await;
    assert!(
        matches!(denied, Err(AppError::PermissionDenied(_))),
        "a session without sync:manage may not read the PG daemon status, got {denied:?}"
    );
    let denied_start = pg_sync_start_scoped(VIEWER_TOKEN.to_string(), app.state()).await;
    assert!(
        matches!(denied_start, Err(AppError::PermissionDenied(_))),
        "nor start it, got {denied_start:?}"
    );

    let stopped = ok(
        "pg_sync_status_scoped",
        pg_sync_status_scoped(t.clone(), app.state()).await,
    );
    assert!(!stopped.running, "a fresh daemon is not running");

    // stop() reports true when there was no worker to join: the shim turns that
    // into Ok, not the shutdown-grace error.
    ok(
        "pg_sync_stop_scoped",
        pg_sync_stop_scoped(t.clone(), app.state()).await,
    );

    ok(
        "pg_sync_start_scoped",
        pg_sync_start_scoped(t.clone(), app.state()).await,
    );
    let running = ok(
        "pg_sync_status_scoped",
        pg_sync_status_scoped(t.clone(), app.state()).await,
    );
    assert!(running.running, "start must leave the daemon running");

    let again = pg_sync_start_scoped(t.clone(), app.state()).await;
    assert!(
        matches!(again, Err(AppError::Invalid(ref message)) if message.contains("already running")),
        "a second start must be an error, never a silent Ok, got {again:?}"
    );

    ok(
        "pg_sync_stop_scoped",
        pg_sync_stop_scoped(t.clone(), app.state()).await,
    );
    let after_stop = ok(
        "pg_sync_status_scoped",
        pg_sync_status_scoped(t.clone(), app.state()).await,
    );
    assert!(!after_stop.running, "stop must clear the running flag");
}

#[tokio::test]
async fn an_unconfigured_store_answers_every_sync_door_without_a_server() {
    let (state, _temp_dir) = sync_state();
    let app = mock_app(state);
    let t = SYNC_TOKEN.to_string();

    let token = ok(
        "request_sync_token_scoped",
        request_sync_token_scoped(t.clone(), app.state()).await,
    );
    assert!(!token.ok);
    assert!(
        token.status.contains("No server URL configured"),
        "the refusal names the missing configuration, got {:?}",
        token.status
    );

    let plan = ok(
        "get_sync_plan_scoped",
        get_sync_plan_scoped(t.clone(), app.state()).await,
    );
    assert!(!plan.ok, "an unconfigured store has no tenant plan");
    assert!(plan.plan.is_none());

    let attempt = ok(
        "sync_run_scoped",
        sync_run_scoped(t.clone(), app.state()).await,
    );
    assert_eq!(attempt.synced, 0);
    assert_eq!(attempt.failed, 0);
    assert!(
        attempt
            .error
            .as_deref()
            .is_some_and(|error| error.contains("not configured")),
        "a run with no configuration reports why it did nothing, got {attempt:?}"
    );

    let pull = ok(
        "sync_pull_scoped",
        sync_pull_scoped(
            SyncPullArgs {
                confirm_destructive: true,
            },
            t.clone(),
            app.state(),
        )
        .await,
    );
    assert_eq!(pull.products_pulled, 0);
    assert!(
        pull.error
            .as_deref()
            .is_some_and(|error| error.contains("not configured")),
        "a consented pull with no configuration explains itself, got {pull:?}"
    );

    let unconsented = sync_pull_scoped(
        SyncPullArgs {
            confirm_destructive: false,
        },
        t.clone(),
        app.state(),
    )
    .await;
    assert!(
        matches!(unconsented, Err(AppError::Invalid(ref message)) if message.contains("confirm_destructive")),
        "a pull without explicit consent must be refused before anything is touched, got {unconsented:?}"
    );

    let conflicts = ok(
        "list_sync_conflicts_scoped",
        list_sync_conflicts_scoped(
            t.clone(),
            app.state(),
            ListSyncConflictsArgs {
                status: None,
                severity: None,
            },
        )
        .await,
    );
    assert!(
        conflicts.is_empty(),
        "no server means no conflict queue, and an empty queue is an answer not an error"
    );

    let resolved = ok(
        "resolve_sync_conflict_scoped",
        resolve_sync_conflict_scoped(
            t.clone(),
            app.state(),
            ResolveSyncConflictArgs {
                id: "conflict-1".into(),
                resolution: "local".into(),
            },
        )
        .await,
    );
    assert!(
        !resolved,
        "a decision with nowhere to send it records nothing and says so with false"
    );
}

#[tokio::test]
async fn both_probe_doors_answer_a_refused_target_without_hanging() {
    let (state, _temp_dir) = sync_state();
    // Pin the target to a REFUSED port: the local default may be served by a
    // developer's own dev server, so asserting "not ok" against the fallback
    // would measure this machine, not the door.
    {
        let conn = state.db.lock().await;
        platform_core::settings::Settings::set_sync_server_url(&conn, "http://127.0.0.1:1")
            .unwrap();
    }
    {
        let store = state.db_manager.open_store(STORE).unwrap();
        let db = store.lock().unwrap();
        platform_core::settings::Settings::set_sync_server_url(&db, "http://127.0.0.1:1").unwrap();
    }
    let app = mock_app(state);
    let t = SYNC_TOKEN.to_string();

    // The UNSCOPED probe takes no session at all: it is the pre-session pill,
    // so it must answer from the saved settings and never hang.
    let unscoped = ok(
        "test_sync_connection",
        test_sync_connection(app.state()).await,
    );
    assert!(
        !unscoped.ok,
        "a refused target is not a connection: {unscoped:?}"
    );
    assert!(!unscoped.status.is_empty(), "the pill needs a status line");

    // The scoped twin resolves the store and probes the same target.
    let scoped = ok(
        "test_sync_connection_scoped",
        test_sync_connection_scoped(t.clone(), app.state()).await,
    );
    assert!(!scoped.ok, "{scoped:?}");
    assert!(!scoped.status.is_empty());
}

#[tokio::test]
async fn the_scoped_probe_enforces_sync_manage_before_any_egress() {
    let (state, _temp_dir) = sync_state();
    let app = mock_app(state);

    let denied = test_sync_connection_scoped(VIEWER_TOKEN.to_string(), app.state()).await;
    assert!(
        matches!(denied, Err(AppError::PermissionDenied(_))),
        "a reports:view session may not probe the sync target, got {denied:?}"
    );

    let ghost = test_sync_connection_scoped("ghost-token".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}
