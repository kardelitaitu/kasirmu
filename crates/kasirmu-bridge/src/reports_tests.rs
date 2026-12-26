//! Unit tests for the report command bodies (Wave-A test relocation: moved
//! out of `apps/desktop-client/src/commands/reports_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `reports.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the scoped report operations, the pure validators
//! and the `MAX_*` bounds exactly as the desktop sibling module did.
//!
//! Harness mapping: the desktop file built a Tauri mock app over
//! `AppState::for_test` / `AppState::for_test_with_conn` and swapped in a
//! temp-dir `StoreDatabaseManager`; here `TestBridge::new().with_conn(conn)`
//! supplies the same shape headlessly (the harness's own unique store
//! directory stands in for the temp dir, so `tempfile` is not needed), and
//! sessions are seeded into `tb.sessions()` before the context is used. The
//! scoped operations stay async - they are `pub async fn` in the bridge too -
//! so `#[tokio::test]` and `.await` are preserved; only the desktop wrapper's
//! `String` tokens became `&str` and the trailing state argument became
//! `&state.ctx()`.

use super::*;
use crate::testing::TestBridge;
use kasirmu_core::session::SessionContext;

/// Build a headless test bridge over a seeded global identity DB, with the
/// session pre-inserted - the bridge stand-in for the desktop helper that
/// assembled `AppState::for_test_with_conn` plus a temp-dir db_manager (the
/// harness ships its own unique-temp-dir per-store manager).
fn scoped_state(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
) -> TestBridge {
    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            store_id.into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    state
}

#[tokio::test]
async fn scoped_report_rejects_invalid_session() {
    let state = TestBridge::new();
    let result =
        resolve_report_scope(&state.ctx(), "missing-token", permissions::REPORTS_VIEW).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_report_denies_user_without_reports_permission() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-custom', 'custom', 'hash', 'Custom', 'role-custom', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let state = scoped_state(conn, "custom-token", "user-custom", "role-owner", "store-1");
    let result =
        resolve_report_scope(&state.ctx(), "custom-token", permissions::REPORTS_VIEW).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[test]
fn top_product_limit_accepts_bounded_values() {
    assert!(validate_top_product_limit(1).is_ok());
    assert!(validate_top_product_limit(MAX_TOP_PRODUCTS).is_ok());
}

#[test]
fn top_product_limit_rejects_unbounded_values() {
    for limit in [0, -1, MAX_TOP_PRODUCTS + 1, i64::MAX] {
        assert!(validate_top_product_limit(limit).is_err());
    }
}

#[test]
fn top_product_order_accepts_revenue_and_profit() {
    assert!(validate_top_product_order("revenue").is_ok());
    assert!(validate_top_product_order("profit").is_ok());
}

#[test]
fn top_product_order_rejects_unknown_values() {
    for bad in ["", "quantity", "margin", "revenue DESC"] {
        assert!(validate_top_product_order(bad).is_err());
    }
}

// ── validate_category_top ──────────────────────────────────────────

#[test]
fn category_top_accepts_bounded_values() {
    assert!(validate_category_top(1).is_ok());
    assert!(validate_category_top(MAX_CATEGORY_TOP).is_ok());
}

#[test]
fn category_top_rejects_unbounded_values() {
    for val in [0, -1, MAX_CATEGORY_TOP + 1] {
        assert!(validate_category_top(val).is_err());
    }
}

// ── validate_trend_args ────────────────────────────────────────────

#[test]
fn trend_args_accepts_valid_granularity_and_top() {
    for g in kasirmu_core::db::popularity::TREND_GRANULARITIES {
        assert!(validate_trend_args(g, 1).is_ok());
        assert!(validate_trend_args(g, MAX_TREND_CATEGORIES).is_ok());
    }
}

#[test]
fn trend_args_rejects_invalid_granularity() {
    assert!(validate_trend_args("invalid", 5).is_err());
    assert!(validate_trend_args("", 5).is_err());
}

#[test]
fn trend_args_rejects_unbounded_top_categories() {
    for val in [0, -1, MAX_TREND_CATEGORIES + 1] {
        assert!(validate_trend_args("daily", val).is_err());
    }
}

// ── resolve_report_scope edge cases ────────────────────────────────

#[tokio::test]
async fn scoped_report_rejects_empty_token() {
    let state = TestBridge::new();
    let result = resolve_report_scope(&state.ctx(), "", permissions::REPORTS_VIEW).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_report_returns_conn_for_valid_session() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-rpt', 'rpt', 'hash', 'Reporter', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let state = scoped_state(conn, "rpt-token", "user-rpt", "role-owner", "store-1");
    let result = resolve_report_scope(&state.ctx(), "rpt-token", permissions::REPORTS_VIEW).await;
    assert!(result.is_ok(), "valid session should resolve scope");
}

#[tokio::test]
async fn scoped_report_enforces_store_binding_against_scoped_assignment() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

    let conn = crate::testing::temp_conn();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        store
            .set_assignment(
                "user-owner",
                "role-owner",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-a".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    }

    let state = scoped_state(conn, "tok-b", "user-owner", "role-owner", "store-b");
    let result = resolve_report_scope(&state.ctx(), "tok-b", permissions::REPORTS_VIEW).await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "resolve_report_scope must refuse session targeting store outside assigned branch"
    );
}

