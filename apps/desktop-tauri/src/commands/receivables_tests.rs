//! Door-level tests for the receivables shims.
//!
//! The bridge owns the ledger semantics; these cases prove each of the eight
//! generated doors resolves its session, reaches the store and maps both the
//! answer and the refusal back across IPC.

use super::*;

use kasirmu_bridge::receivables::ReceivableAmountDto;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-receivable-owner";
const STORE: &str = "store-a";
const CUSTOMER: &str = "cust-ar";

fn receivable_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-ar', 'ar-owner', 'hash', 'AR Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO customers (id, name, created_at, updated_at)
             VALUES ('cust-ar', 'Nasi Goreng Co', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
        // The receivable doors read and write the GLOBAL db (ctx.lock_global), so the
        // store's denomination and the customer both live there.
        kasirmu_core::Settings::set_default_currency(&conn, "IDR").unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let conn = state.db_manager.open_store(STORE).unwrap();
        let db = conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        kasirmu_core::Store::new(&db).seed_default_roles().unwrap();
    }
    state.session_store.write().unwrap().insert(
        OWNER.to_string(),
        SessionContext::new(
            "user-ar".to_string(),
            "role-owner".to_string(),
            "term-ar".to_string(),
            STORE.to_string(),
            "inst-ar".to_string(),
            "store-pos".to_string(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

fn ar_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} failed: {error:?}"),
    }
}

fn create_args(amount: i64) -> CreateReceivableArgs {
    CreateReceivableArgs {
        customer_id: CUSTOMER.into(),
        sale_id: None,
        source: Some("pos".into()),
        reference: Some("AR-1".into()),
        amount: ReceivableAmountDto {
            minor_units: amount,
            currency: Some("IDR".into()),
        },
        due_date: Some("2027-02-01".into()),
        note: None,
    }
}

#[tokio::test]
async fn the_read_doors_create_list_get_and_summarise() {
    let (app, _dir) = receivable_state();
    let state = app.state::<AppState>();
    let token = OWNER.to_string();

    let empty = ar_ok(
        "list_receivables_scoped",
        list_receivables_scoped(None, token.clone(), state.clone()).await,
    );
    assert!(empty.is_empty(), "a fresh store has no receivables");

    let created = ar_ok(
        "create_receivable_scoped",
        create_receivable_scoped(create_args(50_000), token.clone(), state.clone()).await,
    );
    assert_eq!(created.amount.minor_units, 50_000);
    assert_eq!(created.paid.minor_units, 0);
    assert_eq!(created.balance.minor_units, 50_000);
    assert_eq!(created.status, "open");
    assert_eq!(created.customer_id, CUSTOMER);

    let open = ar_ok(
        "list open",
        list_receivables_scoped(Some("open".into()), token.clone(), state.clone()).await,
    );
    assert_eq!(open.len(), 1);
    let paid = ar_ok(
        "list paid",
        list_receivables_scoped(Some("paid".into()), token.clone(), state.clone()).await,
    );
    assert!(paid.is_empty(), "a paid filter lists nothing yet");

    let by_customer = ar_ok(
        "list_customer_receivables_scoped",
        list_customer_receivables_scoped(CUSTOMER.into(), None, token.clone(), state.clone()).await,
    );
    assert_eq!(by_customer.len(), 1);

    let got = ar_ok(
        "get_receivable_scoped",
        get_receivable_scoped(created.id.clone(), token.clone(), state.clone()).await,
    )
    .expect("the created receivable is readable");
    assert_eq!(got.id, created.id);
    let ghost = ar_ok(
        "get ghost",
        get_receivable_scoped("rec-nobody".into(), token.clone(), state.clone()).await,
    );
    assert!(ghost.is_none(), "an unknown id answers None, not an error");

    let summary = ar_ok(
        "get_customer_receivables_summary_scoped",
        get_customer_receivables_summary_scoped(CUSTOMER.into(), token.clone(), state.clone())
            .await,
    );
    assert_eq!(summary.open_count, 1);
    assert_eq!(summary.outstanding_total.minor_units, 50_000);
    assert!(!summary.has_overdue);
}

