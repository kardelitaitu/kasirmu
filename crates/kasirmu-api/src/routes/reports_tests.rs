//! ADR-87 D3 daily-summary pins: `GET /api/v1/reports/daily`, the
//! first `SCOPE_LOCAL` operation.
//!
//! The contract under test: the route is registered ONLY on the
//! single-tenant (local) mount — a multi-tenant (cloud) mount answers
//! 404 exactly like an unknown path, authenticated or not, because
//! the underlying report queries are SQLite-only and carry no tenant
//! predicate. On the local mount it serves store-local daily revenue
//! plus the payment-method breakdown over a required, capped
//! `from`/`to` date range, gated by `reports:view` (non-PII; the
//! `dashboard` and `audit` presets already carry it).

use crate::auth;
use crate::read_tiers::{AUDIT_PRESET, DASHBOARD_PRESET};
use crate::{AppState, router};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

const DAILY: &str = "/api/v1/reports/daily?from=2026-07-10&to=2026-07-12";

struct Ctx {
    app: axum::Router,
    db: Arc<tokio::sync::Mutex<rusqlite::Connection>>,
}

/// Local mount: `AppState::test` declares `MountSurface::Loopback`, the
/// same declaration the desktop local API makes.
fn ctx() -> Ctx {
    let state = AppState::test(kasirmu_core::migrations::fresh_db());
    let db = state.db.clone();
    Ctx {
        app: router(state),
        db,
    }
}

/// Cloud surface: same router, `MountSurface::Cloud`.
fn cloud_ctx() -> Ctx {
    let mut state = AppState::test(kasirmu_core::migrations::fresh_db());
    state.surface = crate::mount::MountSurface::Cloud;
    let db = state.db.clone();
    Ctx {
        app: router(state),
        db,
    }
}

fn legacy_token() -> String {
    auth::create_token("legacy", Some(1), Some("org-a"), None)
        .expect("token mint")
        .token
}

fn scoped_token(permissions: &[&str]) -> String {
    let owned: Vec<String> = permissions.iter().map(|k| k.to_string()).collect();
    auth::create_token_full("scoped", Some(1), Some("org-a"), None, Some(&owned), None)
        .expect("token mint")
        .token
}

async fn get(app: &axum::Router, token: Option<&str>, uri: &str) -> (StatusCode, Value) {
    let mut builder = Request::builder().method("GET").uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let req = builder.body(Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

/// Seed a UTC+7 primary store with:
/// - a split-tender sale at 2026-07-09T17:30Z (2026-07-10 00:30
///   store-local — the tz-boundary case), cash 60_000 + qris 40_000;
/// - a cash sale later on store-local 2026-07-10, 50_000;
/// - a voided sale on 2026-07-10 that must not count;
/// - a refund-only store-local day 2026-07-11, refund 20_000;
/// - nothing on 2026-07-12 (no row — days are activity days only).
fn seed_store(db: &rusqlite::Connection) {
    db.execute(
        "INSERT INTO locations (id, name, timezone, is_primary)
         VALUES ('store-1', 'Store', '+07:00', 1)",
        [],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at) VALUES
            ('split-1', 100000, 'IDR', 1, 'completed', 'split', '2026-07-09T17:30:00.000Z'),
            ('cash-1', 50000, 'IDR', 1, 'completed', 'cash', '2026-07-10T03:00:00.000Z'),
            ('void-1', 999999, 'IDR', 1, 'voided', 'cash', '2026-07-10T04:00:00.000Z');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES
            ('split-1-cash', 'split-1', 'cash', 60000, 'IDR', '2026-07-09T17:30:00.000Z'),
            ('split-1-qris', 'split-1', 'qris', 40000, 'IDR', '2026-07-09T17:30:00.000Z'),
            ('cash-1-cash', 'cash-1', 'cash', 50000, 'IDR', '2026-07-10T03:00:00.000Z');
         INSERT INTO refunds (id, sale_id, total_minor, currency, processed_by, created_at) VALUES
            ('refund-1', 'split-1', 20000, 'IDR', 'cashier-1', '2026-07-11T02:00:00.000Z');",
    )
    .unwrap();
}

#[tokio::test]
async fn daily_summary_buckets_store_local_with_refund_only_day_and_split_legs() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_store(&db);
    }
    let token = scoped_token(&["reports:view"]);
    let (status, body) = get(&ctx.app, Some(&token), DAILY).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["from"], "2026-07-10", "{body}");
    assert_eq!(body["to"], "2026-07-12", "{body}");
    // The offset actually applied to bucketing, ±HH:MM.
    assert_eq!(body["utc_offset"], "+07:00", "{body}");

    let days = body["days"].as_array().expect("days array");
    assert_eq!(days.len(), 2, "activity days only, no 07-12 row: {body}");
    // 17:30Z on 07-09 is 00:30 store-local on 07-10: the split sale
    // buckets on 07-10, not on its UTC date.
    assert_eq!(days[0]["date"], "2026-07-10", "{body}");
    assert_eq!(days[0]["currency"], "IDR");
    assert_eq!(
        days[0]["total_minor"], 150000,
        "split + cash, void excluded"
    );
    assert_eq!(days[0]["sale_count"], 2);
    assert_eq!(days[0]["refund_minor"], 0);
    assert_eq!(days[0]["net_revenue_minor"], 150000);
    assert_eq!(days[0]["cogs_minor"], 0);
    assert_eq!(days[0]["gross_profit_minor"], 150000);
    assert_eq!(days[0]["gross_margin_percent"], 100.0);
    // Refund-only day still appears, with zero sales.
    assert_eq!(days[1]["date"], "2026-07-11", "{body}");
    assert_eq!(days[1]["total_minor"], 0);
    assert_eq!(days[1]["sale_count"], 0);
    assert_eq!(days[1]["refund_minor"], 20000);
    assert_eq!(days[1]["net_revenue_minor"], -20000);

    // Split tender decomposes per rail; no opaque `split` row.
    let methods = body["payment_methods"]
        .as_array()
        .expect("payment_methods array");
    assert_eq!(methods.len(), 2, "{body}");
    assert!(
        methods.iter().all(|m| m["payment_method"] != "split"),
        "{body}"
    );
    let cash = methods
        .iter()
        .find(|m| m["payment_method"] == "cash")
        .expect("cash row");
    assert_eq!(cash["currency"], "IDR");
    assert_eq!(
        cash["total_minor"], 110000,
        "60_000 split leg + 50_000 cash"
    );
    assert_eq!(cash["sale_count"], 2);
    let qris = methods
        .iter()
        .find(|m| m["payment_method"] == "qris")
        .expect("qris row");
    assert_eq!(qris["total_minor"], 40000);
    assert_eq!(qris["sale_count"], 1);
}

