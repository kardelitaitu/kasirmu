//! ADR-87 D2 stock-snapshot pins: `GET /api/v1/inventory/stock` over
//! the SQLite arm (the Postgres twin is pinned in
//! `pg::inventory_tests`).
//!
//! The contract under test: every product of the caller's tenant,
//! keyset-paged by plain `sku` ascending; `stock_qty` is the EXACT
//! existing aggregate (SUM of `stock_summary.qty` across ALL
//! locations — inactive ones included, because the existing SUM has
//! no `is_active` filter — with the legacy `inventory.qty` fallback
//! when no location row exists, and `null` when neither exists);
//! `locations[]` is the per-location breakdown behind that sum;
//! `location_id` narrows only the breakdown, never the aggregate;
//! and the `inventory:view` gate (dashboard preset included).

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

fn seed_location(db: &rusqlite::Connection, id: &str, name: &str, kind: &str, is_active: i64) {
    db.execute(
        "INSERT INTO inventory_locations (id, name, type, is_active) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![id, name, kind, is_active],
    )
    .unwrap();
}

fn seed_product(db: &rusqlite::Connection, tenant: &str, id: &str, sku: &str, name: &str) {
    db.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
         VALUES (?1, ?2, ?3, 1000, 'IDR', ?4)",
        rusqlite::params![id, sku, name, tenant],
    )
    .unwrap();
}

fn seed_stock(db: &rusqlite::Connection, item_id: &str, location_id: &str, qty: i64) {
    db.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
         VALUES (?1, ?2, ?3, '2026-01-02T03:04:05.000Z')",
        rusqlite::params![item_id, location_id, qty],
    )
    .unwrap();
}

fn seed_legacy(db: &rusqlite::Connection, item_id: &str, qty: i64) {
    db.execute(
        "INSERT INTO inventory (product_id, qty) VALUES (?1, ?2)",
        rusqlite::params![item_id, qty],
    )
    .unwrap();
}

fn skus(page: &Value) -> Vec<String> {
    page["stock"]
        .as_array()
        .unwrap_or_else(|| panic!("stock must be an array: {page}"))
        .iter()
        .map(|row| row["sku"].as_str().unwrap_or_default().to_string())
        .collect()
}

fn entry<'a>(page: &'a Value, sku: &str) -> &'a Value {
    page["stock"]
        .as_array()
        .unwrap_or_else(|| panic!("stock must be an array: {page}"))
        .iter()
        .find(|row| row["sku"] == sku)
        .unwrap_or_else(|| panic!("{sku} missing from snapshot: {page}"))
}

/// The shared catalogue: multi-location, legacy-only, untracked, and
/// tracked-at-zero products, plus an inactive location holding stock.
fn seed_catalogue(db: &rusqlite::Connection) {
    seed_location(db, "loc-1-store", "Store", "store", 1);
    seed_location(db, "loc-2-warehouse", "Warehouse", "warehouse", 1);
    seed_location(db, "loc-3-old", "Old Depot", "warehouse", 0);

    // SKU-A: three locations, one inactive; a divergent legacy row
    // must NOT win once location rows exist.
    seed_product(db, TENANT_A, "prod-a", "SKU-A", "Alpha");
    seed_stock(db, "prod-a", "loc-1-store", 5);
    seed_stock(db, "prod-a", "loc-2-warehouse", 7);
    seed_stock(db, "prod-a", "loc-3-old", 3);
    seed_legacy(db, "prod-a", 999);

    // SKU-B: legacy single-row fallback, no location rows.
    seed_product(db, TENANT_A, "prod-b", "SKU-B", "Beta");
    seed_legacy(db, "prod-b", 42);

    // SKU-C: untracked — neither table has a row.
    seed_product(db, TENANT_A, "prod-c", "SKU-C", "Gamma");

    // SKU-D: tracked at zero — a location row exists, so 0, not null.
    seed_product(db, TENANT_A, "prod-d", "SKU-D", "Delta");
    seed_stock(db, "prod-d", "loc-1-store", 0);
}

