use super::*;
// `app.state()` comes from Manager; the trait is only needed by these tests
// now that the production doors no longer take an AppHandle.
use tauri::Manager as _;

#[tokio::test]
async fn ping_returns_pong() {
    assert_eq!(ping().await.unwrap(), "pong");
}

#[tokio::test]
async fn version_has_populated_fields() {
    // Exact identity, not just non-empty: the compile-time constants are
    // resolved in this shell so the About dialog answers with the desktop
    // values, and a swapped or copy-pasted argument (name/version, or
    // rust_version/target, which no assertion read before) must fail here
    // rather than ship a dialog that misreports the build.
    let v = version().await.unwrap();
    assert_eq!(v.name, env!("CARGO_PKG_NAME"));
    assert_eq!(v.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(v.rust_version, env!("CARGO_PKG_RUST_VERSION"));
    assert_eq!(v.target, option_env!("TARGET").unwrap_or("unknown"));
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
    // The scoped door threads the same shell identity constants as the
    // unscoped one; pin every field in position, as in
    // version_has_populated_fields, so the two doors cannot drift apart.
    assert_eq!(v.name, env!("CARGO_PKG_NAME"));
    assert_eq!(v.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(v.rust_version, env!("CARGO_PKG_RUST_VERSION"));
    assert_eq!(v.target, option_env!("TARGET").unwrap_or("unknown"));
}

#[tokio::test]
async fn version_scoped_rejects_an_unknown_session() {
    // Fail closed: no session, no version — the same gate the bridge twin runs.
    let app = scoped_state_with_session("live-token");
    let refused = version_scoped("ghost-token".into(), app.state()).await;
    assert!(
        matches!(refused, Err(AppError::InvalidSession)),
        "an unknown session is an invalid-session refusal, not an internal \
         fault the caller would retry: {refused:?}"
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

// ── host-probe doors the tablet suite never drove ──────────────────

#[tokio::test]
async fn device_and_local_ip_probes_answer_with_non_empty_strings() {
    let device = get_device_id()
        .await
        .expect("the hostname probe must not fail");
    assert!(
        !device.trim().is_empty(),
        "a blank device id cannot bind a terminal"
    );

    let ip = get_local_ip()
        .await
        .expect("the local-ip probe must not fail");
    assert!(
        !ip.trim().is_empty(),
        "a blank local ip is a broken answer, not an error"
    );
}

#[tokio::test]
async fn storage_health_probes_the_state_db_directory() {
    let state = crate::state::AppState::for_test();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let health = get_storage_health(app.state())
        .await
        .expect("the storage probe must answer for the state db path");
    assert!(
        health.total_bytes > 0 || health.available_bytes > 0,
        "a storage answer with no capacity at all cannot be trusted: {health:?}"
    );
}

// ── the log-dir seam: both diagnostics doors, no AppHandle ────────

fn diagnostics_state(token: &str, log_dir: Option<std::path::PathBuf>) -> crate::state::AppState {
    use kasirmu_core::db::Store;
    use kasirmu_core::session::SessionContext;
    let conn = kasirmu_core::migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let mut state = crate::state::AppState::for_test_with_conn(conn);
    state.log_dir = log_dir;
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
    state
}

#[tokio::test]
async fn export_diagnostics_packs_the_archive_from_the_state_log_dir() {
    let dir = kasirmu_test_support::tempdir();
    let db_file = dir.path().join("kasir.db");
    std::fs::write(&db_file, b"sqlite").unwrap();
    let logs = dir.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("kasirmu-desktop.log"), "boot ok\n").unwrap();

    let mut state = diagnostics_state("diag-token", Some(logs));
    state.db_path = db_file;
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let out = dir.path().join("diag.zip");
    let result = export_diagnostics(
        "diag-token".into(),
        out.to_string_lossy().to_string(),
        app.state(),
    )
    .await
    .expect("the diagnostics archive must be writable from an injected log dir");

    assert_eq!(result.path, out.to_string_lossy());
    for required in [
        "system_info.json",
        "sync_diagnostics.json",
        "audit_summary.json",
    ] {
        assert!(
            result.files_included.iter().any(|f| f == required),
            "the archive must carry {required}: {:?}",
            result.files_included
        );
    }
    assert!(
        result.files_included.iter().any(|f| f.starts_with("logs/")),
        "an injected log dir must contribute its files: {:?}",
        result.files_included
    );
    assert!(
        result.size_bytes > 0 && out.is_file(),
        "the result must describe a real archive"
    );
    assert!(
        !out.to_string_lossy().is_empty(),
        "the path is echoed, not invented"
    );
    // A refusal must not leave the archive behind, so the same path refusing
    // means the door validated before it wrote: an unknown session writes none.
    let refused = export_diagnostics(
        "ghost-token".into(),
        dir.path().join("ghost.zip").to_string_lossy().to_string(),
        app.state(),
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::InvalidSession)),
        "an unknown session is refused before any file is created: {refused:?}"
    );
    assert!(!dir.path().join("ghost.zip").exists());
}

#[tokio::test]
async fn record_crash_report_appends_into_the_state_log_dir() {
    let dir = kasirmu_test_support::tempdir();
    let logs = dir.path().join("crash-logs");
    let state = diagnostics_state("crash-token", Some(logs.clone()));
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let mut crash = CrashReport {
        timestamp: "2026-12-29T23:00:00Z".into(),
        kind: "panic".into(),
        message: "renderer exploded".into(),
        stack: None,
        component_stack: None,
        location: None,
        app_version: None,
        shell: Some("desktop".into()),
    };
    record_crash_report(crash.clone(), app.state())
        .await
        .expect("a crash report with a log dir must append");
    crash.message = "second crash".into();
    record_crash_report(crash.clone(), app.state())
        .await
        .expect("the append path must accept a second entry");

    let log = logs.join("crash_telemetry.log");
    let body = std::fs::read_to_string(&log).expect("the crash log must exist");
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines.len(), 2, "each report is one line: {body}");
    assert!(body.contains("renderer exploded"));
    assert!(body.contains("second crash"));
    assert!(body.contains("\"kind\":\"panic\""));
    assert!(
        !body.contains("crash-token"),
        "the session token must never reach crash telemetry"
    );

    // No log dir: the door still answers Ok (the bridge logs to stderr) and
    // creates nothing — a headless launch must not fabricate a directory.
    let bare = crate::state::AppState::for_test();
    let bare_app = tauri::test::mock_builder()
        .manage(bare)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    record_crash_report(crash, bare_app.state())
        .await
        .expect("no log dir is a warn path, not a failure");
}
