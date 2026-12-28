//! Command-level tests for the license doors.
//!
//! The bodies live in kasirmu_bridge::license and carry their own suite; what
//! only this shell can prove is the DOOR: that the session is resolved before the
//! settings gate, that the local identity reads answer without any network, and
//! that the health probe reports an unreachable server as a status rather than an
//! error.

use super::*;

use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-license-owner";
const VIEWER: &str = "tok-license-viewer";
const STORE: &str = "store-a";

fn license_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                ('role-license-viewer', 'License Viewer', '[\"reports:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-license-owner', 'license-owner', 'hash', 'Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-license-viewer', 'license-viewer', 'hash', 'Viewer', 'role-license-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let conn = state.db_manager.open_store(STORE).unwrap();
        let db = conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        kasirmu_core::Store::new(&db).seed_default_roles().unwrap();
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (OWNER, "user-license-owner", "role-owner"),
            (VIEWER, "user-license-viewer", "role-license-viewer"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "term-license".to_string(),
                    STORE.to_string(),
                    "inst-license".to_string(),
                    "store-pos".to_string(),
                    None,
                    0,
                ),
            );
        }
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

fn license_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} failed: {error:?}"),
    }
}

#[tokio::test]
async fn the_local_identity_doors_answer_without_a_network() {
    let (app, _dir) = license_state();
    let state = app.state::<AppState>();

    let machine_id = license_ok("get_machine_id", get_machine_id(state.clone()).await);
    assert!(!machine_id.is_empty());
    // Persisted, not minted per call: the second read answers the same id.
    let again = license_ok("get_machine_id again", get_machine_id(state.clone()).await);
    assert_eq!(machine_id, again);

    let fingerprint = license_ok(
        "get_hardware_fingerprint",
        get_hardware_fingerprint(state.clone()).await,
    );
    assert!(fingerprint.starts_with("hw_"), "{fingerprint}");
    assert_eq!(fingerprint.len(), 3 + 64, "{fingerprint}");
    assert!(
        fingerprint[3..].chars().all(|c| c.is_ascii_hexdigit()),
        "{fingerprint}"
    );

    let status = license_ok(
        "get_license_status",
        get_license_status(state.clone()).await,
    );
    // The fixture seeds a provisioned baseline, so the local verdict is active;
    // the point is that the door answers from the db with no network at all.
    assert!(
        status.is_active,
        "the provisioned baseline is an active license"
    );
    assert!(status.tier.is_some(), "and it names its tier");
}

#[tokio::test]
async fn the_scoped_identity_doors_need_a_live_session() {
    let (app, _dir) = license_state();
    let state = app.state::<AppState>();
    let owner = OWNER.to_string();

    let unscoped = license_ok("get_machine_id", get_machine_id(state.clone()).await);
    let scoped = license_ok(
        "get_machine_id_scoped",
        get_machine_id_scoped(owner.clone(), state.clone()).await,
    );
    assert_eq!(
        scoped, unscoped,
        "the scoped door answers the same device id"
    );
    let fingerprint = license_ok(
        "get_hardware_fingerprint_scoped",
        get_hardware_fingerprint_scoped(owner.clone(), state.clone()).await,
    );
    assert!(fingerprint.starts_with("hw_"));

    let unknown = get_machine_id_scoped("tok-not-a-session".into(), state.clone()).await;
    assert!(
        matches!(unknown, Err(AppError::InvalidSession)),
        "an unknown token refuses before any read: {unknown:?}"
    );
    let unknown_fingerprint =
        get_hardware_fingerprint_scoped("tok-not-a-session".into(), state.clone()).await;
    assert!(matches!(unknown_fingerprint, Err(AppError::InvalidSession)));
}

#[tokio::test]
async fn the_settings_gated_doors_refuse_a_viewer_before_any_network_call() {
    let (app, _dir) = license_state();
    let state = app.state::<AppState>();
    let viewer = VIEWER.to_string();

    let refused = [
        renew_license_scoped(viewer.clone(), state.clone(), "NEW-KEY".into())
            .await
            .map(|_| ()),
        check_license_status_scoped(viewer.clone(), state.clone())
            .await
            .map(|_| ()),
        get_license_status_scoped(viewer.clone(), state.clone())
            .await
            .map(|_| ()),
        pause_subscription_scoped(viewer.clone(), state.clone(), 3u8)
            .await
            .map(|_| ()),
        resume_subscription_scoped(viewer.clone(), state.clone())
            .await
            .map(|_| ()),
    ];
    for (index, result) in refused.into_iter().enumerate() {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "settings-gated door {index} must refuse a reports:view viewer"
        );
    }
}

#[tokio::test]
async fn the_activation_door_refuses_a_phantom_device_before_the_server() {
    let (app, _dir) = license_state();
    let state = app.state::<AppState>();

    let blank_machine = activate_license(
        state.clone(),
        "KEY-1".into(),
        "owner@kasir.mu".into(),
        "   ".into(),
        "0800".into(),
        None,
        None,
        None,
    )
    .await;
    assert!(blank_machine.is_err(), "a blank machine id must refuse");

    let padded_fingerprint = activate_license(
        state.clone(),
        "KEY-1".into(),
        "owner@kasir.mu".into(),
        "machine-1".into(),
        "0800".into(),
        None,
        None,
        Some(" hw_deadbeef ".into()),
    )
    .await;
    assert!(
        padded_fingerprint.is_err(),
        "a padded hardware fingerprint must refuse before the server call"
    );
}
#[tokio::test]
async fn the_health_probe_reports_the_server_state_it_reached() {
    // OZ_LICENSE_SERVER_URL is the documented debug-build seam; the probe reads the
    // resolved origin, so a loopback server is enough to exercise the real door.
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buffer: Vec<u8> = Vec::new();
        let mut chunk = [0_u8; 2048];
        loop {
            let read = stream.read(&mut chunk).unwrap_or(0);
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if String::from_utf8_lossy(&buffer).contains("\r\n\r\n") {
                break;
            }
        }
        let body = r#"{"status":"ok","db_connected":true}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
        String::from_utf8_lossy(&buffer).to_string()
    });
    let origin = format!("http://127.0.0.1:{port}");
    // SAFETY: no other case in this file reads the origin, and the variable is
    // removed before the case returns.
    unsafe { std::env::set_var("OZ_LICENSE_SERVER_URL", &origin) };
    let ping = test_auth_connection().await;
    let request = server.join().expect("server thread");
    unsafe { std::env::remove_var("OZ_LICENSE_SERVER_URL") };

    let ping = ping.expect("the probe answers a status, never an error");
    assert!(ping.ok, "a healthy server reports ok: {ping:?}");
    assert!(ping.status.starts_with("Connected"), "{}", ping.status);
    assert!(ping.latency_ms.is_some());
    assert!(
        request.starts_with("GET /api/health"),
        "the unauthenticated health path: {request}"
    );
}
