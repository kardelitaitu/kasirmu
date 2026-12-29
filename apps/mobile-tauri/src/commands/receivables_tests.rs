//! Door-level tests for the mobile receivables shims.
//!
//! The bridge owns the ledger semantics; these cases prove each of the
//! eight generated tablet doors resolves its session, enforces its
//! receivables permission against a LIVE account, reaches the global
//! store and maps both the answer and the refusal back across IPC.

use super::*;

use kasirmu_bridge::receivables::ReceivableAmountDto;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-receivable-owner";
const OWNER2: &str = "tok-receivable-owner2";
const LITE: &str = "tok-receivable-lite";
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
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
             VALUES ('role-lite', 'Lite', 'Limited sales view', '[\"sales:view\"]',
                     '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-ar', 'ar-owner', 'hash', 'AR Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-ar2', 'ar-owner2', 'hash', 'AR Owner Two', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('lite-ar', 'ar-lite', 'hash', 'AR Lite', 'role-lite', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO customers (id, name, created_at, updated_at)
             VALUES ('cust-ar', 'Nasi Goreng Co', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
        // The receivable doors read and write the GLOBAL db
        // (ctx.lock_global), so the denomination and the customer both
        // live there.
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
    for (token, user, role) in [
        (OWNER, "user-ar", "role-owner"),
        (OWNER2, "user-ar2", "role-owner"),
        (LITE, "lite-ar", "role-lite"),
    ] {
        state.session_store.write().unwrap().insert(
            token.to_string(),
            SessionContext::new(
                user.to_string(),
                role.to_string(),
                "term-ar".to_string(),
                STORE.to_string(),
                "inst-ar".to_string(),
                "store-pos".to_string(),
                None,
                0,
            ),
        );
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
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

/// Every mobile receivable door under `token`, normalised to
/// `Result<(), AppError>` so one assertion shape covers all eight.
/// The gate fires before any body, so the dummy collect/write-off
/// payloads are never persisted by a refused call.
async fn all_doors(
    app: &tauri::App<tauri::test::MockRuntime>,
    token: &str,
) -> Vec<(&'static str, Result<(), AppError>)> {
    let token = token.to_string();
    vec![
        (
            "list_receivables",
            list_receivables_scoped(None, token.clone(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "list_customer_receivables",
            list_customer_receivables_scoped(CUSTOMER.into(), None, token.clone(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "get_receivable",
            get_receivable_scoped("rec-x".into(), token.clone(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "get_customer_receivables_summary",
            get_customer_receivables_summary_scoped(CUSTOMER.into(), token.clone(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "create_receivable",
            create_receivable_scoped(create_args(100), token.clone(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "record_receivable_payment",
            record_receivable_payment_scoped(
                RecordReceivablePaymentArgs {
                    receivable_id: "rec-x".into(),
                    amount: MoneyDto {
                        minor_units: 100,
                        currency: "IDR".into(),
                    },
                    method: "cash".into(),
                    note: None,
                },
                token.clone(),
                app.state(),
            )
            .await
            .map(|_| ()),
        ),
        (
            "write_off_receivable",
            write_off_receivable_scoped("rec-x".into(), token.clone(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "get_ar_aging_report",
            get_ar_aging_report_scoped(None, token, app.state())
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn the_tablet_doors_run_the_full_receivable_lifecycle() {
    let (app, _dir) = receivable_state();
    let state = app.state::<AppState>();
    let token = OWNER.to_string();

    assert!(
        list_receivables_scoped(None, token.clone(), state.clone())
            .await
            .unwrap()
            .is_empty(),
        "a fresh store has no receivables"
    );

    let created = create_receivable_scoped(create_args(50_000), token.clone(), state.clone())
        .await
        .unwrap();
    assert_eq!(created.amount.minor_units, 50_000);
    assert_eq!(created.balance.minor_units, 50_000);
    assert_eq!(created.status, "open");
    assert_eq!(created.customer_id, CUSTOMER);

    let by_customer =
        list_customer_receivables_scoped(CUSTOMER.into(), None, token.clone(), state.clone())
            .await
            .unwrap();
    assert_eq!(by_customer.len(), 1);
    let got = get_receivable_scoped(created.id.clone(), token.clone(), state.clone())
        .await
        .unwrap()
        .expect("the created receivable is readable");
    assert_eq!(got.id, created.id);
    assert!(
        get_receivable_scoped("rec-nobody".into(), token.clone(), state.clone())
            .await
            .unwrap()
            .is_none(),
        "an unknown id answers None, not an error"
    );

    let partial = record_receivable_payment_scoped(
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
    .await
    .unwrap();
    assert_eq!(partial.paid.minor_units, 20_000);
    assert_eq!(partial.balance.minor_units, 30_000);
    assert_eq!(partial.status, "partial");

    let summary =
        get_customer_receivables_summary_scoped(CUSTOMER.into(), token.clone(), state.clone())
            .await
            .unwrap();
    assert_eq!(summary.open_count, 1);
    assert_eq!(summary.outstanding_total.minor_units, 30_000);
    assert!(!summary.has_overdue);

    let report =
        get_ar_aging_report_scoped(Some("2026-03-01".into()), token.clone(), state.clone())
            .await
            .unwrap();
    assert!(
        report
            .summary
            .iter()
            .any(|bucket| bucket.total_outstanding_minor > 0),
        "the open balance lands in an aging bucket: {report:?}"
    );

    let doomed = create_receivable_scoped(create_args(7_500), token.clone(), state.clone())
        .await
        .unwrap();
    let written_off = write_off_receivable_scoped(doomed.id.clone(), token.clone(), state.clone())
        .await
        .unwrap();
    assert_eq!(written_off.status, "written_off");
    let open = list_receivables_scoped(Some("partial".into()), token, state)
        .await
        .unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, created.id, "only the kept debt remains owed");
}

#[tokio::test]
async fn every_tablet_door_refuses_a_role_without_receivables_permissions() {
    let (app, _dir) = receivable_state();
    // sales:view holds none of receivables:view/create/collect/writeoff.
    for (door, result) in all_doors(&app, LITE).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a sales:view-only role: {result:?}"
        );
    }
}

#[tokio::test]
async fn every_tablet_door_refuses_an_unknown_session() {
    let (app, _dir) = receivable_state();
    for (door, result) in all_doors(&app, "bogus-token").await {
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "{door} for an unknown token: {result:?}"
        );
    }
}

/// A holder trashed after login (deleted_at set, is_active still 1)
/// must not keep acting on a live session: session revalidation is
/// windowed and skips the first resolve, so the door gate itself has
/// to read the live roster, not just `is_active`. The refused
/// collect/write-off must persist nothing.
#[tokio::test]
async fn every_tablet_door_refuses_a_trashed_but_active_holder() {
    let (app, _dir) = receivable_state();
    let created = create_receivable_scoped(
        create_args(50_000),
        OWNER.to_string(),
        app.state::<AppState>(),
    )
    .await
    .unwrap();
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' WHERE id = 'user-ar'",
            [],
        )
        .unwrap();

    for (door, result) in all_doors(&app, OWNER).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a trashed-but-active holder: {result:?}"
        );
    }

    // A second live owner proves nothing persisted: still one open
    // debt, nothing collected, nothing written off.
    let all = list_receivables_scoped(None, OWNER2.to_string(), app.state::<AppState>())
        .await
        .unwrap();
    assert_eq!(all.len(), 1, "the refused create persisted nothing");
    assert_eq!(all[0].id, created.id);
    assert_eq!(all[0].status, "open");
    assert_eq!(all[0].paid.minor_units, 0);
    assert_eq!(all[0].balance.minor_units, 50_000);
}