// ── Helpers ───────────────────────────────────────────────────────

fn seed_owner(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn seed_staff(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

// ── Session validation for scoped report commands ─────────────────

#[tokio::test]
async fn daily_revenue_scoped_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result =
        get_daily_revenue_scoped(&state.ctx(), "bad-token", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn weekly_revenue_scoped_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result =
        get_weekly_revenue_scoped(&state.ctx(), "bad-token", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn monthly_revenue_scoped_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result =
        get_monthly_revenue_scoped(&state.ctx(), "bad-token", "2026-01-01", "2026-12-31").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Staff permission denial tests (staff has no REPORTS_VIEW) ─────

#[tokio::test]
async fn staff_denied_daily_revenue() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result = get_daily_revenue_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_weekly_revenue() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result = get_weekly_revenue_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_monthly_revenue() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result = get_monthly_revenue_scoped(&state.ctx(), "tok", "2026-01-01", "2026-12-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_top_products() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result = get_top_products_scoped(
        &state.ctx(),
        "tok",
        "2026-01-01",
        "2026-01-31",
        10,
        "revenue",
    )
    .await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_low_stock_alerts() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result = get_low_stock_alerts_scoped(&state.ctx(), "tok", 5).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_category_breakdown() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result =
        get_category_breakdown_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_payment_method_breakdown() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result =
        get_payment_method_breakdown_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// The piutang collections door exists so the report is REACHABLE, not just
// queryable in core. `Store::piutang_collections` had no caller above the crate
// before this: the query passed its unit tests and no screen could ask for it.
#[tokio::test]
async fn staff_denied_piutang_collections() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result =
        get_piutang_collections_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}
#[tokio::test]
async fn staff_denied_voided_sales_summary() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result =
        get_voided_sales_summary_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_basket_size() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result = get_basket_size_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_discounts_summary() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result =
        get_discounts_summary_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_inventory_turnover() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result = get_inventory_turnover_scoped(
        &state.ctx(),
        "tok",
        "2026-01-01",
        "2026-01-31",
        "loc-default",
    )
    .await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_table_turnover() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result = get_table_turnover_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_customer_split() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let state = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let result = get_customer_split_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── Owner empty-data reports (no sales → empty results) ──────────

#[tokio::test]
async fn owner_daily_revenue_empty_when_no_sales() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result = get_daily_revenue_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(result.is_ok(), "owner should access daily revenue");
}

#[tokio::test]
async fn owner_top_products_empty_when_no_sales() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result = get_top_products_scoped(
        &state.ctx(),
        "tok",
        "2026-01-01",
        "2026-01-31",
        10,
        "revenue",
    )
    .await;
    assert!(result.is_ok(), "owner should access top products");
}

#[tokio::test]
async fn owner_low_stock_alerts_empty_when_no_products() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result = get_low_stock_alerts_scoped(&state.ctx(), "tok", 5).await;
    assert!(result.is_ok(), "owner should access low stock alerts");
    assert!(result.unwrap().is_empty());
}

#[tokio::test]
async fn owner_category_breakdown_empty_when_no_sales() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result =
        get_category_breakdown_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(result.is_ok(), "owner should access category breakdown");
}

#[tokio::test]
async fn owner_weekly_revenue_empty_when_no_sales() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result = get_weekly_revenue_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(result.is_ok(), "owner should access weekly revenue");
}

#[tokio::test]
async fn owner_monthly_revenue_empty_when_no_sales() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result = get_monthly_revenue_scoped(&state.ctx(), "tok", "2026-01-01", "2026-12-31").await;
    assert!(result.is_ok(), "owner should access monthly revenue");
}

