use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use tauri::Manager as _;

fn listener_state() -> AppState {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
             VALUES ('role-lite', 'Lite', 'No sales grant', '[]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    for (token, user, role) in [
        ("owner-token", "user-owner", "role-owner"),
        ("lite-token", "user-lite", "role-lite"),
    ] {
        state.session_store.write().unwrap().insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                "store-a".into(),
                "ws-a-1".into(),
                "store-pos".into(),
                None,
                0,
            ),
        );
    }
    state
}

fn listener_app() -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(listener_state())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

#[tokio::test]
async fn listener_status_reports_the_platform_it_runs_on() {
    let app = listener_app();
    let status = get_qris_listener_status_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    // The tablet shell also builds for iOS and for host tests: claiming
    // Android with a live listener everywhere tells the operator payments
    // will auto-confirm when no listener exists on this platform.
    let is_android = cfg!(target_os = "android");
    assert_eq!(status.is_supported, is_android);
    assert_eq!(status.is_enabled, is_android);
    assert_eq!(status.is_connected, is_android);
    assert_eq!(
        status.platform,
        if is_android { "android" } else { "desktop" }
    );
}

#[tokio::test]
async fn listener_settings_door_accepts_a_sales_process_session() {
    let app = listener_app();
    open_qris_listener_settings_scoped("owner-token".into(), app.state())
        .await
        .expect("sales process holder may open listener settings");
}

#[tokio::test]
async fn listener_doors_refuse_missing_session_and_missing_grant() {
    let app = listener_app();
    assert!(matches!(
        get_qris_listener_status_scoped("no-such-token".into(), app.state()).await,
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        get_qris_listener_status_scoped("lite-token".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        open_qris_listener_settings_scoped("lite-token".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn simulate_parses_a_bank_push_and_refuses_without_grant() {
    let app = listener_app();
    let args = SimulateQrisNotificationArgs {
        package_name: None,
        title: None,
        text: "QRIS Masuk: Rp 75.000 dari BUDI 15/09 10:00:00".into(),
        timestamp_ms: Some(1_726_400_000_000),
    };
    let dto = simulate_qris_notification_scoped("owner-token".into(), args, app.state())
        .await
        .unwrap()
        .expect("default-package BCA notification must parse");
    assert_eq!(dto.amount_minor, 75_000);
    assert_eq!(dto.package_name, "com.bca");

    let args = SimulateQrisNotificationArgs {
        package_name: Some("com.example.spoof".into()),
        title: None,
        text: "QRIS Masuk: Rp 75.000 dari BUDI 15/09 10:00:00".into(),
        timestamp_ms: Some(1_726_400_000_000),
    };
    assert!(
        simulate_qris_notification_scoped("owner-token".into(), args, app.state())
            .await
            .unwrap()
            .is_none(),
        "an untrusted package must not mint a payment event"
    );

    let args = SimulateQrisNotificationArgs {
        package_name: None,
        title: None,
        text: "QRIS Masuk: Rp 75.000 dari BUDI 15/09 10:00:00".into(),
        timestamp_ms: Some(1_726_400_000_000),
    };
    assert!(matches!(
        simulate_qris_notification_scoped("lite-token".into(), args, app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
}
