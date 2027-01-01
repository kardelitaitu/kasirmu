use super::*;

#[tokio::test]
async fn ping_returns_pong() {
    assert_eq!(ping().await.unwrap(), "pong");
}

#[tokio::test]
async fn version_has_populated_fields() {
    let v = version().await.unwrap();
    assert_ne!(v.name, "");
    assert_ne!(v.version, "");
    assert_ne!(v.target, "");
}

// ── VersionInfo struct tests ─────────────────────────────────────

#[test]
fn version_info_debug() {
    let v = VersionInfo {
        name: "test-app",
        version: "1.0.0",
        rust_version: "1.80",
        target: "x86_64-linux",
    };
    let debug = format!("{v:?}");
    assert!(debug.contains("test-app"));
    assert!(debug.contains("1.0.0"));
    assert!(debug.contains("x86_64-linux"));
}

#[test]
fn version_info_serde_json() {
    let v = VersionInfo {
        name: "test-app",
        version: "1.0.0",
        rust_version: "1.80",
        target: "x86_64-linux",
    };
    let json = serde_json::to_value(&v).unwrap();
    assert_eq!(json["name"], "test-app");
    assert_eq!(json["version"], "1.0.0");
    assert_eq!(json["target"], "x86_64-linux");
}

#[test]
fn version_info_field_access() {
    let v = VersionInfo {
        name: "kasirmu-mobile",
        version: "0.0.28",
        rust_version: "1.80",
        target: "aarch64-android",
    };
    assert_eq!(v.name, "kasirmu-mobile");
    assert_eq!(v.version, "0.0.28");
    assert_eq!(v.rust_version, "1.80");
    assert_eq!(v.target, "aarch64-android");
}
// ── Build fingerprint (ADR #57 §2.1) ─────────────────────────────

/// Off Android the read must answer `None`, not an error: the server classifies
/// an absent fingerprint as `unknown` (§2.2), which is never a mismatch, so a
/// platform with no APK must not look like a broken client.
#[cfg(not(target_os = "android"))]
#[tokio::test]
async fn build_fingerprint_is_absent_off_android() {
    assert_eq!(
        get_build_fingerprint().await.unwrap(),
        None,
        "a desktop/host build has no APK signing certificate"
    );
}

/// The command must never panic, on any platform. Its `spawn_blocking` join is
/// the only failure mode it can surface, and a panic there would take down the
/// diagnostic surface rather than report absence.
#[tokio::test]
async fn build_fingerprint_never_panics() {
    let _ = get_build_fingerprint().await;
}

// ── Persistent Device Identity & Adoption (todo-android-device-identity) ───────

#[test]
fn resolve_persistent_device_id_fresh_install_generates_stable_id() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();

    // 1. Fresh install on Android generates a unique persistent ID
    let first = resolve_persistent_device_id(&conn, true).unwrap();
    assert!(
        first.starts_with("android-"),
        "device id must start with android- prefix: {first}"
    );
    assert_ne!(
        first, "unknown-device",
        "fresh install must NOT use unknown-device"
    );

    // 2. Saved into settings
    let saved = kasirmu_core::Settings::get(&conn, "device.terminal_id").unwrap();
    assert_eq!(saved.as_deref(), Some(first.as_str()));

    // 3. Second boot / call returns the exact same identifier
    let second = resolve_persistent_device_id(&conn, true).unwrap();
    assert_eq!(second, first, "device ID must be stable across boots");
}