#[tokio::test]
async fn owner_payment_method_breakdown_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result =
        get_payment_method_breakdown_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(
        result.is_ok(),
        "owner should access payment method breakdown"
    );
}

#[tokio::test]
async fn owner_piutang_collections_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result =
        get_piutang_collections_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    let rows = result.expect("owner should access piutang collections");
    assert!(rows.is_empty(), "a fresh store has collected nothing");
}
#[tokio::test]
async fn owner_voided_sales_summary_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result =
        get_voided_sales_summary_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(result.is_ok(), "owner should access voided sales summary");
}

#[tokio::test]
async fn owner_basket_size_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result = get_basket_size_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(result.is_ok(), "owner should access basket size");
}

#[tokio::test]
async fn owner_discounts_summary_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result =
        get_discounts_summary_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(result.is_ok(), "owner should access discounts summary");
}

#[tokio::test]
async fn owner_inventory_turnover_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result = get_inventory_turnover_scoped(
        &state.ctx(),
        "tok",
        "2026-01-01",
        "2026-01-31",
        "loc-default",
    )
    .await;
    assert!(result.is_ok(), "owner should access inventory turnover");
}

#[tokio::test]
async fn owner_table_turnover_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result = get_table_turnover_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(result.is_ok(), "owner should access table turnover");
}

#[tokio::test]
async fn owner_customer_split_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let state = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let result = get_customer_split_scoped(&state.ctx(), "tok", "2026-01-01", "2026-01-31").await;
    assert!(result.is_ok(), "owner should access customer split");
}

// ── Slice 6: DTO validation sweep through the scoped commands ───────

#[tokio::test]
async fn slice6_scoped_report_commands_refuse_negative_and_overflow_bounds() {
    // Validation precedes session resolution on these doors, so a bogus
    // token still gets the Invalid bound refusal — pinning both the
    // refusal and the gate order.
    let state = TestBridge::new();
    let ctx = state.ctx();

    for limit in [0, -1, i64::MIN, MAX_TOP_PRODUCTS + 1, i64::MAX] {
        let err = get_top_products_scoped(
            &ctx,
            "bogus-token",
            "2026-07-01",
            "2026-07-31",
            limit,
            "revenue",
        )
        .await
        .expect_err("out-of-bound limit must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("top product limit")),
            "limit {limit} got {err:?}"
        );
    }
    for order in ["", " ", "quantity", "REVENUE"] {
        let err =
            get_top_products_scoped(&ctx, "bogus-token", "2026-07-01", "2026-07-31", 10, order)
                .await
                .expect_err("unknown order must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("top product order")),
            "order {order:?} got {err:?}"
        );
    }
    for top in [0, -1, i64::MIN, MAX_CATEGORY_TOP + 1] {
        let err = get_category_popularity_scoped(&ctx, "bogus-token", top)
            .await
            .expect_err("out-of-bound category top must be refused");
        assert!(
            matches!(err, BridgeError::Invalid(_)),
            "top {top} got {err:?}"
        );
    }
    for (granularity, top) in [
        ("", 5),
        ("hourly", 5),
        ("daily", 0),
        ("daily", -1),
        ("weekly", i64::MAX),
    ] {
        let err = get_category_popularity_trend_scoped(
            &ctx,
            "bogus-token",
            "2026-07-01",
            "2026-07-31",
            granularity,
            top,
        )
        .await
        .expect_err("invalid trend args must be refused");
        assert!(
            matches!(err, BridgeError::Invalid(_)),
            "granularity {granularity:?} top {top} got {err:?}"
        );
    }
}

// ── Slice 11: remaining scoped report doors ─────────────────────────

fn slice11_custom_request() -> kasirmu_core::export::CustomReportRequest {
    kasirmu_core::export::CustomReportRequest {
        dataset: "sales".into(),
        columns: vec!["id".into(), "total_minor".into()],
        start_date: Some("2026-01-01".into()),
        end_date: Some("2026-01-31".into()),
        limit: Some(10),
        offset: None,
    }
}

