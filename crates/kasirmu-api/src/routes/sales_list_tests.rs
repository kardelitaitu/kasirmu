//! ADR-87 D1 list-surface pins: `GET /api/v1/sales` and
//! `GET /api/v1/refunds` over the SQLite arm (the Postgres twins are
//! pinned in `pg::sales_list_tests` / `pg::refunds_tests`).
//!
//! The contract under test: keyset paging over the frozen
//! `(updated_at, id)` tuple for sales and `(created_at, id)` for
//! refunds (refunds carry no `updated_at` and no status — they are
//! append-only, so `created_at` is the only timestamp that exists),
//! `[since, until)` windows, raw stored sale status at the boundary,
//! tenant isolation on headers AND lines, and the `sales:view` gate.

use crate::auth;
use crate::{AppState, router};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

const TENANT_A: &str = "org-a";
const TENANT_B: &str = "org-b";

struct Ctx {
    app: axum::Router,
    db: Arc<tokio::sync::Mutex<rusqlite::Connection>>,
}

fn ctx() -> Ctx {
    let state = AppState::test(kasirmu_core::migrations::fresh_db());
    let db = state.db.clone();
    Ctx {
        app: router(state),
        db,
    }
}

fn legacy_token(tenant: &str) -> String {
    auth::create_token("legacy", Some(1), Some(tenant), None)
        .expect("token mint")
        .token
}

fn scoped_token(tenant: &str, permissions: &[&str]) -> String {
    let owned: Vec<String> = permissions.iter().map(|k| k.to_string()).collect();
    auth::create_token_full("scoped", Some(1), Some(tenant), None, Some(&owned), None)
        .expect("token mint")
        .token
}

async fn get(app: &axum::Router, token: &str, uri: &str) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

/// Seed one sale header plus one line. `status` may be a value the
/// domain enum does not model (`refunded`, or an unknown label a
/// future writer stored): the CHECK constraint is bypassed for the
/// seed only, simulating a row this build did not write.
fn seed_sale(db: &rusqlite::Connection, tenant: &str, id: &str, status: &str, updated_at: &str) {
    db.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    db.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id,
                            created_at, updated_at, subtotal_minor, tax_total_minor,
                            customer_id, version, tenant_id, tip_minor, service_charge_minor)
         VALUES (?1, 1000, 'IDR', 1, ?2, 'cash', 1000, 0, NULL, 'cashier-1',
                 ?3, ?3, 1000, 0, NULL, 1, ?4, 0, 0)",
        rusqlite::params![id, status, updated_at, tenant],
    )
    .unwrap();
    db.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    db.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency,
                                 line_position, tax_minor, tenant_id)
         VALUES (?1, ?2, 'SKU-1', 1, 1000, 1000, 'IDR', 1, 0, ?3)",
        rusqlite::params![format!("{id}-line"), id, tenant],
    )
    .unwrap();
}

fn seed_refund(db: &rusqlite::Connection, tenant: &str, id: &str, sale_id: &str, created_at: &str) {
    db.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note,
                              processed_by, created_at, tenant_id)
         VALUES (?1, ?2, 500, 'IDR', 'damaged', 'note', 'cashier-1', ?3, ?4)",
        rusqlite::params![id, sale_id, created_at, tenant],
    )
    .unwrap();
    db.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor,
                                   line_minor, currency, created_at)
         VALUES (?1, ?2, ?3, 'SKU-1', 1, 500, 500, 'IDR', ?4)",
        rusqlite::params![
            format!("{id}-line"),
            id,
            format!("{sale_id}-line"),
            created_at
        ],
    )
    .unwrap();
}

