//! Door-level tests for the desktop analytics shims.
//!
//! The bridge owns the aggregation suite; what this file proves is
//! that both desktop doors resolve their session, enforce
//! `analytics:view` against a LIVE account, reach the store DB and
//! map the reply back across IPC. Staff analytics exposes per-person
//! sales money, so a holder trashed after login (`deleted_at` set,
//! `is_active` still 1) must not read it on a still-cached session.

use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-analytics-owner";
const STAFF: &str = "tok-analytics-staff";
const STORE: &str = "store-a";

fn analytics_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-an-owner', 'an-owner', 'hash', 'AN Owner', 'role-owner', 1,
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-an-staff', 'an-staff', 'hash', 'AN Staff', 'role-staff', 1,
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
            "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at) VALUES
                ('s1', 12000, 'USD', 1, 'completed', 'user-an-staff', '2026-07-10T09:00:00Z'),
                ('s2', 8000, 'USD', 1, 'completed', 'user-an-staff', '2026-07-10T14:00:00Z'),
                ('s3', 75000, 'IDR', 1, 'completed', 'user-an-staff', '2026-07-11T09:00:00Z'),
                ('s4', 99999, 'USD', 1, 'voided', 'user-an-staff', '2026-07-10T15:00:00Z');
             INSERT INTO shifts (id, user_id, opened_at, closed_at, status, total_sales_minor, created_at, updated_at) VALUES
                ('sh1', 'user-an-staff', '2026-07-10T08:00:00Z', '2026-07-10T16:00:00Z', 'closed', 20000, '2026-07-10T08:00:00Z', '2026-07-10T16:00:00Z'),
                ('sh2', 'user-an-staff', '2026-07-11T08:00:00Z', NULL, 'open', 0, '2026-07-11T08:00:00Z', '2026-07-11T08:00:00Z');",
        )
        .unwrap();
    }
    for (token, user, role) in [
        (OWNER, "user-an-owner", "role-owner"),
        (STAFF, "user-an-staff", "role-staff"),
    ] {
        state.session_store.write().unwrap().insert(
            token.to_string(),
            SessionContext::new(
                user.to_string(),
                role.to_string(),
                "term-an".to_string(),
                STORE.to_string(),
                "inst-an".to_string(),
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

/// Both desktop analytics doors under `token`, normalised to
/// `Result<(), AppError>` so one assertion shape covers both.
async fn both_doors(
    app: &tauri::App<tauri::test::MockRuntime>,
    token: &str,
) -> Vec<(&'static str, Result<(), AppError>)> {
    vec![
        (
            "get_staff_analytics_scoped",
            get_staff_analytics_scoped(
                token.into(),
                "2026-07-01".into(),
                "2026-07-31".into(),
                app.state(),
            )
            .await
            .map(|_| ()),
        ),
        (
            "get_staff_analytics_daily_scoped",
            get_staff_analytics_daily_scoped(
                token.into(),
                "user-an-staff".into(),
                "2026-07-01".into(),
                "2026-07-31".into(),
                app.state(),
            )
            .await
            .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn the_analytics_doors_summarise_and_series() {
    let (app, _dir) = analytics_state();

    let rows = get_staff_analytics_scoped(
        OWNER.into(),
        "2026-07-01".into(),
        "2026-07-31".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].user_id, "user-an-staff");
    assert_eq!(rows[0].display_name, "AN Staff");
    assert_eq!(rows[0].shift_count, 2);
    assert_eq!(rows[0].closed_shift_count, 1);
    assert_eq!(rows[0].shift_sales_minor, 20000);
    // The voided sale is excluded; currencies stay separate entries,
    // sorted by currency, never summed across units.
    assert_eq!(rows[0].sale_count, 3);
    let totals: Vec<(&str, i64, i64)> = rows[0]
        .sale_totals_by_currency
        .iter()
        .map(|t| (t.currency.as_str(), t.sale_count, t.sale_total_minor))
        .collect();
    assert_eq!(totals, vec![("IDR", 1, 75000), ("USD", 2, 20000)]);

    let daily = get_staff_analytics_daily_scoped(
        OWNER.into(),
        "user-an-staff".into(),
        "2026-07-01".into(),
        "2026-07-31".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(daily.len(), 2);
    assert_eq!(daily[0].day, "2026-07-10");
    assert_eq!(daily[0].sale_count, 2);
    assert_eq!(daily[0].sale_totals_by_currency.len(), 1);
    assert_eq!(daily[0].sale_totals_by_currency[0].currency, "USD");
    assert_eq!(daily[0].sale_totals_by_currency[0].sale_total_minor, 20000);
    assert_eq!(daily[0].shift_count, 1);
    assert_eq!(daily[0].shift_sales_minor, 20000);
    assert_eq!(daily[1].day, "2026-07-11");
    assert_eq!(daily[1].sale_count, 1);
    assert_eq!(daily[1].sale_totals_by_currency[0].currency, "IDR");
    assert_eq!(daily[1].sale_totals_by_currency[0].sale_total_minor, 75000);
    assert_eq!(daily[1].shift_count, 1);

    // An unknown staff id is an empty series, not an error.
    assert!(
        get_staff_analytics_daily_scoped(
            OWNER.into(),
            "user-ghost".into(),
            "2026-07-01".into(),
            "2026-07-31".into(),
            app.state(),
        )
        .await
        .unwrap()
        .is_empty()
    );
}

#[tokio::test]
async fn staff_role_cannot_view_analytics_on_either_door() {
    let (app, _dir) = analytics_state();
    for (door, result) in both_doors(&app, STAFF).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for role-staff without analytics:view: {result:?}"
        );
    }
}

#[tokio::test]
async fn both_analytics_doors_refuse_an_unknown_session() {
    let (app, _dir) = analytics_state();
    for (door, result) in both_doors(&app, "bogus-token").await {
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "{door} for an unknown token: {result:?}"
        );
    }
}

/// A holder trashed after login (deleted_at set, is_active still 1)
/// must not keep reading staff money on a live session: session
/// revalidation is windowed and skips the first resolve, so the door
/// gate itself has to read the live roster, not just `is_active`.
#[tokio::test]
async fn both_analytics_doors_refuse_a_trashed_but_active_holder() {
    let (app, _dir) = analytics_state();
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' WHERE id = 'user-an-owner'",
            [],
        )
        .unwrap();

    for (door, result) in both_doors(&app, OWNER).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a trashed-but-active holder: {result:?}"
        );
    }

    // Deactivated (restored from trash, is_active = 0) also refuses.
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = NULL, is_active = 0 WHERE id = 'user-an-owner'",
            [],
        )
        .unwrap();
    for (door, result) in both_doors(&app, OWNER).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a deactivated holder: {result:?}"
        );
    }

    // Live control: the same holder, restored, reads again.
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET is_active = 1 WHERE id = 'user-an-owner'",
            [],
        )
        .unwrap();
    for (door, result) in both_doors(&app, OWNER).await {
        assert!(result.is_ok(), "{door} for the restored holder: {result:?}");
    }
}