#[test]
fn resolve_persistent_device_id_adopts_existing_unknown_device_row() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();

    // Simulate an already-installed tablet that provisioned as 'unknown-device'
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('loc-1', 'Main');
         INSERT INTO roles (id, name) VALUES ('owner', 'Owner');
         INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('user-1', 'owner', 'x', 'Owner', 'owner');
         INSERT INTO provisioning (terminal_id, location_id, owner_user_id, mode, home_region)
         VALUES ('unknown-device', 'loc-1', 'user-1', 'local', 'global');"
    ).unwrap();

    // On update, resolving device ID must adopt the single existing row
    let resolved = resolve_persistent_device_id(&conn, true).unwrap();
    assert_eq!(
        resolved, "unknown-device",
        "must adopt existing unknown-device row to avoid re-onboarding"
    );

    // Setting is persisted
    let saved = kasirmu_core::Settings::get(&conn, "device.terminal_id").unwrap();
    assert_eq!(saved.as_deref(), Some("unknown-device"));

    // Second call is stable
    let again = resolve_persistent_device_id(&conn, true).unwrap();
    assert_eq!(again, "unknown-device");
}

#[test]
fn resolve_persistent_device_id_respects_existing_setting() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();

    kasirmu_core::Settings::set(&conn, "device.terminal_id", "preconfigured-tablet-01").unwrap();

    let resolved = resolve_persistent_device_id(&conn, true).unwrap();
    assert_eq!(resolved, "preconfigured-tablet-01");
}

#[tokio::test]
async fn get_device_id_command_returns_and_caches_a_persistent_id() {
    let conn = kasirmu_core::migrations::fresh_db();
    let state = crate::state::AppState::for_test_with_conn(conn);
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let first = get_device_id(app.state()).await.unwrap();
    assert!(
        !first.is_empty(),
        "the command must return a usable device identity"
    );
    let second = get_device_id(app.state()).await.unwrap();
    assert_eq!(second, first, "the command must reuse its cached identity");
}

#[tokio::test]
async fn resolve_device_id_caches_in_app_state() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let state = crate::state::AppState::for_test_with_conn(conn);

    assert!(state.terminal_id.lock().await.is_none());

    let resolved = resolve_device_id(&state).await.unwrap();
    assert_ne!(resolved, "");

    let cached = state.terminal_id.lock().await.clone();
    assert_eq!(cached.as_deref(), Some(resolved.as_str()));
}

#[tokio::test]
async fn resolve_device_id_repairs_a_padded_cached_identity() {
    // Every other cache consumer (table leases, LAN dial, stock stamps)
    // normalises the cached terminal identity; the health door returned
    // it verbatim, so get_device_id could name a padded terminal the
    // lease tracker refuses and the next boot reads back trimmed --
    // one tablet, two bindings. The trimmed spelling is returned and
    // written back so raw cache readers agree.
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    let state = crate::state::AppState::for_test_with_conn(conn);
    *state.terminal_id.lock().await = Some("  tablet-01  ".to_string());

    assert_eq!(resolve_device_id(&state).await.unwrap(), "tablet-01");
    assert_eq!(
        state.terminal_id.lock().await.as_deref(),
        Some("tablet-01"),
        "the cache itself must be repaired, not just the answer"
    );
}

#[tokio::test]
async fn resolve_device_id_never_returns_a_blank_or_garbled_cached_identity() {
    // Boot seeding trims but keeps internal control characters, and a
    // blank cache read as a hit: either spelling returned verbatim is
    // an identity every such tablet shares or the lease tracker
    // refuses, and the strict persistent resolve (which repairs or
    // mints) never ran. A cache that names no terminal must fall
    // through to that resolve and be overwritten by its answer.
    for garbled in ["", "   ", "tablet\u{1}-01"] {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
        let state = crate::state::AppState::for_test_with_conn(conn);
        *state.terminal_id.lock().await = Some(garbled.to_string());

        let resolved = resolve_device_id(&state).await.unwrap();
        assert!(
            !resolved.trim().is_empty() && !resolved.chars().any(char::is_control),
            "cached {garbled:?} must not be returned as the device id: {resolved:?}"
        );
        assert_eq!(
            state.terminal_id.lock().await.as_deref(),
            Some(resolved.as_str()),
            "the garbled cache must be overwritten by the resolved identity"
        );
    }
}

