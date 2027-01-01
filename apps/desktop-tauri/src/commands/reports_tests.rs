//! Desktop reports shim tests — every `_scoped` door in `reports.rs`.
//!
//! `reports.rs` is generated from `scripts/shell-shims/manifest.json`; its 25
//! bodies are one-line delegations to `kasirmu_bridge::reports`. Nothing called
//! any of them, so the whole module measured dark (234 lines) while the bridge
//! behind it was well covered — the classic generated-shim blind spot. These
//! cases drive the REAL commands through a mock Tauri app against a provisioned
//! store, so the wiring each shim exists for (session token, permission, scope,
//! argument order) is exercised rather than assumed.
//!
//! One 25-call case rather than 25 cases on purpose: the shims have no
//! behaviour of their own to distinguish, and a single provisioned fixture
//! keeps the setup cost paid once. The assertions that matter are the labels on
//! the failure — a refusal names the door that refused.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::permissions;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const REPORTS_TOKEN: &str = "tok-reports-shim";
const STORE: &str = "store-a";
const START: &str = "2026-07-01";
const END: &str = "2026-07-31";

/// A provisioned global db plus one provisioned store db, and a session whose
/// role holds both report permissions.
fn reports_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-reports', 'Reports', 'Both report doors',
                   '["reports:view","reports:export"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-reports', 'reports', 'hash-not-a-real-pin', 'Reports',
                   'role-reports', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    state.session_store.write().unwrap().insert(
        REPORTS_TOKEN.into(),
        SessionContext::new(
            "user-reports".into(),
            "role-reports".into(),
            "terminal-1".into(),
            STORE.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

#[tokio::test]
async fn every_reports_shim_delegates_to_the_bridge_and_answers() {
    let (state, _temp_dir) = reports_state();
    let app = mock_app(state);
    let t = REPORTS_TOKEN.to_string();

    ok(
        "get_menu_engineering_scoped",
        get_menu_engineering_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_sale_line_margins_scoped",
        get_sale_line_margins_scoped(t.clone(), "sale-1".into(), app.state()).await,
    );
    ok(
        "get_daily_revenue_scoped",
        get_daily_revenue_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_weekly_revenue_scoped",
        get_weekly_revenue_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_monthly_revenue_scoped",
        get_monthly_revenue_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_top_products_scoped",
        get_top_products_scoped(
            t.clone(),
            START.into(),
            END.into(),
            5,
            "revenue".into(),
            app.state(),
        )
        .await,
    );
    ok(
        "get_category_popularity_scoped",
        get_category_popularity_scoped(t.clone(), 3, app.state()).await,
    );
    ok(
        "get_category_popularity_trend_scoped",
        get_category_popularity_trend_scoped(
            t.clone(),
            START.into(),
            END.into(),
            "daily".into(),
            3,
            app.state(),
        )
        .await,
    );
    ok(
        "get_category_forecast_scoped",
        get_category_forecast_scoped(
            t.clone(),
            START.into(),
            END.into(),
            "daily".into(),
            3,
            app.state(),
        )
        .await,
    );
    ok(
        "get_hourly_heatmap_scoped",
        get_hourly_heatmap_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_low_stock_alerts_scoped",
        get_low_stock_alerts_scoped(t.clone(), 5, app.state()).await,
    );
    ok(
        "get_category_breakdown_scoped",
        get_category_breakdown_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_piutang_collections_scoped",
        get_piutang_collections_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_payment_method_breakdown_scoped",
        get_payment_method_breakdown_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_voided_sales_summary_scoped",
        get_voided_sales_summary_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_voided_items_scoped",
        get_voided_items_scoped(t.clone(), START.into(), END.into(), 5, app.state()).await,
    );
    ok(
        "get_basket_size_scoped",
        get_basket_size_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_basket_size_trend_scoped",
        get_basket_size_trend_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_customer_split_scoped",
        get_customer_split_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_discounts_summary_scoped",
        get_discounts_summary_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_inventory_turnover_scoped",
        get_inventory_turnover_scoped(
            t.clone(),
            START.into(),
            END.into(),
            String::default(),
            app.state(),
        )
        .await,
    );
    ok(
        "get_inventory_trend_scoped",
        get_inventory_trend_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_table_turnover_scoped",
        get_table_turnover_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "get_hourly_occupancy_scoped",
        get_hourly_occupancy_scoped(t.clone(), START.into(), END.into(), app.state()).await,
    );
    ok(
        "build_custom_report_scoped",
        build_custom_report_scoped(
            t.clone(),
            CustomReportRequest {
                dataset: "sales".into(),
                columns: Vec::new(),
                start_date: Some(START.into()),
                end_date: Some(END.into()),
                limit: Some(10),
                offset: None,
            },
            app.state(),
        )
        .await,
    );
}

/// The `reports:export` door is the one the custom builder stands behind: a
/// session holding only `reports:view` must be REFUSED, and the refusal must
/// name the permission rather than the key or the data.
#[tokio::test]
async fn the_custom_report_door_requires_reports_export_not_merely_view() {
    let (state, _temp_dir) = reports_state();
    {
        let db = state.db.lock().await;
        db.execute_batch(
            r#"UPDATE roles SET permissions = '["reports:view"]' WHERE id = 'role-reports';"#,
        )
        .unwrap();
    }
    let app = mock_app(state);
    let denied = build_custom_report_scoped(
        REPORTS_TOKEN.into(),
        CustomReportRequest {
            dataset: "sales".into(),
            columns: Vec::new(),
            start_date: None,
            end_date: None,
            limit: Some(5),
            offset: None,
        },
        app.state(),
    )
    .await;
    let message = format!("{denied:?}");
    assert!(
        message.contains("reports:export"),
        "the refusal must name the permission it wanted: {message}"
    );
}

#[tokio::test]
async fn the_scope_adapter_opens_the_session_store_and_enforces_the_permission_it_is_given() {
    let (state, _temp) = reports_state();
    let app = mock_app(state);
    let state = app.state::<AppState>();

    // A permitted session gets the SESSION store's connection, not the global
    // one: a store table answers on it.
    let scoped = resolve_report_scope(state.inner(), REPORTS_TOKEN, permissions::REPORTS_VIEW)
        .await
        .expect("the reports role may view");
    let rows: i64 = scoped
        .lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .expect("the arc is the store database");
    assert_eq!(rows, 0, "a provisioned store starts with no sales");

    // The permission argument is honoured as given: a key the role does not
    // hold is refused through the same adapter.
    let denied =
        resolve_report_scope(state.inner(), REPORTS_TOKEN, permissions::SETTINGS_EDIT).await;
    assert!(
        matches!(denied, Err(AppError::PermissionDenied(_))),
        "{denied:?}"
    );

    let ghost = resolve_report_scope(state.inner(), "ghost-token", permissions::REPORTS_VIEW).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}
