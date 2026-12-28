//! Round 12: drive the ten generated EDC shims through a mock app.
//!
//! The shim file itself is generated; every body is a one-line delegation to
//! kasirmu_bridge::edc. What had never run is the shell half - the session
//! resolve, the per-door grant, and the BridgeCtx handoff - plus the two
//! behaviours that only the shell exposes: the fail-closed path with no terminal
//! registered, and the scoped CRUD doors that keep the driver registry in step
//! with the edc_terminals table.

use super::*;

use std::sync::Arc;

use kasirmu_core::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_hal::drivers::mock::MockEdcTerminal;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const EDC_TOKEN: &str = "tok-edc-shim";
const EDC_VIEWER_TOKEN: &str = "tok-edc-viewer";
const MOCK_TERMINAL: &str = "mock-edc";

async fn edc_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-edc', 'edc', 'hash', 'Edc Operator', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO roles (id, name, permissions, created_at, updated_at)
         VALUES ('role-edc-viewer', 'Edc Viewer', '[\"reports:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-edc-viewer', 'edc-viewer', 'hash', 'Viewer', 'role-edc-viewer', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let mut state = crate::state::AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let store_db = state.db_manager.open_store("default").unwrap();
        let db = store_db.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (EDC_TOKEN, "user-edc", "role-owner"),
            (EDC_VIEWER_TOKEN, "user-edc-viewer", "role-edc-viewer"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "terminal-1".to_string(),
                    "default".to_string(),
                    "default-store-pos".to_string(),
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

fn edc_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} failed: {error:?}"),
    }
}

fn create_args() -> CreateEdcTerminalArgs {
    CreateEdcTerminalArgs {
        name: "Counter 1".into(),
        connection_type: "wireless".into(),
        transport: "tcp".into(),
        address: "127.0.0.1:9999".into(),
        vendor: Some("MockBank".into()),
        model: Some("M-100".into()),
        is_active: Some(true),
    }
}

/// Hand the state a driver for an id the bridge can resolve.
async fn arm_mock(state: &crate::state::AppState) -> Arc<MockEdcTerminal> {
    let mock = Arc::new(MockEdcTerminal::new());
    mock.set_success();
    state
        .registry
        .register_terminal(MOCK_TERMINAL, mock.clone())
        .await;
    mock
}

#[tokio::test]
async fn the_crud_doors_keep_the_table_and_are_soft_deletes() {
    let (app, _dir) = edc_state().await;
    let state = app.state::<crate::state::AppState>();
    let token = EDC_TOKEN.to_string();

    let created = edc_ok(
        "create_edc_terminal_scoped",
        create_edc_terminal_scoped(token.clone(), state.clone(), create_args()).await,
    );
    assert_eq!(created.name, "Counter 1");
    assert_eq!(created.transport, "tcp");
    assert_eq!(created.vendor.as_deref(), Some("mockbank"));
    assert!(created.is_active);

    let listed = edc_ok(
        "list_edc_terminals_scoped",
        list_edc_terminals_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);

    let renamed = edc_ok(
        "update_edc_terminal_scoped",
        update_edc_terminal_scoped(
            token.clone(),
            state.clone(),
            UpdateEdcTerminalArgs {
                id: created.id.clone(),
                name: "Counter 1 (spare)".into(),
                connection_type: "wireless".into(),
                transport: "bluetooth".into(),
                address: "AA:BB:CC:DD:EE:FF".into(),
                vendor: None,
                model: None,
                is_active: false,
            },
        )
        .await,
    );
    assert_eq!(renamed.name, "Counter 1 (spare)");
    assert_eq!(renamed.transport, "bluetooth");
    assert!(!renamed.is_active);

    edc_ok(
        "delete_edc_terminal_scoped",
        delete_edc_terminal_scoped(token.clone(), state.clone(), created.id.clone()).await,
    );
    let empty = edc_ok(
        "list after delete",
        list_edc_terminals_scoped(token.clone(), state.clone()).await,
    );
    assert!(empty.is_empty());

    let ghost = delete_edc_terminal_scoped(token, state.clone(), "ghost-terminal".into()).await;
    assert!(ghost.is_err(), "deleting an unknown terminal must refuse");
}