#[test]
fn memory_pressure_level_is_clamped_to_the_android_maximum() {
    // Gate-debt batch 2: the door is unauthenticated (OS trim event via
    // the renderer, possibly pre-session), so an unclamped 255 must not
    // gate background sync beyond a real trim event. Android's highest
    // trim level is TRIM_MEMORY_COMPLETE (80).
    assert_eq!(clamped_memory_pressure(0), 0);
    assert_eq!(clamped_memory_pressure(15), 15);
    assert_eq!(clamped_memory_pressure(80), 80);
    assert_eq!(clamped_memory_pressure(255), 80);
}

#[tokio::test]
async fn notify_memory_pressure_command_updates_state_and_clamps() {
    let state = crate::state::AppState::for_test();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    notify_memory_pressure(255, app.state()).await.unwrap();
    assert_eq!(
        app.state::<crate::state::AppState>()
            .sync_daemon
            .memory_pressure_gate()
            .effective_level(),
        80
    );
}

#[tokio::test]
async fn get_storage_health_command_reports_the_database_volume() {
    let temp = tempfile::tempdir().unwrap();
    let mut state = crate::state::AppState::for_test();
    state.db_path = temp.path().join("kasir.db");
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = get_storage_health(app.state()).await.unwrap();
    assert!(result.total_bytes > 0);
    assert!(result.available_bytes <= result.total_bytes);
    assert_eq!(result.threshold_bytes, 500 * 1024 * 1024);
}

#[tokio::test]
async fn get_local_ip_command_returns_a_nonempty_address() {
    let address = get_local_ip().await.unwrap();
    assert!(!address.trim().is_empty());
    assert!(
        address.parse::<std::net::IpAddr>().is_ok(),
        "invalid IP: {address}"
    );
}

#[tokio::test]
async fn notify_memory_pressure_updates_state() {
    // The door reports onto the sync daemon's shared gate — the one
    // signal the run loop reads. Below the threshold (40) sync keeps
    // draining; at/above it ticks skip until the level decays.
    let state = crate::state::AppState::for_test();
    let gate = state.sync_daemon.memory_pressure_gate();
    assert_eq!(gate.effective_level(), 0);
    assert!(!gate.is_pressured());

    state.sync_daemon.report_memory_pressure(15);
    assert_eq!(gate.effective_level(), 15);
    assert!(!gate.is_pressured(), "RUNNING_CRITICAL must not gate sync");

    state.sync_daemon.report_memory_pressure(40);
    assert!(gate.is_pressured(), "BACKGROUND must gate sync");
}

// ── version_scoped (ADR #7) ──────────────────────────────────────
//
// MEASURED 2026-10-07: the tablet's settings fan-out calls
// `version_scoped`, which the mobile shell had never registered —
// "Command version_scoped not found" on every cold start. The UI falls back
// to unscoped `version` (ADR #7), so the bug was silent; the recorder is
// what surfaced it. The command must exist and resolve a session.

