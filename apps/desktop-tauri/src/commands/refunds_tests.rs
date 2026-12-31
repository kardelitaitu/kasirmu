//! Door-level tests for the desktop refund shims.
//!
//! The bridge owns the refund arithmetic suite; what this file proves is
//! that each of the three desktop doors resolves its session, enforces its
//! `sales:*` permission against a LIVE account, reaches the store DB and
//! maps the reply back across IPC. Refund is a money door: a holder
//! trashed after login (`deleted_at` set, `is_active` still 1) must not
//! refund, list or look up on a still-cached session.

use super::test_seams::run_process_refund_unchecked;
use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-refund-owner";
const PROCESS_ONLY: &str = "tok-refund-process-only";
const REFUND_ONLY: &str = "tok-refund-refund-only";
const NO_PERM: &str = "tok-refund-no-perm";
const STORE: &str = "store-a";

fn refund_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-refund-process', 'Process Only', 'Process Only',
                 '[\"sales:process\"]',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-refund-only', 'Refund Only', 'Refund Only',
                 '[\"sales:refund\"]',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-refund-none', 'No Sales Perm', 'No Sales Perm', '[]',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-rf', 'rf-owner', 'hash', 'RF Owner', 'role-owner', 1,
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-rf-process', 'rf-process', 'hash', 'RF Process', 'role-refund-process', 1,
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-rf-refund', 'rf-refund', 'hash', 'RF Refund', 'role-refund-only', 1,
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-rf-none', 'rf-none', 'hash', 'RF None', 'role-refund-none', 1,
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let conn = state.db_manager.open_store(STORE).unwrap();
        let db = conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        db.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
                ('p1', 'COFFEE', 'Coffee', 350, 'USD',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
                ('sale-1', 700, 'USD', 2, 'completed',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
                ('sl-1', 'sale-1', 'COFFEE', 2, 350, 700, 'USD', 1);",
        )
        .unwrap();
        Store::new(&db)
            .save_receipt_barcode("sale-1", "BC-DESKTOP-REFUND")
            .unwrap();
    }
    for (token, user, role) in [
        (OWNER, "user-rf", "role-owner"),
        (PROCESS_ONLY, "user-rf-process", "role-refund-process"),
        (REFUND_ONLY, "user-rf-refund", "role-refund-only"),
        (NO_PERM, "user-rf-none", "role-refund-none"),
    ] {
        state.session_store.write().unwrap().insert(
            token.to_string(),
            SessionContext::new(
                user.to_string(),
                role.to_string(),
                "term-rf".to_string(),
                STORE.to_string(),
                "inst-rf".to_string(),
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

fn refund_args() -> ProcessRefundScopedArgs {
    ProcessRefundScopedArgs {
        sale_id: "sale-1".into(),
        reason: "changed mind".into(),
        note: None,
        lines: vec![RefundLineArg {
            sale_line_id: "sl-1".into(),
            sku: "COFFEE".into(),
            qty: 2,
            unit_price_minor: 350,
            currency: "USD".into(),
            line_total_minor: 700,
        }],
    }
}

fn refund_rows(app: &tauri::App<tauri::test::MockRuntime>) -> i64 {
    let conn = app
        .state::<AppState>()
        .db_manager
        .open_store(STORE)
        .unwrap();
    let db = conn.lock().unwrap();
    db.query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap()
}

/// Every desktop refund door under `token`, normalised to
/// `Result<(), AppError>` so one assertion shape covers all three.
async fn all_doors(
    app: &tauri::App<tauri::test::MockRuntime>,
    token: &str,
) -> Vec<(&'static str, Result<(), AppError>)> {
    vec![
        (
            "process_refund",
            process_refund_scoped(token.into(), refund_args(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "lookup_sale_by_receipt_barcode",
            lookup_sale_by_receipt_barcode_scoped(
                token.into(),
                "BC-DESKTOP-REFUND".into(),
                app.state(),
            )
            .await
            .map(|_| ()),
        ),
        (
            "list_refunds",
            list_refunds_scoped(token.into(), "sale-1".into(), app.state())
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn the_refund_doors_look_up_refund_and_list() {
    let (app, _dir) = refund_state();

    let found = lookup_sale_by_receipt_barcode_scoped(
        OWNER.into(),
        "BC-DESKTOP-REFUND".into(),
        app.state(),
    )
    .await
    .unwrap()
    .expect("sale present");
    assert_eq!(found.id, "sale-1");
    assert!(
        lookup_sale_by_receipt_barcode_scoped(OWNER.into(), "BC-GHOST".into(), app.state())
            .await
            .unwrap()
            .is_none(),
        "an unknown barcode answers None, not an error"
    );

    let done = process_refund_scoped(OWNER.into(), refund_args(), app.state())
        .await
        .unwrap();
    assert_eq!(done.total_minor, 700);
    assert!(!done.refund_id.is_empty());

    let listed = list_refunds_scoped(OWNER.into(), "sale-1".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, done.refund_id);
    assert_eq!(listed[0].total.minor_units, 700);
    assert!(
        list_refunds_scoped(OWNER.into(), "ghost-sale".into(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(refund_rows(&app), 1);
}

#[tokio::test]
async fn sales_process_and_sales_refund_are_separate_doors() {
    let (app, _dir) = refund_state();

    // sales:process alone reads but cannot move money back.
    assert!(
        lookup_sale_by_receipt_barcode_scoped(
            PROCESS_ONLY.into(),
            "BC-DESKTOP-REFUND".into(),
            app.state(),
        )
        .await
        .unwrap()
        .is_some()
    );
    assert!(
        list_refunds_scoped(PROCESS_ONLY.into(), "sale-1".into(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    let refused = process_refund_scoped(PROCESS_ONLY.into(), refund_args(), app.state()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "process-only refund: {refused:?}"
    );

    // sales:refund alone cannot list or look up.
    for (door, result) in [
        (
            "lookup_sale_by_receipt_barcode",
            lookup_sale_by_receipt_barcode_scoped(
                REFUND_ONLY.into(),
                "BC-DESKTOP-REFUND".into(),
                app.state(),
            )
            .await
            .map(|_| ()),
        ),
        (
            "list_refunds",
            list_refunds_scoped(REFUND_ONLY.into(), "sale-1".into(), app.state())
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for refund-only: {result:?}"
        );
    }

    // No sales permission at all: every door refuses, nothing persists.
    for (door, result) in all_doors(&app, NO_PERM).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a holder with no sales permission: {result:?}"
        );
    }
    assert_eq!(refund_rows(&app), 0, "refused refunds persist nothing");
}

#[tokio::test]
async fn every_refund_door_refuses_an_unknown_session() {
    let (app, _dir) = refund_state();
    for (door, result) in all_doors(&app, "bogus-token").await {
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "{door} for an unknown token: {result:?}"
        );
    }
    assert_eq!(refund_rows(&app), 0);
}

/// A holder trashed after login (deleted_at set, is_active still 1)
/// must not keep acting on a live session: session revalidation is
/// windowed and skips the first resolve, so the door gate itself has
/// to read the live roster, not just `is_active`. On a money door the
/// failure mode is a refund persisted by a removed cashier.
#[tokio::test]
async fn every_refund_door_refuses_a_trashed_but_active_holder() {
    let (app, _dir) = refund_state();
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' WHERE id = 'user-rf'",
            [],
        )
        .unwrap();

    for (door, result) in all_doors(&app, OWNER).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a trashed-but-active holder: {result:?}"
        );
    }
    assert_eq!(refund_rows(&app), 0, "the refused refund persisted nothing");

    // Deactivated (restored from trash, is_active = 0) also refuses.
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = NULL, is_active = 0 WHERE id = 'user-rf'",
            [],
        )
        .unwrap();
    let refused = process_refund_scoped(OWNER.into(), refund_args(), app.state()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "deactivated refund: {refused:?}"
    );
    assert_eq!(refund_rows(&app), 0);

    // Live control: the same holder, restored, refunds.
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute("UPDATE users SET is_active = 1 WHERE id = 'user-rf'", [])
        .unwrap();
    let done = process_refund_scoped(OWNER.into(), refund_args(), app.state())
        .await
        .unwrap();
    assert_eq!(done.total_minor, 700);
    assert_eq!(refund_rows(&app), 1);
}

/// The desktop `run_process_refund_unchecked` adapter maps the bridge
/// body and its refusals to `AppError` without a silent currency
/// fallback.
#[test]
fn the_unchecked_adapter_refunds_and_refuses_bad_currency() {
    let (app, _dir) = refund_state();
    let conn = app
        .state::<AppState>()
        .db_manager
        .open_store(STORE)
        .unwrap();
    let db = conn.lock().unwrap();

    let bad = [RefundLineArg {
        currency: "USDD".into(),
        ..refund_args().lines.into_iter().next().unwrap()
    }];
    let refused = run_process_refund_unchecked(&db, "sale-1", "r", None, "user-rf", &bad);
    assert!(
        matches!(refused, Err(AppError::Invalid(_))),
        "bad currency: {refused:?}"
    );

    let args = refund_args();
    let done = run_process_refund_unchecked(
        &db,
        "sale-1",
        "changed mind",
        Some("note"),
        "user-rf",
        &args.lines,
    )
    .unwrap();
    assert_eq!(done.total_minor, 700);
    let rows: i64 = db
        .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 1, "only the valid refund persisted");
}
