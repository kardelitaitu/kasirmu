use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::settings::Settings;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Manager as _;

/// One-shot loopback charge server: answers a canned `qr_issued` body and
/// records whether anything connected at all.
fn charge_server() -> (String, Arc<AtomicBool>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let hit = Arc::new(AtomicBool::new(false));
    let hit_thread = hit.clone();
    std::thread::spawn(move || {
        if let Ok((mut socket, _)) = listener.accept() {
            hit_thread.store(true, Ordering::SeqCst);
            let mut buf = [0_u8; 8192];
            let _ = socket.read(&mut buf);
            let body = r#"{"order_id":"QRIS-MOBILE-1","qr_string":"000201","status":"qr_issued","amount_minor":9999,"currency":"IDR","sale_id":"sale-1","expires_in_secs":300}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes());
        }
    });
    (url, hit)
}

fn qris_auto_state(server_url: Option<&str>) -> (AppState, tempfile::TempDir) {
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
    let dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let conn = state.db_manager.open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at)
             VALUES ('sale-1', 15000, 'IDR', 1, 'completed', 'user-owner', '2026-07-31T00:00:00Z');",
        )
        .unwrap();
        if let Some(url) = server_url {
            Settings::set_sync_server_url(&db, url).unwrap();
            Settings::set_sync_api_key(&db, "test-sync-key").unwrap();
            Settings::set_sync_enabled(&db, true).unwrap();
        }
    }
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
    (state, dir)
}

fn charge_args(amount_minor: i64) -> QrisAutoChargeArgs {
    QrisAutoChargeArgs {
        sale_id: "sale-1".into(),
        amount_minor,
        idempotency_key: Some("idem-mobile-1".into()),
    }
}

#[tokio::test]
async fn charge_amount_must_match_the_sale_total_before_any_network_call() {
    let (url, hit) = charge_server();
    let (state, _dir) = qris_auto_state(Some(&url));
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    // The sale totals 15000; a stale or recomputed UI figure of 9999 must
    // never raise a real dynamic QR the customer then pays.
    let result =
        qris_auto_charge_scoped("owner-token".into(), charge_args(9_999), app.state()).await;
    assert!(
        matches!(result, Err(AppError::Invalid(_))),
        "mismatched amount must refuse, got {result:?}"
    );
    assert!(
        !hit.load(Ordering::SeqCst),
        "refusal must happen before the charge leaves the device"
    );
}

#[tokio::test]
async fn charge_with_the_sale_total_issues_the_qr() {
    let (url, hit) = charge_server();
    let (state, _dir) = qris_auto_state(Some(&url));
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    // The canned body echoes 9999; only issuance is pinned here, the amount
    // binding is the sibling test's job.
    let dto = qris_auto_charge_scoped("owner-token".into(), charge_args(15_000), app.state())
        .await
        .unwrap();
    assert_eq!(dto.order_id, "QRIS-MOBILE-1");
    assert_eq!(dto.status, "qr_issued");
    assert!(hit.load(Ordering::SeqCst));
}

#[tokio::test]
async fn qris_auto_doors_refuse_missing_session_grant_and_config() {
    let (state, _dir) = qris_auto_state(None);
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    assert!(matches!(
        qris_auto_charge_scoped("no-such-token".into(), charge_args(15_000), app.state()).await,
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        qris_auto_charge_scoped("lite-token".into(), charge_args(15_000), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        qris_auto_charge_scoped("owner-token".into(), charge_args(15_000), app.state()).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        qris_auto_status_scoped(
            "owner-token".into(),
            QrisAutoStatusArgs {
                order_id: "QRIS-MOBILE-1".into()
            },
            app.state()
        )
        .await,
        Err(AppError::Invalid(_))
    ));
}