#[tokio::test]
async fn an_armed_terminal_answers_every_money_door() {
    let (app, _dir) = edc_state().await;
    let state = app.state::<crate::state::AppState>();
    let token = EDC_TOKEN.to_string();
    let mock = arm_mock(&state).await;

    let status = edc_ok(
        "edc_terminal_status_scoped",
        edc_terminal_status_scoped(token.clone(), state.clone(), Some(MOCK_TERMINAL.into())).await,
    );
    assert!(matches!(status.status, kasirmu_hal::TerminalStatus::Ready));

    let sale = edc_ok(
        "edc_sale",
        edc_sale(
            token.clone(),
            state.clone(),
            5_000,
            "IDR".into(),
            Some(MOCK_TERMINAL.into()),
            Some("INV-1".into()),
        )
        .await,
    );
    assert!(sale.success);
    assert!(sale.transaction_id.is_some());
    assert_eq!(sale.card_last4.as_deref(), Some("1111"));

    let inquiry = edc_ok(
        "edc_inquiry",
        edc_inquiry(
            token.clone(),
            state.clone(),
            "INV-1".into(),
            Some(MOCK_TERMINAL.into()),
        )
        .await,
    );
    assert!(inquiry.success);

    let refund = edc_ok(
        "edc_refund",
        edc_refund(
            token.clone(),
            state.clone(),
            sale.transaction_id.clone().unwrap(),
            5_000,
            "IDR".into(),
            Some(MOCK_TERMINAL.into()),
        )
        .await,
    );
    assert!(refund.success);

    let void = edc_ok(
        "edc_void",
        edc_void(
            token.clone(),
            state.clone(),
            "pending-txn-1".into(),
            Some(MOCK_TERMINAL.into()),
        )
        .await,
    );
    assert!(void.success);

    let settlement = edc_ok(
        "edc_settle",
        edc_settle(token, state.clone(), Some(MOCK_TERMINAL.into())).await,
    );
    assert!(settlement.success);
    assert_eq!(settlement.batch_number.as_deref(), Some("000001"));
    assert_eq!(settlement.transaction_count, 1);

    assert_eq!(mock.sale_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(
        mock.settle_calls.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

#[tokio::test]
async fn the_money_doors_fail_closed_without_a_terminal() {
    let (app, _dir) = edc_state().await;
    let state = app.state::<crate::state::AppState>();
    let token = EDC_TOKEN.to_string();

    let no_status = edc_terminal_status_scoped(token.clone(), state.clone(), None).await;
    assert!(
        matches!(no_status, Err(AppError::Hardware { .. })),
        "status with no terminal must be Hardware, got {no_status:?}"
    );
    let no_sale = edc_sale(
        token.clone(),
        state.clone(),
        5_000,
        "IDR".into(),
        None,
        None,
    )
    .await;
    assert!(matches!(no_sale, Err(AppError::Hardware { .. })));

    // Argument validation runs BEFORE the terminal is resolved.
    let bad_currency = edc_sale(
        token.clone(),
        state.clone(),
        5_000,
        "NOT-A-CODE".into(),
        None,
        None,
    )
    .await;
    assert!(
        matches!(&bad_currency, Err(AppError::Invalid(message)) if message.contains("invalid currency code")),
        "a bad currency must be Invalid, got {bad_currency:?}"
    );
    let zero_amount = edc_sale(token.clone(), state.clone(), 0, "IDR".into(), None, None).await;
    assert!(matches!(zero_amount, Err(AppError::Invalid(_))));

    // An UNARMED terminal is the other fail-closed shape: present, but refusing.
    let unarmed = Arc::new(MockEdcTerminal::new());
    state
        .registry
        .register_terminal("unarmed-edc", unarmed)
        .await;
    let refused = edc_sale(
        token.clone(),
        state.clone(),
        5_000,
        "IDR".into(),
        Some("unarmed-edc".into()),
        None,
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::Hardware { .. })),
        "an unarmed terminal must refuse, got {refused:?}"
    );

    let no_settle = edc_settle(token, state.clone(), None).await;
    assert!(matches!(no_settle, Err(AppError::Hardware { .. })));
}

#[tokio::test]
async fn every_edc_door_refuses_a_session_without_a_grant() {
    let (app, _dir) = edc_state().await;
    let state = app.state::<crate::state::AppState>();
    let viewer = EDC_VIEWER_TOKEN.to_string();
    arm_mock(&state).await;

    let no_status =
        edc_terminal_status_scoped(viewer.clone(), state.clone(), Some(MOCK_TERMINAL.into())).await;
    assert!(matches!(no_status, Err(AppError::PermissionDenied(_))));
    let no_list = list_edc_terminals_scoped(viewer.clone(), state.clone()).await;
    assert!(matches!(no_list, Err(AppError::PermissionDenied(_))));
    let no_create = create_edc_terminal_scoped(viewer.clone(), state.clone(), create_args()).await;
    assert!(matches!(no_create, Err(AppError::PermissionDenied(_))));
    let no_sale = edc_sale(
        viewer.clone(),
        state.clone(),
        5_000,
        "IDR".into(),
        Some(MOCK_TERMINAL.into()),
        None,
    )
    .await;
    assert!(matches!(no_sale, Err(AppError::PermissionDenied(_))));
    let no_settle = edc_settle(viewer.clone(), state.clone(), Some(MOCK_TERMINAL.into())).await;
    assert!(matches!(no_settle, Err(AppError::PermissionDenied(_))));

    let invalid = list_edc_terminals_scoped("not-a-session".into(), state.clone()).await;
    assert!(matches!(invalid, Err(AppError::InvalidSession)));
}
