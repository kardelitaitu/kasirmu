use super::*;

#[tokio::test]
async fn ledger_read_doors_reject_an_unknown_session_before_store_access() {
    use tauri::Manager as _;

    let app = tauri::test::mock_builder()
        .manage(crate::state::AppState::for_test())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    assert!(matches!(
        list_ledger_accounts_scoped("ghost".into(), app.state()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        list_ledger_mappings_scoped("ghost".into(), app.state()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        get_ledger_trial_balance_scoped("ghost".into(), app.state()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        list_ledger_periods_scoped("ghost".into(), app.state()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
}
