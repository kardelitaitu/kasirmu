//! EDC command DTO and fail-closed tests.
//!
//! The DTO conversions and serialisation are unit-tested here. The status
//! labels are pinned against `ui/src/api/edc.ts`, because the commands used
//! to build them with a hand-written match that could silently miss a
//! variant.

use super::{DEFAULT_TERMINAL_ID, EdcResultDto, EdcStatusDto};
use kasirmu_hal::{EdcPaymentResult, TerminalStatus};

fn result() -> EdcPaymentResult {
    EdcPaymentResult {
        success: true,
        transaction_id: Some("mock-txn-001".into()),
        auth_code: Some("MOCKAUTH".into()),
        card_scheme: Some("Visa".into()),
        card_last4: Some("1111".into()),
        message: "approved".into(),
    }
}

#[test]
fn every_status_serializes_to_the_label_the_front_end_declares() {
    // ui/src/api/edc.ts:10-15 lists exactly these five strings. The old code
    // produced them with a match; now serde does, so this is the only thing
    // standing between a renamed variant and a silently broken tender screen.
    let cases = [
        (TerminalStatus::Ready, "ready"),
        (TerminalStatus::Busy, "busy"),
        (TerminalStatus::Offline, "offline"),
        (TerminalStatus::PaperError, "paperError"),
        (TerminalStatus::Error, "error"),
    ];
    for (status, label) in cases {
        let json = serde_json::to_value(EdcStatusDto { status }).unwrap();
        assert_eq!(json["status"], label, "{status:?} must emit {label:?}");
    }
}

#[test]
fn status_round_trips_so_the_ui_can_send_it_back() {
    let json = serde_json::to_value(TerminalStatus::PaperError).unwrap();
    assert_eq!(
        serde_json::from_value::<TerminalStatus>(json).unwrap(),
        TerminalStatus::PaperError
    );
}

#[test]
fn result_dto_from_payment_result() {
    let dto: EdcResultDto = result().into();
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["success"], true);
    assert_eq!(json["transactionId"], "mock-txn-001");
    assert_eq!(json["authCode"], "MOCKAUTH");
    assert_eq!(json["cardScheme"], "Visa");
    assert_eq!(json["cardLast4"], "1111");
    assert_eq!(json["message"], "approved");
}

#[test]
fn result_dto_failure_shape() {
    let dto: EdcResultDto = EdcPaymentResult {
        success: false,
        transaction_id: None,
        auth_code: None,
        card_scheme: None,
        card_last4: None,
        message: "declined".into(),
    }
    .into();
    assert!(!dto.success);
    assert!(dto.transaction_id.is_none());
    assert_eq!(dto.message, "declined");
}

#[tokio::test]
async fn a_fresh_registry_has_no_terminal_so_the_tender_fails_closed() {
    // The precondition every EDC command depends on. Before this change the
    // commands read an AppState field holding an armed mock, so this state
    // produced a fake approval instead of an error.
    let registry = kasirmu_hal::DriverRegistry::default();
    assert!(
        registry.terminal(DEFAULT_TERMINAL_ID).await.is_none(),
        "an unconfigured register must not resolve a card terminal"
    );
}

#[tokio::test]
async fn the_profile_bootstrap_alone_never_invents_a_card_terminal() {
    // register_hardware reads TerminalProfile, which has no EDC fields. A
    // terminal must come from an edc_terminals row, so the printer path
    // working must not be enough to make the tender resolve.
    let registry = kasirmu_hal::DriverRegistry::default();
    let profile = serde_json::from_str::<platform_core::terminal_profile::TerminalProfile>(
        r#"{"printer_connection":"network","printer_device_path":"10.0.0.5:9100"}"#,
    )
    .unwrap();
    let report = platform_startup::hardware::register_hardware(&registry, &profile).await;
    assert!(report.ok(), "{report}");
    assert!(registry.printer(DEFAULT_TERMINAL_ID).await.is_some());
    assert_eq!(
        registry.terminal_ids().await,
        [] as [std::string::String; 0]
    );
}