#[tokio::test]
async fn the_payment_door_partially_settles_and_then_clears_the_debt() {
    let (app, _dir) = receivable_state();
    let state = app.state::<AppState>();
    let token = OWNER.to_string();

    let created = ar_ok(
        "create",
        create_receivable_scoped(create_args(50_000), token.clone(), state.clone()).await,
    );

    let partial = ar_ok(
        "record partial",
        record_receivable_payment_scoped(
            RecordReceivablePaymentArgs {
                receivable_id: created.id.clone(),
                amount: MoneyDto {
                    minor_units: 20_000,
                    currency: "IDR".into(),
                },
                method: "cash".into(),
                note: Some("first instalment".into()),
            },
            token.clone(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(partial.paid.minor_units, 20_000);
    assert_eq!(partial.balance.minor_units, 30_000);
    assert_eq!(partial.status, "partial");

    let settled = ar_ok(
        "record remainder",
        record_receivable_payment_scoped(
            RecordReceivablePaymentArgs {
                receivable_id: created.id.clone(),
                amount: MoneyDto {
                    minor_units: 30_000,
                    currency: "IDR".into(),
                },
                method: "bank_transfer".into(),
                note: None,
            },
            token.clone(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(settled.balance.minor_units, 0);
    assert_eq!(settled.status, "paid");

    let overpay = record_receivable_payment_scoped(
        RecordReceivablePaymentArgs {
            receivable_id: created.id.clone(),
            amount: MoneyDto {
                minor_units: 1_000,
                currency: "IDR".into(),
            },
            method: "cash".into(),
            note: None,
        },
        token.clone(),
        state.clone(),
    )
    .await;
    assert!(overpay.is_err(), "a settled receivable takes no more money");
}

#[tokio::test]
async fn the_write_off_and_aging_doors_answer_from_the_ledger() {
    let (app, _dir) = receivable_state();
    let state = app.state::<AppState>();
    let token = OWNER.to_string();

    let kept = ar_ok(
        "create kept",
        create_receivable_scoped(create_args(10_000), token.clone(), state.clone()).await,
    );
    let doomed = ar_ok(
        "create doomed",
        create_receivable_scoped(create_args(7_500), token.clone(), state.clone()).await,
    );

    let report = ar_ok(
        "get_ar_aging_report_scoped",
        get_ar_aging_report_scoped(Some("2026-03-01".into()), token.clone(), state.clone()).await,
    );
    assert!(
        report
            .summary
            .iter()
            .any(|bucket| bucket.total_outstanding_minor > 0),
        "the open balance lands in an aging bucket: {report:?}"
    );

    let written_off = ar_ok(
        "write_off_receivable_scoped",
        write_off_receivable_scoped(doomed.id.clone(), token.clone(), state.clone()).await,
    );
    assert_eq!(written_off.status, "written_off");

    let open = ar_ok(
        "list open after write-off",
        list_receivables_scoped(Some("open".into()), token.clone(), state.clone()).await,
    );
    assert_eq!(open.len(), 1);
    assert_eq!(
        open[0].id, kept.id,
        "only the kept receivable is still open"
    );

    let report_after = ar_ok(
        "aging after write-off",
        get_ar_aging_report_scoped(None, token.clone(), state.clone()).await,
    );
    let total: i64 = report_after
        .summary
        .iter()
        .map(|bucket| bucket.total_outstanding_minor)
        .sum();
    assert_eq!(total, 10_000, "the written-off debt leaves the aging total");
}

#[tokio::test]
async fn every_door_refuses_an_unknown_session_and_a_bogus_filter() {
    let (app, _dir) = receivable_state();
    let state = app.state::<AppState>();
    let ghost = "tok-not-a-session".to_string();

    let refused = [
        list_receivables_scoped(None, ghost.clone(), state.clone())
            .await
            .map(|_| ()),
        list_customer_receivables_scoped(CUSTOMER.into(), None, ghost.clone(), state.clone())
            .await
            .map(|_| ()),
        get_receivable_scoped("rec-1".into(), ghost.clone(), state.clone())
            .await
            .map(|_| ()),
        get_customer_receivables_summary_scoped(CUSTOMER.into(), ghost.clone(), state.clone())
            .await
            .map(|_| ()),
        create_receivable_scoped(create_args(100), ghost.clone(), state.clone())
            .await
            .map(|_| ()),
        get_ar_aging_report_scoped(None, ghost.clone(), state.clone())
            .await
            .map(|_| ()),
    ];
    for (index, result) in refused.into_iter().enumerate() {
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "receivable door {index} must refuse an unknown token"
        );
    }

    let token = OWNER.to_string();
    let bogus_filter =
        list_receivables_scoped(Some("bogus".into()), token.clone(), state.clone()).await;
    assert!(
        matches!(bogus_filter, Err(AppError::Invalid(_))),
        "the status filter validates: {bogus_filter:?}"
    );

    let ghost_customer = create_receivable_scoped(
        CreateReceivableArgs {
            customer_id: "cust-nobody".into(),
            ..create_args(1_000)
        },
        token.clone(),
        state.clone(),
    )
    .await;
    assert!(
        ghost_customer.is_err(),
        "a receivable cannot be raised on a customer that does not exist"
    );

    let wrong_currency = create_receivable_scoped(
        CreateReceivableArgs {
            amount: ReceivableAmountDto {
                minor_units: 1_000,
                currency: Some("USD".into()),
            },
            ..create_args(1_000)
        },
        token,
        state.clone(),
    )
    .await;
    assert!(
        wrong_currency.is_err(),
        "a declared currency must match the store's: {wrong_currency:?}"
    );
}