fn scoped_state_with_session(token: &str) -> tauri::App<tauri::test::MockRuntime> {
    use kasirmu_core::session::SessionContext;
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let state = crate::state::AppState::for_test_with_conn(conn);
    state.session_store.write().unwrap().insert(
        token.to_string(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "default-restaurant-pos".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

#[tokio::test]
async fn version_scoped_reports_the_version_for_a_live_session() {
    let app = scoped_state_with_session("live-token");
    let v = version_scoped("live-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(v.version, env!("CARGO_PKG_VERSION"));
    assert_ne!(v.name, "");
    assert_ne!(v.target, "");
}

#[tokio::test]
async fn version_scoped_rejects_an_unknown_session() {
    // Fail closed: no session, no version — the same gate the bridge twin runs.
    let app = scoped_state_with_session("live-token");
    assert!(
        version_scoped("ghost-token".into(), app.state())
            .await
            .is_err()
    );
}

/// A settings read that FAILS is not the same fact as a missing setting.
///
/// The old body read `Settings::get(...)` with `if let Ok(Some(..))`, so a
/// database fault (missing table, locked DB) fell through to provisioning
/// adoption and returned a device id anyway — and if provisioning was also
/// unreadable (`.unwrap_or_default()`) it minted a fresh random UUID. Either
/// way the tablet reported an identity it never stored, and the next call
/// could report a different one.
#[test]
fn resolve_persistent_device_id_fails_when_the_settings_read_fails() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn.execute("DROP TABLE settings", []).unwrap();

    let resolved = resolve_persistent_device_id(&conn, true);
    assert!(
        resolved.is_err(),
        "an unreadable settings table must fail the resolve, not mint a fresh id: {resolved:?}"
    );
}

/// If the resolved id cannot be persisted, the call must report failure.
/// Otherwise the tablet gets an id that disappears on the next launch, so the
/// terminal binding changes between boots.
#[test]
fn resolve_persistent_device_id_fails_when_it_cannot_persist_the_id() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_terminal_id_write
         BEFORE INSERT ON settings
         BEGIN
             SELECT RAISE(ABORT, 'disk full');
         END;",
    )
    .unwrap();

    let resolved = resolve_persistent_device_id(&conn, true);
    assert!(
        resolved.is_err(),
        "a device id that could not be stored must not be returned as stable: {resolved:?}"
    );
}

/// The provisioning read was `.unwrap_or_default()`, so a failed query looked
/// like "no provisioning rows" and minted a new random UUID that then became
/// the terminal's identity.
#[test]
fn resolve_persistent_device_id_fails_when_the_provisioning_read_fails() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn.execute("DROP TABLE provisioning", []).unwrap();

    let resolved = resolve_persistent_device_id(&conn, true);
    assert!(
        resolved.is_err(),
        "an unreadable provisioning table must not be read as zero rows: {resolved:?}"
    );
}

// ── Root-writer identity normalization ───────────────────────────
// `resolve_persistent_device_id` is where the persistent identity is
// minted/adopted and written to `device.terminal_id`. Boot seeding and
// the LAN consumer already trim and read blank as unpaired, so a
// padded/blank/control-char value returned or persisted verbatim here
// flips identity between consumers — or, blank, is an identity every
// such tablet shares.

fn conn_with_provisioning_row(terminal_id: &str) -> rusqlite::Connection {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('loc-1', 'Main');
         INSERT INTO roles (id, name) VALUES ('owner', 'Owner');
         INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('user-1', 'owner', 'x', 'Owner', 'owner');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO provisioning (terminal_id, location_id, owner_user_id, mode, home_region)
         VALUES (?1, 'loc-1', 'user-1', 'local', 'global')",
        [terminal_id],
    )
    .unwrap();
    conn
}

#[test]
fn resolve_persistent_device_id_trims_and_repairs_a_padded_setting() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "  preconfigured-tablet-01\n")
        .unwrap();

    let resolved = resolve_persistent_device_id(&conn, true).unwrap();
    assert_eq!(
        resolved, "preconfigured-tablet-01",
        "a padded stored identity must resolve to the trimmed id every other consumer reads"
    );
    let saved = kasirmu_core::Settings::get(&conn, "device.terminal_id").unwrap();
    assert_eq!(
        saved.as_deref(),
        Some("preconfigured-tablet-01"),
        "the repair must be persisted, not just returned once"
    );
}

#[test]
fn resolve_persistent_device_id_rejects_a_control_char_setting() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "tablet\u{1}-01").unwrap();

    let resolved = resolve_persistent_device_id(&conn, true).unwrap();
    assert!(
        resolved.starts_with("android-") && !resolved.chars().any(char::is_control),
        "a control-char identity is not an identity; a fresh one must be minted: {resolved:?}"
    );
    let saved = kasirmu_core::Settings::get(&conn, "device.terminal_id").unwrap();
    assert_eq!(saved.as_deref(), Some(resolved.as_str()));
}

