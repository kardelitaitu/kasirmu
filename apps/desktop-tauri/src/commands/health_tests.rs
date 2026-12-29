use super::*;

#[tokio::test]
async fn ping_returns_pong() {
    assert_eq!(ping().await.unwrap(), "pong");
}

#[tokio::test]
async fn version_has_populated_fields() {
    let v = version().await.unwrap();
    assert!(!v.name.is_empty());
    assert!(!v.version.is_empty());
    assert!(!v.target.is_empty());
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
    assert_eq!(v.version, env!("CARGO_PKG_VERSION"));
    assert!(!v.name.is_empty());
    assert!(!v.target.is_empty());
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
