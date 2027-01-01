use super::*;

#[tokio::test]
async fn product_image_doors_reject_an_unknown_session_before_media_access() {
    use tauri::Manager as _;
    let app = tauri::test::mock_builder()
        .manage(crate::state::AppState::for_test())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let set_result = products_set_image_scoped(
        "ghost".into(),
        "product-1".into(),
        1,
        "/missing.png".into(),
        app.state(),
    )
    .await;
    assert!(
        matches!(set_result, Err(crate::error::AppError::Internal(_))),
        "{set_result:?}"
    );
    assert!(matches!(
        products_clear_image_scoped("ghost".into(), "product-1".into(), 1, app.state()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        products_list_images_scoped("ghost".into(), "product-1".into(), app.state()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
}
