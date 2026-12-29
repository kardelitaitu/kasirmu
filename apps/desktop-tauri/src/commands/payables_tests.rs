//! Door-level tests for the desktop accounts-payable shims.
//!
//! The bridge owns the payable lifecycle suite; what this file proves is
//! that each of the five desktop doors resolves its session, enforces its
//! `payables:*` permission against a LIVE account, reaches the global
//! identity DB and maps the reply back across IPC.

use super::*;

use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

const OWNER: &str = "tok-payable-owner";
const AUDITOR: &str = "tok-payable-auditor";

fn payable_state() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-ap', 'ap-owner', 'hash', 'AP Owner', 'role-owner', 1,
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-ap-aud', 'ap-auditor', 'hash', 'AP Auditor', 'role-auditor', 1,
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO suppliers (id, code, name, created_at, updated_at)
             VALUES ('sup-1', 'sup-1', 'sup-1', '2026-01-01T00:00:00.000Z',
                     '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    for (token, user, role) in [
        (OWNER, "user-ap", "role-owner"),
        (AUDITOR, "user-ap-aud", "role-auditor"),
    ] {
        state.session_store.write().unwrap().insert(
            token.to_string(),
            SessionContext::new(
                user.to_string(),
                role.to_string(),
                "term-ap".to_string(),
                "store-a".to_string(),
                "inst-ap".to_string(),
                "store-pos".to_string(),
                None,
                0,
            ),
        );
    }
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn create_args(amount: i64) -> CreatePayableArgs {
    CreatePayableArgs {
        supplier_id: "sup-1".into(),
        po_id: None,
        source: Some("manual".into()),
        reference: Some("INV-1".into()),
        amount: MoneyDto {
            minor_units: amount,
            currency: "IDR".into(),
        },
        due_date: None,
        note: None,
    }
}

fn payment_args(payable_id: &str, amount: i64) -> RecordPayablePaymentArgs {
    RecordPayablePaymentArgs {
        payable_id: payable_id.into(),
        amount: MoneyDto {
            minor_units: amount,
            currency: "IDR".into(),
        },
        method: "cash".into(),
        note: None,
    }
}

/// Every desktop payable door under `token`, normalised to
/// `Result<(), AppError>` so one assertion shape covers all five. The
/// gate fires before any body, so a refused call persists nothing.
async fn all_doors(
    app: &tauri::App<tauri::test::MockRuntime>,
    token: &str,
) -> Vec<(&'static str, Result<(), AppError>)> {
    vec![
        (
            "list_payables",
            list_payables_scoped(None, token.into(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "create_payable",
            create_payable_scoped(create_args(100), token.into(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "record_payable_payment",
            record_payable_payment_scoped(
                payment_args("payable-x", 100),
                token.into(),
                app.state(),
            )
            .await
            .map(|_| ()),
        ),
        (
            "write_off_payable",
            write_off_payable_scoped("payable-x".into(), token.into(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "get_ap_aging_report",
            get_ap_aging_report_scoped(None, token.into(), app.state())
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn the_payable_doors_create_list_settle_age_and_write_off() {
    let app = payable_state();

    let created = create_payable_scoped(create_args(1000), OWNER.into(), app.state())
        .await
        .unwrap();
    assert_eq!(created.status, "open");
    assert_eq!(created.balance.minor_units, 1000);

    let listed = list_payables_scoped(None, OWNER.into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);

    let partial =
        record_payable_payment_scoped(payment_args(&created.id, 400), OWNER.into(), app.state())
            .await
            .unwrap();
    assert_eq!(partial.status, "partial");
    assert_eq!(partial.balance.minor_units, 600);

    let aging = get_ap_aging_report_scoped(Some("2999-01-01".into()), OWNER.into(), app.state())
        .await
        .unwrap();
    assert_eq!(aging.as_of_date, "2999-01-01");
    assert_eq!(aging.vendors.len(), 1, "the open balance ages per supplier");

    let written_off = write_off_payable_scoped(created.id.clone(), OWNER.into(), app.state())
        .await
        .unwrap();
    assert_eq!(written_off.status, "written_off");
    assert!(written_off.written_off_at.is_some());
    let filtered = list_payables_scoped(Some("written_off".into()), OWNER.into(), app.state())
        .await
        .unwrap();
    assert_eq!(filtered.len(), 1);
}

#[tokio::test]
async fn a_view_only_role_cannot_create_settle_or_write_off() {
    let app = payable_state();
    let created = create_payable_scoped(create_args(500), OWNER.into(), app.state())
        .await
        .unwrap();

    // Auditor holds payables:view only.
    assert_eq!(
        list_payables_scoped(None, AUDITOR.into(), app.state())
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        get_ap_aging_report_scoped(None, AUDITOR.into(), app.state())
            .await
            .is_ok()
    );
    for (door, result) in [
        (
            "create_payable",
            create_payable_scoped(create_args(100), AUDITOR.into(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "record_payable_payment",
            record_payable_payment_scoped(
                payment_args(&created.id, 100),
                AUDITOR.into(),
                app.state(),
            )
            .await
            .map(|_| ()),
        ),
        (
            "write_off_payable",
            write_off_payable_scoped(created.id.clone(), AUDITOR.into(), app.state())
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a view-only role: {result:?}"
        );
    }
    let listed = list_payables_scoped(None, OWNER.into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1, "refused writes persist nothing");
    assert_eq!(listed[0].status, "open");
    assert_eq!(listed[0].paid.minor_units, 0);
}

#[tokio::test]
async fn every_payable_door_refuses_an_unknown_session() {
    let app = payable_state();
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
/// to read the live roster, not just `is_active`.
#[tokio::test]
async fn every_payable_door_refuses_a_trashed_but_active_holder() {
    let app = payable_state();
    let created = create_payable_scoped(create_args(900), OWNER.into(), app.state())
        .await
        .unwrap();
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' WHERE id = 'user-ap'",
            [],
        )
        .unwrap();

    for (door, result) in all_doors(&app, OWNER).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a trashed-but-active holder: {result:?}"
        );
    }

    // Refused writes persist nothing: still one open, unpaid payable.
    let binding = app.state::<AppState>();
    let db = binding.db.lock().await;
    let (count, status, paid): (i64, String, i64) = db
        .query_row(
            "SELECT COUNT(*), MAX(status), MAX(paid_minor) FROM payables WHERE id = ?1",
            rusqlite::params![created.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((count, status.as_str(), paid), (1, "open", 0));
    let total: i64 = db
        .query_row("SELECT COUNT(*) FROM payables", [], |r| r.get(0))
        .unwrap();
    assert_eq!(total, 1, "the refused create persisted nothing");
}