#[tokio::test]
async fn malformed_dates_refuse_and_inverted_range_is_empty() {
    let (app, _dir) = analytics_state();

    for (label, from, to) in [
        ("blank from", "", "2026-07-31"),
        ("blank to", "2026-07-01", ""),
        ("malformed", "31-07-2026", "2026-07-31"),
    ] {
        let summary =
            get_staff_analytics_scoped(OWNER.into(), from.into(), to.into(), app.state()).await;
        assert!(
            matches!(summary, Err(AppError::Core { .. })),
            "summary {label} must refuse as core validation: {summary:?}"
        );
        let daily = get_staff_analytics_daily_scoped(
            OWNER.into(),
            "user-an-staff".into(),
            from.into(),
            to.into(),
            app.state(),
        )
        .await;
        assert!(
            matches!(daily, Err(AppError::Core { .. })),
            "daily {label} must refuse as core validation: {daily:?}"
        );
    }

    // Inverted range matches nothing — empty, never the unfiltered table.
    assert!(
        get_staff_analytics_scoped(
            OWNER.into(),
            "2026-07-31".into(),
            "2026-07-01".into(),
            app.state(),
        )
        .await
        .unwrap()
        .is_empty()
    );
    assert!(
        get_staff_analytics_daily_scoped(
            OWNER.into(),
            "user-an-staff".into(),
            "2026-07-31".into(),
            "2026-07-01".into(),
            app.state(),
        )
        .await
        .unwrap()
        .is_empty()
    );
}