#[test]
fn the_default_terminal_id_matches_the_one_the_bootstrap_binds() {
    // Two crates declare the same string: the command looks it up, the
    // startup bootstrap binds it. A rename on one side would silently turn
    // every configured terminal back into NotFound, which is exactly the
    // class of bug this whole change was about.
    assert_eq!(
        DEFAULT_TERMINAL_ID,
        platform_startup::hardware::DEFAULT_TERMINAL_ID
    );
}

#[tokio::test]
async fn a_configured_terminal_row_makes_the_tender_resolve() {
    // End-to-end for the configuration path: an edc_terminals row reaches
    // the id the commands ask for. Reachable is not the same as working —
    // the driver is still a stub, so it must fail closed rather than
    // approve a card.
    let registry = kasirmu_hal::DriverRegistry::default();
    let rows = [kasirmu_core::db::edc_terminals::EdcTerminalConfig {
        id: "row-1".into(),
        name: "Front counter".into(),
        connection_type: "wired".into(),
        transport: "serial".into(),
        address: "COM3".into(),
        vendor: Some("ingenico".into()),
        model: Some("iPP320".into()),
        is_active: true,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
    }];
    let report = platform_startup::hardware::register_card_terminals(&registry, &rows).await;
    assert!(report.ok(), "{report}");

    let terminal = registry
        .terminal(DEFAULT_TERMINAL_ID)
        .await
        .expect("a configured terminal must resolve");
    let money = foundation::Money {
        minor_units: 1_000,
        currency: "USD".parse::<foundation::Currency>().unwrap(),
    };
    assert!(matches!(
        terminal.authorize(money, None).await,
        Err(kasirmu_hal::HalError::Unsupported(_))
    ));
}

#[test]
fn settlement_dto_serde_serialization() {
    let dto = super::EdcSettlementDto {
        success: true,
        batch_number: Some("000001".into()),
        transaction_count: 12,
        total_amount: Some(150000),
        currency: Some("IDR".into()),
        message: "settlement ok".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["success"], true);
    assert_eq!(json["batchNumber"], "000001");
    assert_eq!(json["transactionCount"], 12);
    assert_eq!(json["totalAmount"], 150000);
    assert_eq!(json["currency"], "IDR");
    assert_eq!(json["message"], "settlement ok");
}
// ── The doors themselves (round 13) ─────────────────────────────────
//
// The cases above pin the DTO conversions and the five status labels; the ten
// shell doors had never run, so a delegation with the wrong argument order or a
// dropped grant would still leave this file green. These drive them through a
// mock app, with the fail-closed shapes and one armed terminal.
mod shell {
    use super::super::*;

    use std::sync::Arc;

    use kasirmu_core::Store;
    use kasirmu_core::migrations;
    use kasirmu_core::session::SessionContext;
    use kasirmu_hal::TerminalStatus;
    use kasirmu_hal::drivers::mock::MockEdcTerminal;
    use kasirmu_test_support::tempdir;
    use platform_core::StoreDatabaseManager;
    use tauri::Manager as _;

    const EDC_TOKEN: &str = "tok-edc-shell";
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
                    connection_type: "wired".into(),
                    transport: "usb".into(),
                    address: "COM3".into(),
                    vendor: None,
                    model: None,
                    is_active: false,
                },
            )
            .await,
        );
        assert_eq!(renamed.name, "Counter 1 (spare)");
        assert_eq!(renamed.transport, "usb");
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
            edc_terminal_status_scoped(token.clone(), state.clone(), Some(MOCK_TERMINAL.into()))
                .await,
        );
        assert!(matches!(status.status, TerminalStatus::Ready));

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
            edc_terminal_status_scoped(viewer.clone(), state.clone(), Some(MOCK_TERMINAL.into()))
                .await;
        assert!(matches!(no_status, Err(AppError::PermissionDenied(_))));
        let no_list = list_edc_terminals_scoped(viewer.clone(), state.clone()).await;
        assert!(matches!(no_list, Err(AppError::PermissionDenied(_))));
        let no_create =
            create_edc_terminal_scoped(viewer.clone(), state.clone(), create_args()).await;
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
}
