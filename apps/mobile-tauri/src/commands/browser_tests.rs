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