#[test]
fn resolve_persistent_device_id_adopts_a_padded_provisioning_row_trimmed() {
    let conn = conn_with_provisioning_row("  unknown-device  ");

    let resolved = resolve_persistent_device_id(&conn, true).unwrap();
    assert_eq!(
        resolved, "unknown-device",
        "adoption must not strand the tablet on the padded spelling"
    );
    let saved = kasirmu_core::Settings::get(&conn, "device.terminal_id").unwrap();
    assert_eq!(saved.as_deref(), Some("unknown-device"));
}

#[test]
fn resolve_persistent_device_id_never_adopts_a_blank_or_control_char_row() {
    for row in ["", "   ", "tablet\u{1}-01"] {
        let conn = conn_with_provisioning_row(row);

        let resolved = resolve_persistent_device_id(&conn, true).unwrap();
        assert!(
            resolved.starts_with("android-") && !resolved.chars().any(char::is_control),
            "row {row:?} must not become a shared/garbled device identity: {resolved:?}"
        );
        let saved = kasirmu_core::Settings::get(&conn, "device.terminal_id").unwrap();
        assert_eq!(saved.as_deref(), Some(resolved.as_str()));
    }
}

// ── Device-id resolution order ───────────────────────────────────
// The three arms below decide which identity a tablet binds to when
// more than one source could answer. Each is a place where picking
// the wrong source silently rebinds the terminal: a blank env value
// shadowing the real hostname, an arbitrary pick between two
// provisioned rows, or a blank stored setting minting over the
// provisioned identity.

/// Restore the two env vars `resolve_persistent_device_id` reads on
/// non-Android builds, whatever the test set them to. nextest runs
/// each test in its own process, but the restore keeps plain
/// `cargo test` honest too.
struct DeviceIdEnvGuard {
    computername: Option<String>,
    hostname: Option<String>,
}

impl DeviceIdEnvGuard {
    fn set(computername: Option<&str>, hostname: Option<&str>) -> Self {
        let guard = Self {
            computername: std::env::var(COMPUTERNAME_ENV).ok(),
            hostname: std::env::var(HOSTNAME_ENV).ok(),
        };
        // SAFETY: same pattern as desktop_link_tests — nextest process
        // isolation, and no other test reads these two vars.
        unsafe {
            match computername {
                Some(v) => std::env::set_var(COMPUTERNAME_ENV, v),
                None => std::env::remove_var(COMPUTERNAME_ENV),
            }
            match hostname {
                Some(v) => std::env::set_var(HOSTNAME_ENV, v),
                None => std::env::remove_var(HOSTNAME_ENV),
            }
        }
        guard
    }
}

impl Drop for DeviceIdEnvGuard {
    fn drop(&mut self) {
        // SAFETY: see `set`.
        unsafe {
            match &self.computername {
                Some(v) => std::env::set_var(COMPUTERNAME_ENV, v),
                None => std::env::remove_var(COMPUTERNAME_ENV),
            }
            match &self.hostname {
                Some(v) => std::env::set_var(HOSTNAME_ENV, v),
                None => std::env::remove_var(HOSTNAME_ENV),
            }
        }
    }
}

#[test]
fn resolve_persistent_device_id_blank_computername_does_not_shadow_hostname() {
    // A blank COMPUTERNAME is not an identity: classifying only the
    // first present env value would fall through to minting a fresh
    // random id while HOSTNAME names the bound terminal. The padded
    // HOSTNAME must also resolve trimmed, like every other source.
    let _env = DeviceIdEnvGuard::set(Some("   "), Some("  tablet-host-01  "));
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "stored-tablet-99").unwrap();

    let resolved = resolve_persistent_device_id(&conn, false).unwrap();
    assert_eq!(
        resolved, "tablet-host-01",
        "blank COMPUTERNAME must not shadow HOSTNAME on a non-Android build"
    );
    let saved = kasirmu_core::Settings::get(&conn, "device.terminal_id").unwrap();
    assert_eq!(
        saved.as_deref(),
        Some("stored-tablet-99"),
        "the env arm answers without rewriting the stored identity"
    );
}

