use super::*;
use kasirmu_bridge::reports::MAX_TOP_PRODUCTS;
use kasirmu_core::db::Store;
use kasirmu_core::permissions;
use kasirmu_core::session::SessionContext;

#[tokio::test]
async fn scoped_report_rejects_invalid_session() {
    let state = AppState::for_test();
    let result = kasirmu_bridge::reports::resolve_report_scope(
        &state.bridge_ctx(),
        "missing-token",
        permissions::REPORTS_VIEW,
    )
    .await
    .map_err(AppError::from);
    assert!(matches!(result, Err(AppError::InvalidSession)));
}

#[tokio::test]
async fn scoped_report_denies_user_without_reports_permission() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-custom', 'custom', 'hash', 'Custom', 'role-custom', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let state = AppState::for_test_with_conn(conn);
    state.session_store.write().unwrap().insert(
        "custom-token".into(),
        SessionContext::new(
            "user-custom".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = kasirmu_bridge::reports::resolve_report_scope(
        &state.bridge_ctx(),
        "custom-token",
        permissions::REPORTS_VIEW,
    )
    .await
    .map_err(AppError::from);
    assert!(matches!(result, Err(AppError::PermissionDenied(_))));
}

#[test]
fn top_product_limit_accepts_bounded_values() {
    assert!(kasirmu_bridge::reports::validate_top_product_limit(1).is_ok());
    assert!(kasirmu_bridge::reports::validate_top_product_limit(MAX_TOP_PRODUCTS).is_ok());
}

#[test]
fn top_product_limit_rejects_unbounded_values() {
    for limit in [0, -1, MAX_TOP_PRODUCTS + 1, i64::MAX] {
        assert!(kasirmu_bridge::reports::validate_top_product_limit(limit).is_err());
    }
}

// ── Stage1a: mobile door pins ────────────────────────────────────────
//
// `reports.rs` in this shell is a generated shim: every door delegates
// verbatim to `kasirmu_bridge::reports`, so there is no mobile-side
// aggregation to drift. What CAN drift is the shim itself — a swapped
// start/end, a dropped limit, the wrong permission on the export door,
// a session resolved against the wrong store — and none of the 25
// doors was invoked by any mobile test before this slice (the audit's
// 412 uncovered lines are exactly these bodies). The tests below drive
// every door through a Tauri mock app, first empty (owner ok / bogus
// token refused / view-vs-export not interchangeable), then over a
// seeded store where the money, currency, status and date-boundary
// semantics are observable end to end, so an argument swap in the
// generated shim fails here instead of shipping.

use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "owner-token";
const STAFF: &str = "staff-token";
const VIEW_ONLY: &str = "view-token";
const EXPORT_ONLY: &str = "export-token";
const OWNER_B: &str = "owner-b-token";
const DAY: &str = "2026-07-10";

fn custom_request(limit: Option<u32>) -> CustomReportRequest {
    CustomReportRequest {
        dataset: "sales".into(),
        columns: vec!["id".into(), "total_minor".into()],
        start_date: Some("2026-07-01".into()),
        end_date: Some("2026-07-31".into()),
        limit,
        offset: None,
    }
}

/// Mock app over a seeded global identity DB (owner / staff / view-only
/// / export-only sessions on store-a, plus an owner session on store-b)
/// with `store_a_sql` / `store_b_sql` applied to the two store DBs.
fn reports_app(
    store_a_sql: &str,
    store_b_sql: &str,
) -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        for (role, permission) in [
            ("role-view-only", permissions::REPORTS_VIEW),
            ("role-export-only", permissions::REPORTS_EXPORT),
        ] {
            conn.execute(
                "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
                 VALUES (?1, ?1, '', ?2, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
                rusqlite::params![role, format!("[\"{permission}\"]")],
            )
            .unwrap();
        }
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner',  'owner',  'hash', 'Owner',  'role-owner',       1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-staff',  'staff',  'hash', 'Staff',  'role-staff',       1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-view',   'view',   'hash', 'View',   'role-view-only',   1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-export', 'export', 'hash', 'Export', 'role-export-only', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    }
    let dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    for (store_id, sql) in [("store-a", store_a_sql), ("store-b", store_b_sql)] {
        if !sql.is_empty() {
            let conn = state.db_manager.open_store(store_id).unwrap();
            conn.lock().unwrap().execute_batch(sql).unwrap();
        }
    }
    for (token, user, role, store_id) in [
        (OWNER, "user-owner", "role-owner", "store-a"),
        (STAFF, "user-staff", "role-staff", "store-a"),
        (VIEW_ONLY, "user-view", "role-view-only", "store-a"),
        (EXPORT_ONLY, "user-export", "role-export-only", "store-a"),
        (OWNER_B, "user-owner", "role-owner", "store-b"),
    ] {
        state.session_store.write().unwrap().insert(
            token.into(),
            SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                store_id.into(),
                "instance-1".into(),
                "pos".into(),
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

#[tokio::test]
async fn stage1a_every_mobile_report_door_answers_empty_store_for_owner() {
    let (app, _dir) = reports_app("", "");
    let (s, e) = ("2026-01-01".to_string(), "2026-01-31".to_string());

    assert!(
        get_menu_engineering_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .rows
            .is_empty()
    );
    assert!(
        get_sale_line_margins_scoped(OWNER.into(), "no-sale".into(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_daily_revenue_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_weekly_revenue_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_monthly_revenue_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_top_products_scoped(
            OWNER.into(),
            s.clone(),
            e.clone(),
            10,
            "revenue".into(),
            app.state()
        )
        .await
        .unwrap()
        .is_empty()
    );
    assert!(
        get_category_popularity_scoped(OWNER.into(), 3, app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_category_popularity_trend_scoped(
            OWNER.into(),
            s.clone(),
            e.clone(),
            "daily".into(),
            3,
            app.state()
        )
        .await
        .unwrap()
        .is_empty()
    );
    assert!(
        get_category_forecast_scoped(
            OWNER.into(),
            s.clone(),
            e.clone(),
            "daily".into(),
            3,
            app.state()
        )
        .await
        .unwrap()
        .is_empty()
    );
    assert!(
        get_hourly_heatmap_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_low_stock_alerts_scoped(OWNER.into(), 5, app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_category_breakdown_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_piutang_collections_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_payment_method_breakdown_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_voided_sales_summary_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_voided_items_scoped(OWNER.into(), s.clone(), e.clone(), 10, app.state())
            .await
            .unwrap()
            .is_empty()
    );
    let basket = get_basket_size_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
        .await
        .unwrap();
    assert_eq!(basket.sale_count, 0);
    assert!(basket.avg_line_count.abs() < 1e-9);
    assert!(
        get_basket_size_trend_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    let split = get_customer_split_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
        .await
        .unwrap();
    assert_eq!((split.new_count, split.returning_count), (0, 0));
    let discounts = get_discounts_summary_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
        .await
        .unwrap();
    assert_eq!(discounts.sale_count, 0);
    assert!(discounts.share_percent.abs() < 1e-9);
    assert!(discounts.codes.is_empty());
    let turnover =
        get_inventory_turnover_scoped(OWNER.into(), s.clone(), e.clone(), "".into(), app.state())
            .await
            .unwrap();
    assert_eq!(turnover.units_sold, 0);
    assert_eq!(turnover.range_days, 31, "January range is inclusive");
    assert!(
        get_inventory_trend_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_table_turnover_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_hourly_occupancy_scoped(OWNER.into(), s, e, app.state())
            .await
            .unwrap()
            .is_empty()
    );
    let custom = build_custom_report_scoped(OWNER.into(), custom_request(Some(10)), app.state())
        .await
        .unwrap();
    assert_eq!(custom.columns, vec!["id", "total_minor"]);
    assert!(custom.rows.is_empty());
    assert!(!custom.truncated);
}

#[tokio::test]
async fn stage1a_every_mobile_report_door_refuses_bogus_session() {
    let (app, _dir) = reports_app("", "");
    let bad = "bogus-token".to_string();
    let (s, e) = ("2026-01-01".to_string(), "2026-01-31".to_string());
    macro_rules! refused {
        ($call:expr) => {
            assert!(
                matches!($call.await, Err(AppError::InvalidSession)),
                "door must refuse a bogus session"
            )
        };
    }
    refused!(get_menu_engineering_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_sale_line_margins_scoped(
        bad.clone(),
        "sale-1".into(),
        app.state()
    ));
    refused!(get_daily_revenue_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_weekly_revenue_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_monthly_revenue_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_top_products_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        10,
        "revenue".into(),
        app.state()
    ));
    refused!(get_category_popularity_scoped(bad.clone(), 3, app.state()));
    refused!(get_category_popularity_trend_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        "daily".into(),
        3,
        app.state()
    ));
    refused!(get_category_forecast_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        "daily".into(),
        3,
        app.state()
    ));
    refused!(get_hourly_heatmap_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_low_stock_alerts_scoped(bad.clone(), 5, app.state()));
    refused!(get_category_breakdown_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_piutang_collections_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_payment_method_breakdown_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_voided_sales_summary_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_voided_items_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        10,
        app.state()
    ));
    refused!(get_basket_size_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_basket_size_trend_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_customer_split_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_discounts_summary_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_inventory_turnover_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        "".into(),
        app.state()
    ));
    refused!(get_inventory_trend_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_table_turnover_scoped(
        bad.clone(),
        s.clone(),
        e.clone(),
        app.state()
    ));
    refused!(get_hourly_occupancy_scoped(bad.clone(), s, e, app.state()));
    refused!(build_custom_report_scoped(
        bad,
        custom_request(Some(10)),
        app.state()
    ));
}

#[tokio::test]
async fn stage1a_view_and_export_permissions_are_not_interchangeable() {
    let (app, _dir) = reports_app("", "");
    let (s, e) = ("2026-01-01".to_string(), "2026-01-31".to_string());

    // Staff holds neither permission.
    assert!(matches!(
        get_daily_revenue_scoped(STAFF.into(), s.clone(), e.clone(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        build_custom_report_scoped(STAFF.into(), custom_request(Some(10)), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    // View-only opens view doors but not the export door; export-only
    // is the mirror image. A permission swap in either shim/bridge
    // door flips exactly one of these four.
    assert!(
        get_daily_revenue_scoped(VIEW_ONLY.into(), s.clone(), e.clone(), app.state())
            .await
            .is_ok()
    );
    assert!(matches!(
        build_custom_report_scoped(VIEW_ONLY.into(), custom_request(Some(10)), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_daily_revenue_scoped(EXPORT_ONLY.into(), s, e, app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(
        build_custom_report_scoped(EXPORT_ONLY.into(), custom_request(Some(10)), app.state())
            .await
            .is_ok()
    );
}

/// One business day (2026-07-10) with a USD and an IDR completed sale,
/// voided sales in both currencies, completed sales the day before and
/// after, and a refund landing two days later. Store-b holds one huge
/// sale that must never leak into store-a's numbers.
const SEEDED_A: &str = "
    INSERT INTO customers (id, name, created_at, updated_at) VALUES
        ('cust-returning', 'Returning', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z'),
        ('cust-new', 'New', '2026-06-01T00:00:00.000Z', '2026-06-01T00:00:00.000Z');
    INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, customer_id, discount_percent, discount_label, created_at) VALUES
        ('s-before', 111,    'USD', 1, 'completed', 'cash', 'cust-returning', 0,  NULL,   '2026-07-09T09:00:00Z'),
        ('s-usd',    12000,  'USD', 2, 'completed', 'cash', 'cust-returning', 10, 'SAVE', '2026-07-10T09:00:00Z'),
        ('s-idr',    500000, 'IDR', 1, 'completed', 'cash', 'cust-new',       0,  NULL,   '2026-07-10T10:00:00Z'),
        ('s-void',   9999,   'USD', 1, 'voided',    'cash', NULL,             0,  NULL,   '2026-07-10T11:00:00Z'),
        ('s-void-idr', 777,  'IDR', 1, 'voided',    'cash', NULL,             0,  NULL,   '2026-07-10T12:00:00Z'),
        ('s-after',  222,    'USD', 1, 'completed', 'card', NULL,             0,  NULL,   '2026-07-11T09:00:00Z');
    INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
        ('l-usd',  's-usd',  'COFFEE', 2, 6000,   12000,  'USD', 0),
        ('l-idr',  's-idr',  'KOPI',   1, 500000, 500000, 'IDR', 0),
        ('l-void', 's-void', 'COFFEE', 3, 3333,   9999,   'USD', 0);
    INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at) VALUES
        ('rf-1', 's-usd', 6000, 'USD', 'user-owner', '2026-07-12T12:00:00Z');
";
const SEEDED_B: &str = "
    INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at) VALUES
        ('s-other-store', 42424242, 'USD', 1, 'completed', 'cash', '2026-07-10T09:00:00Z');
";

#[tokio::test]
async fn stage1a_seeded_day_money_currency_status_and_bounds() {
    let (app, _dir) = reports_app(SEEDED_A, SEEDED_B);
    let day = || (DAY.to_string(), DAY.to_string());

    // Single-day range is inclusive at both ends, completed-only, and
    // split per currency: voided money and the neighbouring days and
    // the other store's sale are all absent.
    let (s, e) = day();
    let mut daily = get_daily_revenue_scoped(OWNER.into(), s, e, app.state())
        .await
        .unwrap();
    daily.sort_by(|a, b| a.currency.cmp(&b.currency));
    assert_eq!(daily.len(), 2, "one row per currency: {daily:?}");
    assert_eq!(
        (
            daily[0].currency.as_str(),
            daily[0].total_minor,
            daily[0].sale_count
        ),
        ("IDR", 500_000, 1)
    );
    assert_eq!(
        (
            daily[1].currency.as_str(),
            daily[1].total_minor,
            daily[1].sale_count
        ),
        ("USD", 12_000, 1)
    );
    assert!(daily.iter().all(|r| r.date == DAY && r.refund_minor == 0));

    // The refund lands on its own day: a refund-only day still reports,
    // with negative net revenue rather than vanishing or wrapping.
    let refund_day = get_daily_revenue_scoped(
        OWNER.into(),
        "2026-07-12".into(),
        "2026-07-12".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(refund_day.len(), 1);
    assert_eq!(refund_day[0].total_minor, 0);
    assert_eq!(refund_day[0].refund_minor, 6_000);
    assert_eq!(refund_day[0].net_revenue_minor, -6_000);

    // Reversed and empty ranges answer empty, not an error and not the
    // swapped range (a start/end swap in the shim would resurrect rows).
    assert!(
        get_daily_revenue_scoped(
            OWNER.into(),
            "2026-07-11".into(),
            "2026-07-10".into(),
            app.state()
        )
        .await
        .unwrap()
        .is_empty()
    );
    assert!(
        get_daily_revenue_scoped(
            OWNER.into(),
            "2026-02-01".into(),
            "2026-02-28".into(),
            app.state()
        )
        .await
        .unwrap()
        .is_empty()
    );

    // Month bucket sums the same completed sales per currency.
    let monthly = get_monthly_revenue_scoped(
        OWNER.into(),
        "2026-07-01".into(),
        "2026-07-31".into(),
        app.state(),
    )
    .await
    .unwrap();
    let usd = monthly.iter().find(|r| r.currency == "USD").unwrap();
    assert_eq!((usd.total_minor, usd.sale_count), (12_333, 3));
    let idr = monthly.iter().find(|r| r.currency == "IDR").unwrap();
    assert_eq!((idr.total_minor, idr.sale_count), (500_000, 1));
    let weekly = get_weekly_revenue_scoped(
        OWNER.into(),
        "2026-07-01".into(),
        "2026-07-31".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(
        weekly
            .iter()
            .filter(|r| r.currency == "USD")
            .map(|r| r.total_minor)
            .sum::<i64>(),
        12_333
    );

    // Payment split is per tender AND currency; voided cash absent.
    let (s, e) = day();
    let mut pay = get_payment_method_breakdown_scoped(OWNER.into(), s, e, app.state())
        .await
        .unwrap();
    pay.sort_by(|a, b| a.currency.cmp(&b.currency));
    assert_eq!(pay.len(), 2);
    assert_eq!(
        (pay[0].currency.as_str(), pay[0].total_minor),
        ("IDR", 500_000)
    );
    assert_eq!(
        (pay[1].currency.as_str(), pay[1].total_minor),
        ("USD", 12_000)
    );
    assert!(
        pay.iter()
            .all(|r| r.payment_method == "cash" && r.sale_count == 1)
    );

    // Voided totals are their own report, per currency.
    let (s, e) = day();
    let mut voided = get_voided_sales_summary_scoped(OWNER.into(), s, e, app.state())
        .await
        .unwrap();
    voided.sort_by(|a, b| a.currency.cmp(&b.currency));
    assert_eq!(voided.len(), 2);
    assert_eq!(
        (
            voided[0].currency.as_str(),
            voided[0].void_count,
            voided[0].void_total_minor
        ),
        ("IDR", 1, 777)
    );
    assert_eq!(
        (
            voided[1].currency.as_str(),
            voided[1].void_count,
            voided[1].void_total_minor
        ),
        ("USD", 1, 9_999)
    );
    let (s, e) = day();
    let items = get_voided_items_scoped(OWNER.into(), s, e, 10, app.state())
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].name.as_str(), items[0].qty), ("COFFEE", 3));

    // Basket / customer split / discounts count completed sales only.
    let (s, e) = day();
    let basket = get_basket_size_scoped(OWNER.into(), s, e, app.state())
        .await
        .unwrap();
    assert_eq!(basket.sale_count, 2);
    assert!((basket.avg_line_count - 1.5).abs() < 1e-9);
    let (s, e) = day();
    let trend = get_basket_size_trend_scoped(OWNER.into(), s, e, app.state())
        .await
        .unwrap();
    assert_eq!(trend.len(), 1);
    assert_eq!(trend[0].sale_count, 2);
    let (s, e) = day();
    let split = get_customer_split_scoped(OWNER.into(), s, e, app.state())
        .await
        .unwrap();
    assert_eq!((split.new_count, split.returning_count), (1, 1));
    let (s, e) = day();
    let discounts = get_discounts_summary_scoped(OWNER.into(), s, e, app.state())
        .await
        .unwrap();
    assert_eq!(
        (discounts.sale_count, discounts.discounted_sale_count),
        (2, 1)
    );
    assert!((discounts.share_percent - 50.0).abs() < 1e-9);
    assert_eq!(discounts.codes.len(), 1);
    assert_eq!(discounts.codes[0].label, "SAVE");

    // Top products: per-currency rows, voided line excluded, the
    // limit argument really bounds the page.
    let (s, e) = day();
    let top = get_top_products_scoped(OWNER.into(), s, e, 10, "revenue".into(), app.state())
        .await
        .unwrap();
    assert_eq!(top.len(), 2, "one row per (sku, currency): {top:?}");
    let coffee = top.iter().find(|r| r.sku == "COFFEE").unwrap();
    assert_eq!(
        (
            coffee.currency.as_str(),
            coffee.total_qty,
            coffee.total_minor
        ),
        ("USD", 2, 12_000)
    );
    let (s, e) = day();
    let page = get_top_products_scoped(OWNER.into(), s, e, 1, "profit".into(), app.state())
        .await
        .unwrap();
    assert_eq!(page.len(), 1, "limit=1 must bound the result");

    // Menu engineering and margins read the same lines; margins are
    // documented status-unfiltered (the caller picks the sale).
    let (s, e) = day();
    let menu = get_menu_engineering_scoped(OWNER.into(), s, e, app.state())
        .await
        .unwrap();
    assert_eq!(menu.rows.len(), 2, "USD and IDR lines stay separate");
    let margins = get_sale_line_margins_scoped(OWNER.into(), "s-usd".into(), app.state())
        .await
        .unwrap();
    assert_eq!(margins.len(), 1);
    assert_eq!(
        (
            margins[0].qty,
            margins[0].line_total_minor,
            margins[0].margin_minor
        ),
        (2, 12_000, 12_000)
    );
    let void_margins = get_sale_line_margins_scoped(OWNER.into(), "s-void".into(), app.state())
        .await
        .unwrap();
    assert_eq!(
        void_margins.len(),
        1,
        "voided sale lines still report margins"
    );

    // Inventory doors count completed units only.
    let (s, e) = day();
    let turnover = get_inventory_turnover_scoped(OWNER.into(), s, e, "".into(), app.state())
        .await
        .unwrap();
    assert_eq!(turnover.units_sold, 3);
    assert_eq!(turnover.range_days, 1);
    let (s, e) = day();
    let inv_trend = get_inventory_trend_scoped(OWNER.into(), s, e, app.state())
        .await
        .unwrap();
    assert_eq!(inv_trend.len(), 1);
    assert_eq!(inv_trend[0].units_sold, 3);

    // Remaining seeded doors answer without leaking the voided rows.
    let (s, e) = day();
    assert!(
        !get_hourly_heatmap_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        !get_category_breakdown_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_piutang_collections_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_table_turnover_scoped(OWNER.into(), s.clone(), e.clone(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_hourly_occupancy_scoped(OWNER.into(), s, e, app.state())
            .await
            .unwrap()
            .is_empty()
    );

    // Cross-store: store-b's session sees only its own huge sale.
    let other = get_daily_revenue_scoped(OWNER_B.into(), DAY.into(), DAY.into(), app.state())
        .await
        .unwrap();
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].total_minor, 42_424_242);

    // Custom report forwards the request: limit bounds the page.
    let custom = build_custom_report_scoped(OWNER.into(), custom_request(Some(1)), app.state())
        .await
        .unwrap();
    assert_eq!(custom.columns, vec!["id", "total_minor"]);
    assert_eq!(custom.rows.len(), 1);
    assert!(custom.rows.iter().all(|r| r.len() == 2));
}

#[tokio::test]
async fn stage1a_bounds_are_refused_or_clamped_exactly_as_the_bridge_does() {
    let (app, _dir) = reports_app(SEEDED_A, "");
    let (s, e) = (DAY.to_string(), DAY.to_string());

    // Bounded doors validate BEFORE session resolution: even a bogus
    // token gets the bound refusal, not InvalidSession.
    for limit in [0, -1, MAX_TOP_PRODUCTS + 1, i64::MAX] {
        assert!(
            matches!(
                get_top_products_scoped(
                    "bogus".into(),
                    s.clone(),
                    e.clone(),
                    limit,
                    "revenue".into(),
                    app.state()
                )
                .await,
                Err(AppError::Invalid(_))
            ),
            "top-products limit {limit}"
        );
    }
    for order in ["", "quantity", "REVENUE", "revenue DESC"] {
        assert!(
            matches!(
                get_top_products_scoped(
                    "bogus".into(),
                    s.clone(),
                    e.clone(),
                    10,
                    order.into(),
                    app.state()
                )
                .await,
                Err(AppError::Invalid(_))
            ),
            "top-products order {order:?}"
        );
    }
    for top in [0, -1, i64::MAX] {
        assert!(
            matches!(
                get_category_popularity_scoped("bogus".into(), top, app.state()).await,
                Err(AppError::Invalid(_))
            ),
            "category top {top}"
        );
    }
    for (granularity, top) in [
        ("", 3),
        ("hourly", 3),
        ("daily", 0),
        ("weekly", -1),
        ("monthly", i64::MAX),
    ] {
        assert!(
            matches!(
                get_category_popularity_trend_scoped(
                    "bogus".into(),
                    s.clone(),
                    e.clone(),
                    granularity.into(),
                    top,
                    app.state()
                )
                .await,
                Err(AppError::Invalid(_))
            ),
            "trend {granularity:?}/{top}"
        );
        assert!(
            matches!(
                get_category_forecast_scoped(
                    "bogus".into(),
                    s.clone(),
                    e.clone(),
                    granularity.into(),
                    top,
                    app.state()
                )
                .await,
                Err(AppError::Invalid(_))
            ),
            "forecast {granularity:?}/{top}"
        );
    }

    // Voided-items is the inconsistent sibling: no bridge validation,
    // the core clamps the limit into 1..=100 instead of refusing.
    // Pinned as-is; flagged for the bridge lane in the slice report.
    for limit in [0, -1, i64::MIN, i64::MAX] {
        let rows = get_voided_items_scoped(OWNER.into(), s.clone(), e.clone(), limit, app.state())
            .await
            .unwrap();
        assert_eq!(
            rows.len(),
            1,
            "voided-items limit {limit} clamps, not refuses"
        );
    }
    // Low-stock threshold is likewise unbounded at the door.
    for threshold in [-1, i64::MIN, i64::MAX] {
        assert!(
            get_low_stock_alerts_scoped(OWNER.into(), threshold, app.state())
                .await
                .is_ok()
        );
    }

    // Malformed date bounds refuse after the gate (never silently
    // empty), whichever end is malformed.
    for (start, end) in [
        ("2026-13-01", DAY),
        (DAY, "2026-00-10"),
        ("10/07/2026", DAY),
        ("", DAY),
        (DAY, "2026-7-10"),
    ] {
        let result =
            get_daily_revenue_scoped(OWNER.into(), start.into(), end.into(), app.state()).await;
        assert!(
            matches!(result, Err(AppError::Core { .. })),
            "malformed bound {start:?}..{end:?} got {result:?}"
        );
    }
    // A digit-shaped impossible day passes the strict-format check and
    // simply matches nothing; turnover reports 0 range days for it.
    // Pinned as-is; flagged in the slice report.
    assert!(
        get_daily_revenue_scoped(
            OWNER.into(),
            "2026-02-31".into(),
            "2026-02-31".into(),
            app.state()
        )
        .await
        .unwrap()
        .is_empty()
    );
    let turnover = get_inventory_turnover_scoped(
        OWNER.into(),
        "2026-02-31".into(),
        "2026-02-31".into(),
        "".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(turnover.range_days, 0);
    // Reversed turnover range reports a negative day count today.
    let reversed = get_inventory_turnover_scoped(
        OWNER.into(),
        "2026-07-31".into(),
        "2026-07-01".into(),
        "".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(reversed.range_days, -29);
    assert_eq!(reversed.units_sold, 0);
}

#[tokio::test]
async fn stage1a_negative_and_overflowing_totals_do_not_wrap() {
    // A negative completed total reports as negative money.
    let (app, _dir) = reports_app(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at) VALUES
            ('s-neg', -500, 'USD', 1, 'completed', 'cash', '2026-07-10T09:00:00Z');",
        "",
    );
    let rows = get_daily_revenue_scoped(OWNER.into(), DAY.into(), DAY.into(), app.state())
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total_minor, -500);
    assert_eq!(rows[0].net_revenue_minor, -500);

    // Two i64::MAX totals overflow the SUM: the door refuses with a
    // core error instead of wrapping to a small or negative total.
    let (app, _dir) = reports_app(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at) VALUES
            ('s-max-1', 9223372036854775807, 'USD', 1, 'completed', 'cash', '2026-07-10T09:00:00Z'),
            ('s-max-2', 9223372036854775807, 'USD', 1, 'completed', 'cash', '2026-07-10T10:00:00Z');",
        "",
    );
    let result = get_daily_revenue_scoped(OWNER.into(), DAY.into(), DAY.into(), app.state()).await;
    assert!(
        matches!(result, Err(AppError::Core { .. })),
        "overflowing SUM must refuse, got {result:?}"
    );
}
