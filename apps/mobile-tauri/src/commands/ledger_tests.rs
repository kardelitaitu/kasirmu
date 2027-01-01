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

#[tokio::test]
async fn ledger_write_and_statement_doors_reject_an_unknown_session() {
    use tauri::Manager as _;
    let app = tauri::test::mock_builder()
        .manage(crate::state::AppState::for_test())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let state: tauri::State<'_, crate::state::AppState> = app.state();
    assert!(matches!(
        seed_ledger_chart_scoped("ghost".into(), state.clone()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        upsert_ledger_mapping_scoped(
            UpsertLedgerMappingArgs {
                purpose: "revenue".into(),
                method: None,
                account_id: "4000".into()
            },
            "ghost".into(),
            state.clone()
        )
        .await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        set_ledger_mapping_active_scoped(
            SetLedgerMappingActiveArgs {
                purpose: "revenue".into(),
                method: None,
                active: true
            },
            "ghost".into(),
            state.clone()
        )
        .await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        get_ledger_income_statement_scoped(
            "2026-01-01".into(),
            "2026-01-31".into(),
            "ghost".into(),
            state.clone()
        )
        .await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        get_ledger_balance_sheet_scoped("2026-01-31".into(), "ghost".into(), state.clone()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        list_ledger_journals_scoped(
            ListLedgerJournalsArgs {
                limit: Some(10),
                offset: Some(0)
            },
            "ghost".into(),
            state.clone()
        )
        .await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        get_ledger_journal_scoped("missing".into(), "ghost".into(), state.clone()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        list_ledger_periods_scoped("ghost".into(), state.clone()).await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        reverse_ledger_journal_scoped(
            ReverseLedgerJournalArgs {
                journal_id: "missing".into(),
                reason: None
            },
            "ghost".into(),
            state.clone()
        )
        .await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        close_ledger_period_scoped(
            CloseLedgerPeriodArgs {
                starts_on: "2026-01-01".into(),
                ends_on: "2026-01-31".into()
            },
            "ghost".into(),
            state.clone()
        )
        .await,
        Err(crate::error::AppError::InvalidSession)
    ));
    assert!(matches!(
        reopen_ledger_period_scoped(
            ReopenLedgerPeriodArgs {
                starts_on: "2026-01-01".into()
            },
            "ghost".into(),
            state
        )
        .await,
        Err(crate::error::AppError::InvalidSession)
    ));
}