#[test]
fn resolve_persistent_device_id_never_picks_between_multiple_provisioning_rows() {
    // Two provisioned rows are ambiguous: adopting whichever the
    // query returns first would bind this tablet to another
    // terminal's identity. Like zero rows, it must mint fresh and
    // persist that, so the next resolve is stable.
    let conn = conn_with_provisioning_row("tablet-alpha");
    conn.execute(
        "INSERT INTO provisioning (terminal_id, location_id, owner_user_id, mode, home_region)
         VALUES ('tablet-beta', 'loc-1', 'user-1', 'local', 'global')",
        [],
    )
    .unwrap();

    let resolved = resolve_persistent_device_id(&conn, true).unwrap();
    assert!(
        resolved.starts_with("android-"),
        "ambiguous provisioning must mint, not pick a row: {resolved:?}"
    );
    assert_ne!(resolved, "tablet-alpha");
    assert_ne!(resolved, "tablet-beta");
    let saved = kasirmu_core::Settings::get(&conn, "device.terminal_id").unwrap();
    assert_eq!(saved.as_deref(), Some(resolved.as_str()));
    assert_eq!(
        resolve_persistent_device_id(&conn, true).unwrap(),
        resolved,
        "the minted id must be the stable identity from then on"
    );
}

#[test]
fn resolve_persistent_device_id_blank_setting_adopts_the_provisioned_row() {
    // A blank stored setting reads as absent, so resolution falls
    // through to provisioning adoption — it must neither return the
    // blank (a shared identity) nor mint over the provisioned row
    // (which would strand the existing binding).
    let conn = conn_with_provisioning_row("unknown-device");
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "   ").unwrap();

    let resolved = resolve_persistent_device_id(&conn, true).unwrap();
    assert_eq!(
        resolved, "unknown-device",
        "blank setting must fall through to the single provisioned row"
    );
    let saved = kasirmu_core::Settings::get(&conn, "device.terminal_id").unwrap();
    assert_eq!(
        saved.as_deref(),
        Some("unknown-device"),
        "adoption must repair the blank stored value"
    );
}

#[tokio::test]
async fn resolve_device_id_does_not_clobber_a_fresher_cached_identity() {
    // The cache has another writer: enabling MultiTerminal auto-registers
    // this device and stamps `terminal_id` with the terminal row id
    // (bridge features). A resolve that read an empty cache and then
    // waits on the db lock must not overwrite that fresher binding with
    // its own persistent answer when it finally runs -- consumers that
    // already read the cache would keep naming one terminal while
    // get_device_id names another. The fresher cached identity wins,
    // trimmed like every other cache read.
    use std::future::Future as _;

    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    kasirmu_core::Settings::set(&conn, "device.terminal_id", "stored-tablet-01").unwrap();
    let state = crate::state::AppState::for_test_with_conn(conn);
    assert!(state.terminal_id.lock().await.is_none());

    // Hold the db lock so the resolve parks after its cache miss,
    // exactly where the race window opens.
    let db_guard = state.db.lock().await;
    let mut resolve = std::pin::pin!(resolve_device_id(&state));
    let first_poll =
        std::future::poll_fn(|cx| std::task::Poll::Ready(resolve.as_mut().poll(cx))).await;
    assert!(
        first_poll.is_pending(),
        "the resolve must park on the held db lock for this race to be exercised"
    );

    // The fresher writer lands while the resolve is parked.
    *state.terminal_id.lock().await = Some("  fresh-terminal-02  ".to_string());
    drop(db_guard); // skipcq: RS-E1011 -- MutexGuard, not Copy; release so parked resolve proceeds

    assert_eq!(
        resolve.await.unwrap(),
        "fresh-terminal-02",
        "a fresher cached identity must win over the parked resolve"
    );
    assert_eq!(
        state.terminal_id.lock().await.as_deref(),
        Some("fresh-terminal-02"),
        "the fresher binding must not be clobbered, and its padded spelling repaired"
    );
}