#[tokio::test]
async fn daily_summary_range_validation() {
    let ctx = ctx();
    let token = legacy_token();
    // Both bounds required.
    for uri in [
        "/api/v1/reports/daily",
        "/api/v1/reports/daily?from=2026-07-10",
        "/api/v1/reports/daily?to=2026-07-12",
        "/api/v1/reports/daily?from=&to=2026-07-12",
        "/api/v1/reports/daily?from=2026-07-10&to=",
        // Malformed / non-calendar dates.
        "/api/v1/reports/daily?from=2026-7-10&to=2026-07-12",
        "/api/v1/reports/daily?from=2026-02-30&to=2026-07-12",
        "/api/v1/reports/daily?from=2026-13-01&to=2026-07-12",
        "/api/v1/reports/daily?from=not-a-date&to=2026-07-12",
        // Inverted range.
        "/api/v1/reports/daily?from=2026-07-12&to=2026-07-10",
        // 367 days inclusive: over the 366-day cap.
        "/api/v1/reports/daily?from=2026-01-01&to=2027-01-02",
    ] {
        let (status, body) = get(&ctx.app, Some(&token), uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} -> {body}");
    }
    // Exactly 366 days inclusive is allowed (2026 is not a leap year).
    let (status, body) = get(
        &ctx.app,
        Some(&token),
        "/api/v1/reports/daily?from=2026-01-01&to=2027-01-01",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["days"].as_array().map(Vec::len), Some(0), "{body}");
}

#[tokio::test]
async fn daily_summary_gate_reports_view_presets_and_legacy() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_store(&db);
    }
    // Scoped token without reports:view: 403 naming the key.
    let denied = scoped_token(&["products:read"]);
    let (status, body) = get(&ctx.app, Some(&denied), DAILY).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "insufficient_scope", "{body}");
    assert_eq!(
        body["required"],
        serde_json::json!(["reports:view"]),
        "{body}"
    );

    // The presets that already carried reports:view now reach a route.
    for preset in [DASHBOARD_PRESET, AUDIT_PRESET] {
        let token = scoped_token(preset);
        let (status, body) = get(&ctx.app, Some(&token), DAILY).await;
        assert_eq!(status, StatusCode::OK, "preset {preset:?}: {body}");
    }
    // Legacy token: full read on the local mount.
    let (status, body) = get(&ctx.app, Some(&legacy_token()), DAILY).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // No token on the local mount: the route exists, so auth answers.
    let (status, _) = get(&ctx.app, None, DAILY).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn daily_summary_is_absent_on_the_cloud_mount() {
    let ctx = cloud_ctx();
    {
        let db = ctx.db.lock().await;
        seed_store(&db);
    }
    // Authenticated (legacy and correctly-scoped alike): 404, never
    // 503 — the route is not registered on the cloud surface.
    for token in [legacy_token(), scoped_token(&["reports:view"])] {
        let (status, body) = get(&ctx.app, Some(&token), DAILY).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }
    // Unauthenticated: also 404 (ADR-88 D5) — an operation the
    // surface subtracts answers like a route that does not exist,
    // credential or not, so nothing leaks its existence elsewhere.
    let (status, _) = get(&ctx.app, None, DAILY).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A repeated range bound is refused, never narrowed to one value:
/// `?from=2026-07-10&from=2026-07-11&to=...` used to keep only the
/// last `from`, silently reporting a shorter window than asked.
#[tokio::test]
async fn repeated_range_bounds_are_refused_not_narrowed() {
    let ctx = ctx();
    let token = legacy_token();
    for uri in [
        "/api/v1/reports/daily?from=2026-07-10&from=2026-07-11&to=2026-07-12",
        "/api/v1/reports/daily?from=2026-07-10&to=2026-07-12&to=2026-07-13",
    ] {
        let (status, body) = get(&ctx.app, Some(&token), uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} -> {body}");
    }
    let (status, body) = get(&ctx.app, Some(&token), DAILY).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}