#[tokio::test]
async fn stock_snapshot_aggregate_fallback_null_and_inactive_location() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_catalogue(&db);
    }
    let token = scoped_token(TENANT_A, &["inventory:view"]);
    let (status, page) = get(&ctx.app, &token, "/api/v1/inventory/stock").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(skus(&page), ["SKU-A", "SKU-B", "SKU-C", "SKU-D"]);
    assert_eq!(page["has_more"], false);
    assert!(page["next_after"].is_null(), "{page}");
    let as_of = page["as_of"].as_str().expect("as_of present");
    chrono::DateTime::parse_from_rfc3339(as_of)
        .unwrap_or_else(|_| panic!("as_of must be RFC3339: {as_of}"));

    // Multi-location SUM, inactive location's 3 included (the
    // existing aggregate has no is_active filter), legacy 999 ignored.
    let a = entry(&page, "SKU-A");
    assert_eq!(a["name"], "Alpha");
    assert_eq!(a["stock_qty"], 15, "5 + 7 + 3 inactive: {a}");
    let locations = a["locations"].as_array().expect("locations array");
    assert_eq!(locations.len(), 3, "{a}");
    assert_eq!(locations[0]["location_id"], "loc-1-store");
    assert_eq!(locations[0]["location_name"], "Store");
    assert_eq!(locations[0]["location_type"], "store");
    assert_eq!(locations[0]["is_active"], true);
    assert_eq!(locations[0]["qty"], 5);
    assert_eq!(locations[0]["updated_at"], "2026-01-02T03:04:05.000Z");
    assert_eq!(locations[1]["location_id"], "loc-2-warehouse");
    assert_eq!(locations[1]["qty"], 7);
    // Inactive locations are served, flagged, and counted.
    assert_eq!(locations[2]["location_id"], "loc-3-old");
    assert_eq!(locations[2]["is_active"], false);
    assert_eq!(locations[2]["qty"], 3);

    // Legacy fallback: non-null aggregate, empty breakdown.
    let b = entry(&page, "SKU-B");
    assert_eq!(b["stock_qty"], 42, "{b}");
    assert_eq!(b["locations"].as_array().map(Vec::len), Some(0), "{b}");

    // Untracked: included in the snapshot with null + empty.
    let c = entry(&page, "SKU-C");
    assert!(c["stock_qty"].is_null(), "{c}");
    assert_eq!(c["locations"].as_array().map(Vec::len), Some(0), "{c}");

    // Tracked at zero is 0 with its row, never null.
    let d = entry(&page, "SKU-D");
    assert_eq!(d["stock_qty"], 0, "{d}");
    assert_eq!(d["locations"].as_array().map(Vec::len), Some(1), "{d}");
}

#[tokio::test]
async fn stock_snapshot_location_filter_narrows_breakdown_not_aggregate() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_catalogue(&db);
    }
    let token = legacy_token(TENANT_A);

    let (status, page) = get(
        &ctx.app,
        &token,
        "/api/v1/inventory/stock?location_id=loc-2-warehouse",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    // Every product still appears; only locations[] narrows.
    assert_eq!(skus(&page), ["SKU-A", "SKU-B", "SKU-C", "SKU-D"]);
    let a = entry(&page, "SKU-A");
    assert_eq!(
        a["stock_qty"], 15,
        "stock_qty stays the total aggregate under a location filter: {a}"
    );
    let locations = a["locations"].as_array().expect("locations array");
    assert_eq!(locations.len(), 1, "{a}");
    assert_eq!(locations[0]["location_id"], "loc-2-warehouse");
    assert_eq!(locations[0]["qty"], 7);
    // Legacy/untracked rows are untouched by the filter.
    assert_eq!(entry(&page, "SKU-B")["stock_qty"], 42);
    assert!(entry(&page, "SKU-C")["stock_qty"].is_null());

    // An unknown location_id is an empty breakdown, not a 404: the
    // filter is a projection, and aggregates stay truthful.
    let (status, page) = get(
        &ctx.app,
        &token,
        "/api/v1/inventory/stock?location_id=loc-nope",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let a = entry(&page, "SKU-A");
    assert_eq!(a["stock_qty"], 15, "{a}");
    assert_eq!(a["locations"].as_array().map(Vec::len), Some(0), "{a}");
}

#[tokio::test]
async fn stock_snapshot_pages_by_sku_without_dup_or_gap() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_location(&db, "loc-1-store", "Store", "store", 1);
        // Inserted out of order: paging must follow sku, not insert order.
        for (id, sku) in [
            ("prod-3", "SKU-3"),
            ("prod-1", "SKU-1"),
            ("prod-5", "SKU-5"),
            ("prod-2", "SKU-2"),
            ("prod-4", "SKU-4"),
        ] {
            seed_product(&db, TENANT_A, id, sku, sku);
            seed_stock(&db, id, "loc-1-store", 1);
        }
    }
    let token = legacy_token(TENANT_A);

    let mut seen: Vec<String> = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let uri = match &after {
            None => "/api/v1/inventory/stock?limit=2".to_string(),
            Some(cursor) => format!("/api/v1/inventory/stock?limit=2&after={cursor}"),
        };
        let (status, page) = get(&ctx.app, &token, &uri).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let page_skus = skus(&page);
        assert!(!page_skus.is_empty(), "empty page mid-walk: {page}");
        if page["has_more"] == true {
            // Plain sku keyset: next_after is the last sku verbatim.
            assert_eq!(
                page["next_after"].as_str(),
                page_skus.last().map(String::as_str),
                "{page}"
            );
            after = page["next_after"].as_str().map(str::to_string);
        } else {
            assert!(page["next_after"].is_null(), "{page}");
            seen.extend(page_skus);
            break;
        }
        seen.extend(page_skus);
    }
    assert_eq!(seen, ["SKU-1", "SKU-2", "SKU-3", "SKU-4", "SKU-5"]);

    // Past the end: empty page, no continuation.
    let (status, page) = get(&ctx.app, &token, "/api/v1/inventory/stock?after=SKU-5").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(skus(&page).len(), 0, "{page}");
    assert_eq!(page["has_more"], false);
    assert!(page["next_after"].is_null(), "{page}");

    // Limit clamps like the D1 lists; non-integers and empty
    // after/location_id are client errors, never silently ignored.
    let (status, page) = get(&ctx.app, &token, "/api/v1/inventory/stock?limit=0").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(skus(&page), ["SKU-1"], "limit=0 clamps to 1: {page}");
    assert_eq!(page["has_more"], true);
    let (status, page) = get(&ctx.app, &token, "/api/v1/inventory/stock?limit=9999").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(skus(&page).len(), 5, "limit clamps to 500: {page}");
    for uri in [
        "/api/v1/inventory/stock?limit=abc",
        "/api/v1/inventory/stock?limit=1.5",
        "/api/v1/inventory/stock?after=",
        "/api/v1/inventory/stock?location_id=",
    ] {
        let (status, page) = get(&ctx.app, &token, uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}: {page}");
    }
}