#[tokio::test]
async fn slice11_remaining_scoped_report_doors_refuse_invalid_session() {
    let state = TestBridge::new();
    let ctx = state.ctx();
    let bad = "slice11-bogus-token";
    let (start, end) = ("2026-01-01", "2026-01-31");

    assert!(matches!(
        get_menu_engineering_scoped(&ctx, bad, start, end).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_sale_line_margins_scoped(&ctx, bad, "sale-1").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_category_popularity_scoped(&ctx, bad, 3).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_category_popularity_trend_scoped(&ctx, bad, start, end, "daily", 3).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_category_forecast_scoped(&ctx, bad, start, end, "daily", 3).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_hourly_heatmap_scoped(&ctx, bad, start, end).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_voided_items_scoped(&ctx, bad, start, end, 10).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_basket_size_trend_scoped(&ctx, bad, start, end).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_inventory_trend_scoped(&ctx, bad, start, end).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_hourly_occupancy_scoped(&ctx, bad, start, end).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        build_custom_report_scoped(&ctx, bad, slice11_custom_request()).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn slice11_remaining_scoped_report_doors_require_reports_view_exactly() {
    let state = TestBridge::new();
    let view = state.token_granting(permissions::REPORTS_VIEW).await;
    // Export-only is the gate-swap control: if a view door swapped
    // to reports:export, this token would pass and the view token
    // would start refusing.
    let export = state.token_granting(permissions::REPORTS_EXPORT).await;
    let ctx = state.ctx();
    let (start, end) = ("2026-01-01", "2026-01-31");

    // Denied without reports:view.
    assert!(matches!(
        get_menu_engineering_scoped(&ctx, &export, start, end).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_sale_line_margins_scoped(&ctx, &export, "sale-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_category_popularity_scoped(&ctx, &export, 3).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_category_popularity_trend_scoped(&ctx, &export, start, end, "daily", 3).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_category_forecast_scoped(&ctx, &export, start, end, "daily", 3).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_hourly_heatmap_scoped(&ctx, &export, start, end).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_voided_items_scoped(&ctx, &export, start, end, 10).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_basket_size_trend_scoped(&ctx, &export, start, end).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_inventory_trend_scoped(&ctx, &export, start, end).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_hourly_occupancy_scoped(&ctx, &export, start, end).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // The same doors answer (empty store) with reports:view.
    assert!(
        get_menu_engineering_scoped(&ctx, &view, start, end)
            .await
            .is_ok()
    );
    assert!(
        get_sale_line_margins_scoped(&ctx, &view, "sale-ghost")
            .await
            .unwrap()
            .is_empty(),
        "margins for an unknown sale are empty, not an error"
    );
    assert!(
        get_category_popularity_scoped(&ctx, &view, 3)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_category_popularity_trend_scoped(&ctx, &view, start, end, "weekly", 3)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_category_forecast_scoped(&ctx, &view, start, end, "monthly", 3)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_hourly_heatmap_scoped(&ctx, &view, start, end)
            .await
            .is_ok()
    );
    assert!(
        get_voided_items_scoped(&ctx, &view, start, end, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_basket_size_trend_scoped(&ctx, &view, start, end)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_inventory_trend_scoped(&ctx, &view, start, end)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_hourly_occupancy_scoped(&ctx, &view, start, end)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn slice11_custom_report_requires_export_not_view_and_validates() {
    let state = TestBridge::new();
    let view = state.token_granting(permissions::REPORTS_VIEW).await;
    let export = state.token_granting(permissions::REPORTS_EXPORT).await;
    let ctx = state.ctx();

    // The custom builder exposes customer/staff datasets, so view
    // alone refuses even for a well-formed request.
    assert!(matches!(
        build_custom_report_scoped(&ctx, &view, slice11_custom_request()).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    let report = build_custom_report_scoped(&ctx, &export, slice11_custom_request())
        .await
        .unwrap();
    assert_eq!(report.columns, vec!["id", "total_minor"]);
    assert!(report.rows.is_empty(), "fresh store has no sales");
    assert!(!report.truncated);

    // Duplicate columns collapse; no columns is an empty grid.
    let mut dup = slice11_custom_request();
    dup.columns = vec!["id".into(), "id".into()];
    let report = build_custom_report_scoped(&ctx, &export, dup)
        .await
        .unwrap();
    assert_eq!(report.columns, vec!["id"]);
    let mut none = slice11_custom_request();
    none.columns = vec![];
    let report = build_custom_report_scoped(&ctx, &export, none)
        .await
        .unwrap();
    assert!(report.columns.is_empty() && report.rows.is_empty());

    // Validation refusals past the gate: unknown dataset, unknown
    // column (never silently dropped), malformed date bound.
    let mut bad_dataset = slice11_custom_request();
    bad_dataset.dataset = "secrets".into();
    let mut bad_column = slice11_custom_request();
    bad_column.columns = vec!["id".into(), "pin_hash".into()];
    let mut bad_date = slice11_custom_request();
    bad_date.start_date = Some("2026-13-01".into());
    for (label, request) in [
        ("unknown dataset", bad_dataset),
        ("unknown column", bad_column),
        ("bad date", bad_date),
    ] {
        let err = build_custom_report_scoped(&ctx, &export, request)
            .await
            .expect_err("invalid custom report must refuse");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "{label} must refuse on validation, got {err:?}"
        );
    }
    // Gate precedes validation: view + garbage is still a denial.
    let mut garbage = slice11_custom_request();
    garbage.dataset = "secrets".into();
    assert!(matches!(
        build_custom_report_scoped(&ctx, &view, garbage).await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn slice11_forecast_validation_precedes_session() {
    let state = TestBridge::new();
    let ctx = state.ctx();

    // Like the trend door (slice 6), forecast bounds are checked
    // before the session, so a bogus token still gets Invalid.
    for (granularity, top) in [
        ("", 3),
        ("hourly", 3),
        ("DAILY", 3),
        ("daily", 0),
        ("daily", -1),
        ("weekly", MAX_TREND_CATEGORIES + 1),
        ("monthly", i64::MAX),
    ] {
        let err = get_category_forecast_scoped(
            &ctx,
            "bogus-token",
            "2026-01-01",
            "2026-01-31",
            granularity,
            top,
        )
        .await
        .expect_err("invalid forecast args must refuse");
        assert!(
            matches!(err, BridgeError::Invalid(_)),
            "granularity {granularity:?} top {top} got {err:?}"
        );
    }
    // Valid bounds reach the session gate.
    assert!(matches!(
        get_category_forecast_scoped(&ctx, "bogus-token", "2026-01-01", "2026-01-31", "daily", 3)
            .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_category_popularity_scoped(&ctx, "bogus-token", MAX_CATEGORY_TOP).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn slice11_scoped_reports_refuse_malformed_date_bounds_after_gate() {
    let state = TestBridge::new();
    let view = state.token_granting(permissions::REPORTS_VIEW).await;
    let export = state.token_granting(permissions::REPORTS_EXPORT).await;
    let ctx = state.ctx();

    // A malformed bound must refuse, not silently match nothing and
    // report an empty period as fact.
    for bad in ["2026-13-01", "2026-01-32", "2026-1-01", "not-a-date", ""] {
        let err = get_daily_revenue_scoped(&ctx, &view, bad, "2026-01-31")
            .await
            .expect_err("malformed start date must refuse");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "start {bad:?} got {err:?}"
        );
        let err = get_daily_revenue_scoped(&ctx, &view, "2026-01-01", bad)
            .await
            .expect_err("malformed end date must refuse");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "end {bad:?} got {err:?}"
        );
    }
    // Other date-bounded doors share the refusal.
    assert!(
        get_basket_size_trend_scoped(&ctx, &view, "2026-02-32", "2026-03-01")
            .await
            .is_err()
    );
    assert!(
        get_inventory_trend_scoped(&ctx, &view, "2026-01-01", "31-01-2026")
            .await
            .is_err()
    );
    // Gate precedes the date check.
    assert!(matches!(
        get_daily_revenue_scoped(&ctx, &export, "not-a-date", "2026-01-31").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    // Control: the same door answers for a well-formed range.
    assert!(
        get_daily_revenue_scoped(&ctx, &view, "2026-01-01", "2026-01-31")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn slice11_global_report_doors_empty_and_validation() {
    let state = TestBridge::new();
    let ctx = state.ctx();
    let (start, end) = ("2026-01-01", "2026-01-31");

    // The deprecated global-DB variants still answer on an empty DB.
    assert!(get_menu_engineering(&ctx, start, end).await.is_ok());
    assert!(
        get_daily_revenue(&ctx, start, end)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_weekly_revenue(&ctx, start, end)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_monthly_revenue(&ctx, start, "2026-12-31")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_top_products(&ctx, start, end, 10, "revenue")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        get_top_products(&ctx, start, end, 10, "profit")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(get_hourly_heatmap(&ctx, start, end).await.is_ok());
    assert!(get_low_stock_alerts(&ctx, 5).await.unwrap().is_empty());
    assert!(
        get_category_breakdown(&ctx, start, end)
            .await
            .unwrap()
            .is_empty()
    );

    // The global top-products door validates the ranking key (but,
    // unlike the scoped door, carries no limit bound of its own).
    for order in ["", "quantity", "REVENUE", "revenue DESC"] {
        let err = get_top_products(&ctx, start, end, 10, order)
            .await
            .expect_err("unknown order must refuse");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("top product order")),
            "order {order:?} got {err:?}"
        );
    }
}
