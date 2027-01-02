use super::*;

#[tokio::test]
async fn open_product_images_rejects_an_unknown_session_before_opening_browser() {
    use tauri::Manager as _;
    let app = tauri::test::mock_builder()
        .manage(crate::state::AppState::for_test())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let result = open_product_images("ghost".into(), "SKU-1".into(), app.state()).await;
    assert!(matches!(
        result,
        Err(crate::error::AppError::InvalidSession)
    ));
}

#[tokio::test]
async fn open_product_images_reports_a_missing_sku_after_authentication() {
    use kasirmu_core::db::Store;
    use tauri::Manager as _;
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch("INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES ('browser-user', 'browser', 'hash', 'Browser', 'role-owner', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');").unwrap();
    let state = crate::state::AppState::for_test_with_conn(conn);
    state.session_store.write().unwrap().insert(
        "browser-token".into(),
        kasirmu_core::session::SessionContext::new(
            "browser-user".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let result =
        open_product_images("browser-token".into(), "MISSING-SKU".into(), app.state()).await;
    assert!(matches!(result, Err(crate::error::AppError::Core { .. })));
}

#[tokio::test]
async fn open_in_browser_refuses_a_non_https_url_before_native_opener() {
    let result = open_in_browser(None, "http://example.com").await;
    assert!(
        matches!(result, Err(crate::error::AppError::Internal(message)) if message.contains("plain https"))
    );
}

#[test]
fn urlencoding_encodes_query() {
    assert_eq!(urlencoding("Coca Cola"), "Coca+Cola");
    assert_eq!(urlencoding("Bakso 100%"), "Bakso+100%25");
}