#[tokio::test]
async fn stock_snapshot_is_tenant_scoped() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_location(&db, "loc-1-store", "Store", "store", 1);
        // Same sku in both tenants, different stock; the location
        // table itself is shared, so scoping must ride the product.
        seed_product(&db, TENANT_A, "prod-a", "SKU-A", "Alpha A");
        seed_stock(&db, "prod-a", "loc-1-store", 5);
        seed_product(&db, TENANT_B, "prod-b", "SKU-A", "Alpha B");
        seed_stock(&db, "prod-b", "loc-1-store", 50);
        seed_product(&db, TENANT_B, "prod-b2", "SKU-Z", "Zulu B");
        seed_stock(&db, "prod-b2", "loc-1-store", 9);
    }

    let (status, page) = get(&ctx.app, &legacy_token(TENANT_A), "/api/v1/inventory/stock").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(skus(&page), ["SKU-A"], "foreign products leaked: {page}");
    let a = entry(&page, "SKU-A");
    assert_eq!(a["name"], "Alpha A");
    assert_eq!(a["stock_qty"], 5, "foreign stock leaked: {a}");
    assert_eq!(a["locations"][0]["qty"], 5);

    let (status, page) = get(&ctx.app, &legacy_token(TENANT_B), "/api/v1/inventory/stock").await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(skus(&page), ["SKU-A", "SKU-Z"]);
    assert_eq!(entry(&page, "SKU-A")["stock_qty"], 50);
}

#[tokio::test]
async fn stock_snapshot_gate_dashboard_preset_and_mint_allowlist() {
    let ctx = ctx();
    {
        let db = ctx.db.lock().await;
        seed_catalogue(&db);
    }

    // Scoped without inventory:view: refused, key named.
    let (status, page) = get(
        &ctx.app,
        &scoped_token(TENANT_A, &["products:read"]),
        "/api/v1/inventory/stock",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{page}");
    assert_eq!(page["error"], "insufficient_scope", "{page}");
    assert_eq!(page["required"], serde_json::json!(["inventory:view"]));

    // Scoped with it: served.
    let (status, page) = get(
        &ctx.app,
        &scoped_token(TENANT_A, &["inventory:view"]),
        "/api/v1/inventory/stock",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");

    // The dashboard preset carries inventory:view (ADR-87 D2) and
    // reaches the snapshot; it stays a read preset.
    let dashboard = crate::read_tiers::resolve_preset("dashboard").expect("dashboard preset");
    assert!(
        dashboard.contains(&"inventory:view"),
        "dashboard preset must carry inventory:view: {dashboard:?}"
    );
    let (status, page) = get(
        &ctx.app,
        &scoped_token(TENANT_A, dashboard),
        "/api/v1/inventory/stock",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");

    // Mint allowlist derives from READ_KEY_MAP: inventory:view is
    // explicitly mintable now that its route exists (ADR-87 D8).
    assert!(
        crate::read_tiers::validate_keys(&["inventory:view".to_string()]).is_ok(),
        "inventory:view must be mintable once routed"
    );
}

/// A repeated known parameter is refused, never narrowed to one
/// value: `?location_id=a&location_id=b` used to keep only the last
/// breakdown filter, and a repeated `after` silently restarted the
/// keyset walk from the wrong sku.
#[tokio::test]
async fn repeated_known_query_parameters_are_refused_not_narrowed() {
    let ctx = ctx();
    let token = legacy_token(TENANT_A);
    for uri in [
        "/api/v1/inventory/stock?location_id=loc-a&location_id=loc-b",
        "/api/v1/inventory/stock?after=SKU-1&after=SKU-2",
        "/api/v1/inventory/stock?limit=1&limit=2",
    ] {
        let (status, body) = get(&ctx.app, &token, uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} -> {body}");
    }
    let (status, page) = get(&ctx.app, &token, "/api/v1/inventory/stock?limit=1").await;
    assert_eq!(status, StatusCode::OK, "{page}");
}