fn ids(page: &Value, key: &str) -> Vec<String> {
    page[key]
        .as_array()
        .unwrap_or_else(|| panic!("{key} must be an array: {page}"))
        .iter()
        .map(|row| row["id"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[tokio::test]
async fn sales_list_pages_by_updated_at_then_id_without_dup_or_gap() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        // Same-millisecond tie: id breaks it, deterministically.
        seed_sale(
            &db,
            TENANT_A,
            "sale-b",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
        seed_sale(
            &db,
            TENANT_A,
            "sale-a",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
        seed_sale(
            &db,
            TENANT_A,
            "sale-c",
            "active",
            "2026-01-01T00:00:01.000Z",
        );
        seed_sale(
            &db,
            TENANT_B,
            "sale-other",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
    }
    let token = legacy_token(TENANT_A);

    let (status, page1) = get(&ctx.app, &token, "/api/v1/sales?limit=2").await;
    assert_eq!(status, StatusCode::OK, "{page1}");
    assert_eq!(ids(&page1, "sales"), ["sale-a", "sale-b"]);
    assert_eq!(page1["has_more"], true);
    let cursor = page1["next_after"].as_str().expect("cursor").to_string();
    assert_ne!(cursor, "sale-b", "cursor must be opaque, not a bare id");

    let (status, page2) = get(
        &ctx.app,
        &token,
        &format!("/api/v1/sales?limit=2&after={cursor}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page2}");
    assert_eq!(ids(&page2, "sales"), ["sale-c"]);
    assert_eq!(page2["has_more"], false);
    assert!(page2["next_after"].is_null());

    // Lines ride along, tenant-scoped.
    assert_eq!(page1["sales"][0]["lines"][0]["sku"], "SKU-1");
    assert_eq!(page1["sales"][0]["payment_method"], "cash");
    assert_eq!(page1["sales"][0]["user_id"], "cashier-1");
    assert!(page1["sales"][0].get("customer_id").is_some());
}

#[tokio::test]
async fn sales_list_window_is_since_inclusive_until_exclusive_and_status_filters_raw() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_sale(
            &db,
            TENANT_A,
            "s-before",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
        seed_sale(
            &db,
            TENANT_A,
            "s-since",
            "refunded",
            "2026-01-02T00:00:00.000Z",
        );
        seed_sale(
            &db,
            TENANT_A,
            "s-mid",
            "future-state",
            "2026-01-03T00:00:00.000Z",
        );
        seed_sale(
            &db,
            TENANT_A,
            "s-until",
            "completed",
            "2026-01-04T00:00:00.000Z",
        );
    }
    let token = legacy_token(TENANT_A);

    let (status, page) = get(
        &ctx.app,
        &token,
        "/api/v1/sales?since=2026-01-02T00:00:00Z&until=2026-01-04T00:00:00Z",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(ids(&page, "sales"), ["s-since", "s-mid"]);
    // Raw stored status: never remapped to pending.
    assert_eq!(page["sales"][0]["status"], "refunded");
    assert_eq!(page["sales"][1]["status"], "future-state");

    let (status, page) = get(
        &ctx.app,
        &token,
        "/api/v1/sales?status=refunded,future-state",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(ids(&page, "sales"), ["s-since", "s-mid"]);

    // Get-by-id shares the raw-status DTO.
    let (status, one) = get(&ctx.app, &token, "/api/v1/sales/s-mid").await;
    assert_eq!(status, StatusCode::OK, "{one}");
    assert_eq!(one["status"], "future-state");
    let (status, one) = get(&ctx.app, &token, "/api/v1/sales/s-since").await;
    assert_eq!(status, StatusCode::OK, "{one}");
    assert_eq!(one["status"], "refunded");
}

#[tokio::test]
async fn sales_list_rejects_malformed_query_and_clamps_limit() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_sale(
            &db,
            TENANT_A,
            "s-1",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
        seed_sale(
            &db,
            TENANT_A,
            "s-2",
            "completed",
            "2026-01-01T00:00:01.000Z",
        );
    }
    let token = legacy_token(TENANT_A);
    for uri in [
        "/api/v1/sales?after=not-a-cursor",
        "/api/v1/sales?after=",
        "/api/v1/sales?since=yesterday",
        "/api/v1/sales?until=2026-13-01T00:00:00Z",
        "/api/v1/sales?limit=abc",
        "/api/v1/sales?limit=1.5",
        "/api/v1/sales?status=",
        "/api/v1/sales?status=completed,,active",
        "/api/v1/sales?since=2026-01-02T00:00:00Z&until=2026-01-01T00:00:00Z",
    ] {
        let (status, body) = get(&ctx.app, &token, uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} -> {body}");
    }
    // Clamp, not reject: 0 -> 1 row, huge -> everything (<= 500).
    let (status, page) = get(&ctx.app, &token, "/api/v1/sales?limit=0").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(ids(&page, "sales"), ["s-1"]);
    assert_eq!(page["has_more"], true);
    let (status, page) = get(&ctx.app, &token, "/api/v1/sales?limit=99999").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(ids(&page, "sales"), ["s-1", "s-2"]);
}

#[tokio::test]
async fn sales_and_refunds_lists_require_sales_view_for_scoped_tokens() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_sale(
            &db,
            TENANT_A,
            "s-1",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
        seed_refund(&db, TENANT_A, "r-1", "s-1", "2026-01-02T00:00:00.000Z");
    }
    let denied = scoped_token(TENANT_A, &["products:read"]);
    for uri in ["/api/v1/sales", "/api/v1/refunds"] {
        let (status, body) = get(&ctx.app, &denied, uri).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri} -> {body}");
        assert_eq!(body["error"], "insufficient_scope");
    }
    let allowed = scoped_token(TENANT_A, &["sales:view"]);
    for uri in ["/api/v1/sales", "/api/v1/refunds"] {
        let (status, body) = get(&ctx.app, &allowed, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri} -> {body}");
    }
    // Legacy (unscoped) token keeps full read.
    let legacy = legacy_token(TENANT_A);
    let (status, _) = get(&ctx.app, &legacy, "/api/v1/refunds").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn refunds_list_pages_by_created_at_then_id_and_isolates_tenant() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_sale(
            &db,
            TENANT_A,
            "s-a",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
        seed_sale(
            &db,
            TENANT_B,
            "s-b",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
        seed_refund(&db, TENANT_A, "r-b", "s-a", "2026-01-02T00:00:00.000Z");
        seed_refund(&db, TENANT_A, "r-a", "s-a", "2026-01-02T00:00:00.000Z");
        seed_refund(&db, TENANT_A, "r-c", "s-a", "2026-01-03T00:00:00.000Z");
        seed_refund(&db, TENANT_B, "r-other", "s-b", "2026-01-02T00:00:00.000Z");
    }
    let token = legacy_token(TENANT_A);

    let (status, page1) = get(&ctx.app, &token, "/api/v1/refunds?limit=2").await;
    assert_eq!(status, StatusCode::OK, "{page1}");
    assert_eq!(ids(&page1, "refunds"), ["r-a", "r-b"]);
    assert_eq!(page1["has_more"], true);
    assert_eq!(page1["refunds"][0]["sale_id"], "s-a");
    assert_eq!(page1["refunds"][0]["total"]["minor_units"], 500);
    assert_eq!(page1["refunds"][0]["lines"][0]["sku"], "SKU-1");
    let cursor = page1["next_after"].as_str().expect("cursor").to_string();

    let (status, page2) = get(
        &ctx.app,
        &token,
        &format!("/api/v1/refunds?limit=2&after={cursor}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page2}");
    assert_eq!(ids(&page2, "refunds"), ["r-c"]);
    assert_eq!(page2["has_more"], false);
    assert!(page2["next_after"].is_null());

    // [since, until) on created_at.
    let (status, page) = get(
        &ctx.app,
        &token,
        "/api/v1/refunds?since=2026-01-03T00:00:00Z&until=2026-01-04T00:00:00Z",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(ids(&page, "refunds"), ["r-c"]);

    for uri in [
        "/api/v1/refunds?after=garbage",
        "/api/v1/refunds?limit=nope",
        "/api/v1/refunds?since=nope",
    ] {
        let (status, body) = get(&ctx.app, &token, uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} -> {body}");
    }
}

#[tokio::test]
async fn foreign_tenant_lines_do_not_ride_a_sale_header() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_sale(
            &db,
            TENANT_A,
            "s-1",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
        db.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency,
                                     line_position, tax_minor, tenant_id)
             VALUES ('foreign-line', 's-1', 'FOREIGN', 1, 1, 1, 'IDR', 2, 0, ?1)",
            rusqlite::params![TENANT_B],
        )
        .unwrap();
    }
    let token = legacy_token(TENANT_A);
    let (status, page) = get(&ctx.app, &token, "/api/v1/sales").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let lines = page["sales"][0]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1, "foreign-tenant line leaked: {page}");
    assert_eq!(lines[0]["sku"], "SKU-1");
}

/// A repeated known query parameter must be refused, never narrowed
/// to one of its values: `?status=completed&status=voided` answered
/// 200 with only one status honoured (the `HashMap` extractor kept a
/// single value), so an accounting sync silently missed every sale
/// in the dropped status — the same wrong-ledger shape the refunds
/// `status` refusal exists to prevent. Same for a repeated window
/// bound or page size on both D1 lists.
#[tokio::test]
async fn repeated_known_query_parameters_are_refused_not_narrowed() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_sale(
            &db,
            TENANT_A,
            "s-1",
            "completed",
            "2026-01-01T00:00:00.000Z",
        );
        seed_sale(&db, TENANT_A, "s-2", "voided", "2026-01-02T00:00:00.000Z");
    }
    let token = legacy_token(TENANT_A);
    for uri in [
        "/api/v1/sales?status=completed&status=voided",
        "/api/v1/sales?since=2026-01-01T00:00:00Z&since=2026-01-02T00:00:00Z",
        "/api/v1/sales?limit=1&limit=2",
        "/api/v1/refunds?limit=1&limit=2",
        "/api/v1/refunds?until=2026-01-01T00:00:00Z&until=2026-01-02T00:00:00Z",
    ] {
        let (status, body) = get(&ctx.app, &token, uri).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{uri} must refuse the repeated parameter, not narrow it: {body}"
        );
    }
    // The comma form remains the one way to name two statuses.
    let (status, page) = get(&ctx.app, &token, "/api/v1/sales?status=completed,voided").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(ids(&page, "sales"), ["s-1", "s-2"]);
}
