use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use tower::ServiceExt;

fn fresh_db() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

/// Create a test JWT token scoped to the given tenant (default tenant for fixtures).
fn test_token(tenant_id: Option<&str>) -> String {
    kasirmu_api::auth::create_token("test", Some(24), tenant_id.or(Some("default")), None)
        .unwrap()
        .token
}

/// Create a cryptographically valid JWT without a tenant claim.
fn tenantless_token() -> String {
    kasirmu_api::auth::create_token("test", Some(24), None, None)
        .unwrap()
        .token
}

/// Helper: build an authorized request builder with a Bearer token.
fn authed(method: axum::http::Method, uri: &str, tenant_id: Option<&str>) -> Request<Body> {
    // Historically, omitted fixture scopes exercised the cloud's default tenant.
    let token = test_token(tenant_id.or(Some("default")));
    Request::builder()
        .method(method)
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(Body::empty())
        .unwrap()
}

/// Helper: build an authorized POST request with a JSON body.
fn authed_post(uri: &str, body: &str, tenant_id: Option<&str>) -> Request<Body> {
    // Historically, omitted fixture scopes exercised the cloud's default tenant.
    let token = test_token(tenant_id.or(Some("default")));
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

fn test_router() -> Router {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    sync_router(state, false)
}

fn test_router_with_state(state: SyncState) -> Router {
    sync_router(state, false)
}

/// Build a router with plan enforcement explicitly enabled/disabled,
/// avoiding the `OZ_ENFORCE_PLANS` env var (ADR sync-plan-gating).
fn test_router_with_plan_enforcement(enforce: bool) -> Router {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    // O-H09: the plan cache is per-router, so a caller may install a zero-TTL
    // one to observe a plan change made AFTER the router was built (see
    // `lifecycle_free_tenant_upgraded_via_webhook_can_sync`).
    sync_router_with_plan_enforcement_with_cache(state, enforce, None)
}

/// **O-H09 acceptance at the gate itself.** Two `/api/sync/status` requests for
/// the same pro tenant, through the real router and the real middleware stack,
/// must pass the gate — and the SECOND one must be answered without the plan
/// lookup reaching the store.
///
/// A read is deliberately observable here rather than inferred: the router is
/// given a store whose SQLite connection WILL FAIL any plan read, and the
/// tenant's plan is then put into the cache by a first, successfully-gated
/// request against a healthy connection. The second request therefore passes
/// only if the gate is serving the cached answer — a direct read would return
/// the store's error and the middleware would answer 500. That is the
/// fail-closed direction asserted in the same breath: the control below sends
/// the same request to the SAME broken connection with an empty cache and
/// requires the 500.
/// Env var naming the throwaway Postgres for integration tests.
const TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

#[tokio::test]
async fn plan_gate_second_request_is_served_without_reading_the_store() {
    let plan_cache = Arc::new(crate::sync_store::PlanCache::default());
    let warm = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    {
        let conn = warm.db.lock().await;
        kasirmu_core::Store::new(&conn)
            .set_tenant_plan("tenant-pro", kasirmu_core::TenantPlan::Pro)
            .unwrap();
    }
    let warm_app =
        sync_router_with_plan_enforcement_with_cache(warm, true, Some(plan_cache.clone()));
    let first = warm_app
        .oneshot(authed(
            axum::http::Method::GET,
            "/api/sync/status",
            Some("tenant-pro"),
        ))
        .await
        .unwrap();
    assert_eq!(
        first.status(),
        StatusCode::OK,
        "the first request reads the store and must pass"
    );

    // Same claims, same cache, a store whose read CANNOT succeed.
    let cold = SyncState {
        db: unreadable_plan_db(),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let cold_app =
        sync_router_with_plan_enforcement_with_cache(cold.clone(), true, Some(plan_cache));
    let second = cold_app
        .oneshot(authed(
            axum::http::Method::GET,
            "/api/sync/status",
            Some("tenant-pro"),
        ))
        .await
        .unwrap();
    assert_eq!(
        second.status(),
        StatusCode::OK,
        "a cached plan must answer the gate without touching the store"
    );

    // Control: the SAME unreadable store with an empty cache must 500, so the
    // pass above is the cache's doing and the gate has not gone fail-open.
    let control_app = sync_router_with_plan_enforcement_with_cache(
        cold,
        true,
        Some(Arc::new(crate::sync_store::PlanCache::default())),
    );
    let control = control_app
        .oneshot(authed(
            axum::http::Method::GET,
            "/api/sync/status",
            Some("tenant-pro"),
        ))
        .await
        .unwrap();
    assert_eq!(
        control.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "a failed plan read must stay a 500, never a pass or a 403"
    );
    let body = control.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        json["error"], "internal",
        "the error body the gate has always returned"
    );
}

/// A SQLite handle whose PLAN READS always fail, so a test can tell "the
/// gate read the store" from "the gate served the cache" by the status code
/// alone.
///
/// The connection itself is healthy (status/snapshot read fine); the failure is
/// injected by dropping the table the plan query selects from. That is a real
/// database error, not a mock: `get_tenant_plan` returns `Err`, which is
/// exactly the shape a pool outage produces.
fn unreadable_plan_db() -> Arc<Mutex<Connection>> {
    let conn = fresh_db();
    conn.execute("DROP TABLE tenant_plans", []).unwrap();
    Arc::new(Mutex::new(conn))
}

/// Seed a tenant plan in the test DB shared by the given router.
/// The router owns its DB, so this writes via the same migrations
/// connection the router was built from is not reachable; instead we
/// build the state first, seed it, then build the router around it.
/// Build a router whose test DB already has a plan row for `tenant`,
/// with enforcement explicitly enabled/disabled. Seeding happens before
/// the router is built so the handler sees the row.
async fn test_router_with_plan(tenant: &str, plan: &str, enforce: bool) -> Router {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    {
        let conn = state.db.lock().await;
        kasirmu_core::Store::new(&conn)
            .set_tenant_plan(
                tenant,
                if plan == "pro" {
                    kasirmu_core::TenantPlan::Pro
                } else {
                    kasirmu_core::TenantPlan::Free
                },
            )
            .unwrap();
    }
    sync_router_with_plan_enforcement(state, enforce)
}

// ── Auth enforcement ─────────────────────────────────────────────

#[tokio::test]
async fn every_sync_route_rejects_a_valid_token_without_tenant_scope() {
    let app = test_router();
    let token = tenantless_token();
    let routes = [
        (axum::http::Method::POST, "/api/sync/push", "[]"),
        (
            axum::http::Method::POST,
            "/api/sync/pull",
            r#"{"since":null}"#,
        ),
        (axum::http::Method::GET, "/api/sync/status", ""),
        (axum::http::Method::GET, "/api/sync/snapshot", ""),
        (axum::http::Method::GET, "/api/sync/conflicts", ""),
        (
            axum::http::Method::POST,
            "/api/sync/conflicts/conflict-a/resolve",
            r#"{"resolution":"keep_local"}"#,
        ),
    ];

    for (method, uri, body) in routes {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(
            response.status(),
            StatusCode::FORBIDDEN,
            "{uri} must reject a cryptographically valid tenantless JWT"
        );
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], "tenant_claim_required", "{uri}");
    }
}

#[tokio::test]
async fn push_rejects_without_auth() {
    let app = test_router();
    let req = Request::builder()
        .method("POST")
        .uri("/api/sync/push")
        .header("Content-Type", "application/json")
        .body(Body::from("[]"))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn pull_rejects_without_auth() {
    let app = test_router();
    let req = Request::builder()
        .method("POST")
        .uri("/api/sync/pull")
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"since":null}"#))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn status_rejects_without_auth() {
    let app = test_router();
    let req = Request::builder()
        .uri("/api/sync/status")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn snapshot_rejects_without_auth() {
    let app = test_router();
    let req = Request::builder()
        .uri("/api/sync/snapshot")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn snapshot_returns_data_with_auth() {
    let app = test_router();
    let req = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("default"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert!(json["products"].is_array());
    assert!(json["tax_rates"].is_array());
    assert!(json["users"].is_array());
}

#[tokio::test]
async fn snapshot_omits_pin_hash_entirely() {
    // SYNC-06: the snapshot contract must never export credential
    // verifier material. Even with a user seeded that HAS a pin_hash,
    // the serialised snapshot bytes must not contain the field.
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-owner', 'Owner', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, tenant_id)
             VALUES ('user-secret', 'alice', 'SENSITIVE-HASH', 'Alice', 'r-owner', 'tenant-a')",
            [],
        )
        .unwrap();
    }

    let req = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body_str = String::from_utf8(body_bytes.to_vec()).unwrap();

    // The raw wire bytes must not contain the sensitive field name NOR
    // the seeded hash value anywhere (users array or otherwise).
    assert!(
        !body_str.contains("pin_hash"),
        "snapshot must not contain pin_hash: {body_str}"
    );
    assert!(
        !body_str.contains("SENSITIVE-HASH"),
        "snapshot must not leak the seeded hash: {body_str}"
    );

    // But the non-secret metadata must still be present.
    let json: serde_json::Value = serde_json::from_str(&body_str).unwrap();
    assert_eq!(json["users"].as_array().unwrap().len(), 1);
    assert_eq!(json["users"][0]["username"], "alice");
    assert_eq!(json["users"][0]["display_name"], "Alice");
}

#[tokio::test]
async fn snapshot_query_failure_returns_500_not_empty_success() {
    // SYNC-09: a server-side snapshot query failure must never be
    // mistaken for a valid empty snapshot. Drop the products table to
    // force a query error and assert the handler returns a non-2xx
    // status with an error envelope.
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    {
        let conn = state.db.lock().await;
        conn.execute("DROP TABLE products", []).unwrap();
    }

    let req = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("default"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert!(
        json["error"].is_string(),
        "error envelope must carry a message: {json}"
    );
}

#[tokio::test]
async fn snapshot_serves_store_id_when_present() {
    // The snapshot contract carries the migration 069/117 soft-scoping
    // column: a product tagged with a store_id must round-trip through
    // the handler so the client can import it scoped instead of into
    // the global catalog.
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, store_id)
             VALUES ('prod-a', 'SKU-A', 'Product A', 100, 'USD', 'tenant-a', 'store-a')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-g', 'SKU-G', 'Global', 200, 'USD', 'tenant-a')",
            [],
        )
        .unwrap();
    }

    let req = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();

    let products = json["products"].as_array().unwrap();
    let scoped = products
        .iter()
        .find(|p| p["sku"] == "SKU-A")
        .expect("scoped product must be present");
    assert_eq!(
        scoped["store_id"], "store-a",
        "store-tagged product must carry its store_id in the snapshot"
    );
    let global = products
        .iter()
        .find(|p| p["sku"] == "SKU-G")
        .expect("global product must be present");
    assert!(
        global["store_id"].is_null(),
        "global product must carry a null store_id"
    );
}

#[tokio::test]
async fn snapshot_cache_hit_returns_200() {
    // After a successful snapshot, a second request within the TTL
    // must still return 200 (the cache path must return Ok), serve
    // application/json, and round-trip as the same JSON body — proving
    // the raw-bytes cache-hit path (SOTA finding C) is wire-compatible
    // with the original axum::Json response.
    let app = test_router();
    let req1 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("default"),
    );
    let resp1 = app.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    assert_eq!(
        resp1
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "application/json"
    );
    let body1 = resp1.into_body().collect().await.unwrap().to_bytes();
    let json1: serde_json::Value = serde_json::from_slice(&body1).unwrap();

    // Second request hits the cache: same status, same content-type,
    // same JSON.
    let req2 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("default"),
    );
    let resp2 = app.oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    assert_eq!(
        resp2
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "application/json"
    );
    let body2 = resp2.into_body().collect().await.unwrap().to_bytes();
    let json2: serde_json::Value = serde_json::from_slice(&body2).unwrap();
    assert_eq!(json1, json2, "cache hit must serve the identical JSON");
}

#[tokio::test]
async fn snapshot_returns_etag_and_handles_if_none_match_304() {
    let app = test_router();

    // 1. Initial snapshot request returns 200 OK with an ETag and Cache-Control
    let req1 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("default"),
    );
    let resp1 = app.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    let etag = resp1
        .headers()
        .get("etag")
        .expect("snapshot response must include ETag header")
        .to_str()
        .unwrap()
        .to_string();
    assert!(etag.starts_with('"') && etag.ends_with('"'));
    assert_eq!(
        resp1
            .headers()
            .get("cache-control")
            .unwrap()
            .to_str()
            .unwrap(),
        "public, max-age=60"
    );

    // 2. Request with matching If-None-Match returns 304 Not Modified with zero body
    let token = test_token(Some("default"));
    let req2 = Request::builder()
        .method("GET")
        .uri("/api/sync/snapshot")
        .header("Authorization", format!("Bearer {token}"))
        .header("If-None-Match", &etag)
        .body(Body::empty())
        .unwrap();

    let resp2 = app.clone().oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        resp2.headers().get("etag").unwrap().to_str().unwrap(),
        etag.as_str()
    );
    let body2 = resp2.into_body().collect().await.unwrap().to_bytes();
    assert!(body2.is_empty(), "304 response body must be empty");

    // 3. Request with non-matching If-None-Match returns 200 OK
    let req3 = Request::builder()
        .method("GET")
        .uri("/api/sync/snapshot")
        .header("Authorization", format!("Bearer {token}"))
        .header("If-None-Match", "\"non-matching-etag\"")
        .body(Body::empty())
        .unwrap();

    let resp3 = app.oneshot(req3).await.unwrap();
    assert_eq!(resp3.status(), StatusCode::OK);
}

/// A cache hit must serve the stored bytes with ZERO database access —
/// the whole point of the raw-bytes cache (SOTA finding C). Warm the
/// cache, then DELETE every product from the DB: a hit that touched the
/// DB would return the now-empty set, but the cache must return the
/// original snapshot.
#[tokio::test]
async fn snapshot_cache_hit_serves_without_db_access() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Seed a product for tenant-a so the snapshot has content.
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-cache', 'Owner', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-cache', 'SKU-CACHE', 'Cached', 100, 'USD', 'tenant-a')",
            [],
        )
        .unwrap();
    }

    // First request warms the cache with the product present.
    let req1 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp1 = app.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    let body1 = resp1.into_body().collect().await.unwrap().to_bytes();
    let json1: serde_json::Value = serde_json::from_slice(&body1).unwrap();
    assert_eq!(
        json1["products"].as_array().unwrap().len(),
        1,
        "warm snapshot must include the product"
    );

    // DELETE every product — the cache hit must NOT see this.
    {
        let conn = state.db.lock().await;
        conn.execute("DELETE FROM products", []).unwrap();
    }

    // Second request is a cache hit: must still return the product.
    let req2 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp2 = app.oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let body2 = resp2.into_body().collect().await.unwrap().to_bytes();
    let json2: serde_json::Value = serde_json::from_slice(&body2).unwrap();
    assert_eq!(
        json2["products"].as_array().unwrap().len(),
        1,
        "cache hit must serve bytes with zero DB access"
    );
    assert_eq!(json1, json2);
}

/// The snapshot cache must evict expired entries — otherwise every
/// tenant that ever connects leaves a (Instant, Vec<u8>) entry forever,
/// an unbounded memory leak (Bug 1 — snapshot cache).
///
/// Seed 5 stale entries directly into the cache, then insert a fresh
/// one. The store must opportunistically prune the expired entries so
/// the cache does not grow unboundedly with tenant churn.
#[tokio::test]
async fn snapshot_cache_evicts_expired_entries_on_insert() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };

    // Seed 5 stale entries directly into the cache (expired past the
    // 900s TTL). O-M25: the map is sharded, so the entries are written one
    // shard lock at a time through the per-tenant key (which picks the shard).
    {
        for i in 0..5 {
            let tenant = format!("stale-tenant-{i}");
            let entry = state.snapshot_cache.entry(&tenant);
            *entry.write().await = Some(super::SnapshotData {
                generated_at: std::time::Instant::now()
                    .checked_sub(std::time::Duration::from_secs(1800))
                    .expect("instant arithmetic"),
                version: String::default(),
                bytes: bytes::Bytes::from_static(b"{}"),
            });
        }
        assert_eq!(
            state.snapshot_cache.len(),
            5,
            "precondition: 5 stale entries"
        );
    }

    // Seed a product so the miss path produces a real snapshot.
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-evic', 'Owner', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-evic', 'SKU-EVIC', 'EvictTest', 100, 'USD', 'fresh-tenant')",
            [],
        )
        .unwrap();
    }

    // A miss for a new tenant triggers a cache insert with opportunistic
    // eviction — the 5 stale entries must be gone.
    let app = test_router_with_state(state.clone());
    let req = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("fresh-tenant"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    assert_eq!(
        state.snapshot_cache.len(),
        1,
        "stale entries must be evicted; only the fresh tenant's entry should remain, got {} entries",
        state.snapshot_cache.len()
    );
    assert!(
        state.snapshot_cache.contains_key("fresh-tenant"),
        "the fresh tenant's entry must be present"
    );
}

/// When the snapshot cache TTL expires, the next request must re-query
/// the DB and serve FRESH data. The cache entry's timestamp is
/// backdated directly (child module can reach the cache map) so no real
/// 15-minute wait is needed.
#[tokio::test]
async fn snapshot_cache_refetches_after_expiry() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Warm the cache (empty snapshot).
    let req1 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp1 = app.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    let body1 = resp1.into_body().collect().await.unwrap().to_bytes();
    let json1: serde_json::Value = serde_json::from_slice(&body1).unwrap();
    assert_eq!(json1["products"].as_array().unwrap().len(), 0);

    // Add a product to the DB, then backdate the cached entry beyond the
    // 900s TTL so the next request must treat it as stale.
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-expiry', 'Owner', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-expiry', 'SKU-EXPIRY', 'Fresh', 100, 'USD', 'tenant-a')",
            [],
        )
        .unwrap();
    }
    {
        let entry = state
            .snapshot_cache
            .get("tenant-a")
            .expect("cache must be warm after the first request");
        let mut guard = entry.write().await;
        if let Some(data) = guard.as_mut() {
            data.generated_at = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1800))
                .expect("instant arithmetic");
        }
    }

    // The expired cache must be replaced by a fresh DB read.
    let req2 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp2 = app.oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let body2 = resp2.into_body().collect().await.unwrap().to_bytes();
    let json2: serde_json::Value = serde_json::from_slice(&body2).unwrap();
    assert_eq!(
        json2["products"].as_array().unwrap().len(),
        1,
        "expired cache must re-query and see the fresh product"
    );
}

/// Version revalidation: a TTL-expired entry whose reference-data version
/// stamp is unchanged must serve the cached bytes WITHOUT a full 3-table
/// recompute.
///
/// Proof: warm the cache with a valid product, corrupt that product's
/// `price_minor` to a non-integer (SQLite TEXT affinity — exactly the
/// SYNC-10 class of row-decode failure), then backdate the entry past the
/// TTL. A revalidation path calls only the cheap `snapshot_version`
/// stamp (COUNT + MAX(updated_at) — both unaffected by the corruption),
/// sees the stamp is unchanged, and serves the cached bytes → 200 with
/// the product. A full recompute would instead hit `snapshot_all`, fail
/// to decode the corrupt row, and return 500.
#[tokio::test]
async fn snapshot_cache_version_revalidation_skips_recompute_when_unchanged() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Seed one valid product so the warm snapshot has content.
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-reval', 'Owner', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-reval', 'SKU-REVAL', 'Revalidated', 100, 'USD', 'tenant-a')",
            [],
        )
        .unwrap();
    }

    // Warm the cache (snapshot has 1 product).
    let req1 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp1 = app.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);

    // Corrupt the product row (price_minor → non-numeric TEXT) WITHOUT
    // touching updated_at or the row count, so the version stamp is
    // unchanged but a full snapshot_all would fail to decode.
    {
        let conn = state.db.lock().await;
        conn.execute(
            "UPDATE products SET price_minor = 'not-an-int' WHERE id = 'prod-reval'",
            [],
        )
        .unwrap();
    }

    // Backdate the cached entry beyond the 900s TTL.
    {
        let entry = state
            .snapshot_cache
            .get("tenant-a")
            .expect("cache must be warm after the first request");
        let mut guard = entry.write().await;
        if let Some(data) = guard.as_mut() {
            data.generated_at = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1800))
                .expect("instant arithmetic");
        }
    }

    // The revalidation path must serve the cached bytes (200, product
    // present) rather than recomputing and failing to decode (500).
    let req2 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp2 = app.clone().oneshot(req2).await.unwrap();
    assert_eq!(
        resp2.status(),
        StatusCode::OK,
        "unchanged version must serve cached bytes, not fail on the corrupt row"
    );
    let body2 = resp2.into_body().collect().await.unwrap().to_bytes();
    let json2: serde_json::Value = serde_json::from_slice(&body2).unwrap();
    assert_eq!(
        json2["products"].as_array().unwrap().len(),
        1,
        "cached bytes must still include the product"
    );

    // A version change (row count bump) MUST invalidate: add a second
    // product, backdate again, and the next request must recompute and
    // see BOTH products (the corruption is cleaned by a fresh decode of
    // the whole snapshot — the new product is valid).
    {
        let conn = state.db.lock().await;
        conn.execute(
            "UPDATE products SET price_minor = 100, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE id = 'prod-reval'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-reval-2', 'SKU-REVAL2', 'Second', 200, 'USD', 'tenant-a')",
            [],
        )
        .unwrap();
    }
    {
        let entry = state
            .snapshot_cache
            .get("tenant-a")
            .expect("cache must still have the entry");
        let mut guard = entry.write().await;
        if let Some(data) = guard.as_mut() {
            data.generated_at = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1800))
                .expect("instant arithmetic");
        }
    }
    let req3 = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp3 = app.clone().oneshot(req3).await.unwrap();
    assert_eq!(resp3.status(), StatusCode::OK);
    let body3 = resp3.into_body().collect().await.unwrap().to_bytes();
    let json3: serde_json::Value = serde_json::from_slice(&body3).unwrap();
    assert_eq!(
        json3["products"].as_array().unwrap().len(),
        2,
        "a version change must force a full recompute that sees both products"
    );
}

/// Single-flight: a burst of concurrent cold-miss requests for the same
/// tenant must all succeed with identical bodies and converge on ONE
/// cache entry (the write-lock serialisation collapses N stampeding
/// recomputes into one). A regression guard for the per-tenant
/// `Arc<RwLock<Option<SnapshotData>>>` design.
///
/// Fires 16 concurrent requests for the same tenant. All must return 200
/// with identical bodies, and the cache must end up with exactly one
/// entry for that tenant.
#[tokio::test]
async fn snapshot_cache_single_flight_under_concurrency() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = std::sync::Arc::new(test_router_with_state(state.clone()));

    // Seed one product so the snapshot has deterministic content.
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-sf', 'Owner', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-sf', 'SKU-SF', 'SingleFlight', 100, 'USD', 'tenant-a')",
            [],
        )
        .unwrap();
    }

    // Fire N concurrent cold-miss requests for the same tenant.
    let mut handles = Vec::with_capacity(16);
    for _ in 0..16 {
        let app = app.clone();
        handles.push(tokio::spawn(async move {
            let req = authed(
                axum::http::Method::GET,
                "/api/sync/snapshot",
                Some("tenant-a"),
            );
            let resp = app.as_ref().clone().oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            resp.into_body().collect().await.unwrap().to_bytes()
        }));
    }

    let mut bodies: Vec<bytes::Bytes> = Vec::new();
    for h in handles {
        let b = h.await.unwrap();
        bodies.push(b);
    }

    // All bodies identical, and exactly one cache entry for the tenant.
    for b in &bodies[1..] {
        assert_eq!(
            bodies[0], *b,
            "all single-flight responses must be identical"
        );
    }
    assert_eq!(
        state.snapshot_cache.len(),
        1,
        "single-flight must converge on one cache entry, got {}",
        state.snapshot_cache.len()
    );
    assert!(state.snapshot_cache.contains_key("tenant-a"));
}

/// Snapshot caching must be per-tenant: after tenant A warms its cache,
/// a request from tenant B must NOT receive A's data.
#[tokio::test]
async fn snapshot_cache_tenant_isolation() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Seed data for tenant-a only.
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-iso', 'Owner', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-iso', 'SKU-ISO', 'Isolated', 100, 'USD', 'tenant-a')",
            [],
        )
        .unwrap();
    }

    // Tenant A warms the cache with its product.
    let req_a = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp_a = app.clone().oneshot(req_a).await.unwrap();
    let body_a = resp_a.into_body().collect().await.unwrap().to_bytes();
    let json_a: serde_json::Value = serde_json::from_slice(&body_a).unwrap();
    assert_eq!(json_a["products"].as_array().unwrap().len(), 1);

    // Tenant B (cache populated for A) must see an EMPTY snapshot.
    let req_b = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-b"),
    );
    let resp_b = app.oneshot(req_b).await.unwrap();
    assert_eq!(resp_b.status(), StatusCode::OK);
    let body_b = resp_b.into_body().collect().await.unwrap().to_bytes();
    let json_b: serde_json::Value = serde_json::from_slice(&body_b).unwrap();
    assert_eq!(
        json_b["products"].as_array().unwrap().len(),
        0,
        "tenant B must not receive tenant A's cached snapshot"
    );
}

// ── O-M25: sharded cache, `Bytes` handles, per-shard sweep ─────────

/// **O-M25 acceptance: a hit serves the EXACT bytes the miss serialised.**
///
/// The cache used to hold a `Vec<u8>` and clone it on every hit; it now holds
/// a `bytes::Bytes` handle. That is a performance change only if the served
/// bytes are identical — so this pins them byte-for-byte, not merely as equal
/// JSON: the hit's body must equal the miss's body, byte for byte, and both
/// must equal the ETag the server computed from them (an ETag mismatch would
/// be the first visible symptom of a changed payload).
///
/// The hit is forced to go through the cache by deleting the product between
/// the two requests: a hit that recomputed would produce a different body and
/// a different ETag.
#[tokio::test]
async fn snapshot_cache_hit_serves_byte_identical_payload() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-bytes', 'Owner', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-bytes', 'SKU-BYTES', 'ByteIdentical', 1250, 'MUR', 'tenant-a')",
            [],
        )
        .unwrap();
    }
    let app = test_router_with_state(state.clone());

    let miss = app
        .clone()
        .oneshot(authed(
            axum::http::Method::GET,
            "/api/sync/snapshot",
            Some("tenant-a"),
        ))
        .await
        .unwrap();
    assert_eq!(miss.status(), StatusCode::OK);
    let miss_etag = miss
        .headers()
        .get("etag")
        .expect("snapshot must carry an ETag")
        .to_str()
        .unwrap()
        .to_owned();
    let miss_bytes = miss.into_body().collect().await.unwrap().to_bytes();

    // Remove the row so a recompute would be visibly different.
    {
        let conn = state.db.lock().await;
        conn.execute("DELETE FROM products", []).unwrap();
    }

    let hit = app
        .oneshot(authed(
            axum::http::Method::GET,
            "/api/sync/snapshot",
            Some("tenant-a"),
        ))
        .await
        .unwrap();
    assert_eq!(hit.status(), StatusCode::OK);
    let hit_etag = hit
        .headers()
        .get("etag")
        .expect("the cached response must carry an ETag")
        .to_str()
        .unwrap()
        .to_owned();
    let hit_bytes = hit.into_body().collect().await.unwrap().to_bytes();

    assert_eq!(
        hit_bytes.as_ref(),
        miss_bytes.as_ref(),
        "the cached (Bytes) hit must serve byte-for-byte the payload the miss serialised"
    );
    assert_eq!(
        hit_etag, miss_etag,
        "an identical payload must produce an identical ETag"
    );
    assert_eq!(
        miss_etag,
        format!(
            "\"{}\"",
            hex::encode(sha2::Sha256::digest(miss_bytes.as_ref()))
        ),
        "the ETag must be the SHA-256 of the served bytes"
    );

    // And the cached handle really is served: the miss's payload is still in
    // the shard, with the product the DB no longer has.
    let entry = state
        .snapshot_cache
        .get("tenant-a")
        .expect("cache must hold tenant-a after the miss");
    let guard = entry.read().await;
    let cached = guard.as_ref().expect("entry must be populated");
    assert_eq!(
        cached.bytes.as_ref(),
        miss_bytes.as_ref(),
        "the cached Bytes must be the served payload"
    );
}

/// **O-M25: a miss still populates**, and the shard that owns the tenant is
/// the one that holds the entry — a lookup through `SnapshotCache::get` and
/// the handler's own `entry()` must agree, or the hit path would miss.
#[tokio::test]
async fn snapshot_cache_miss_populates_the_owning_shard() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    assert_eq!(
        state.snapshot_cache.len(),
        0,
        "precondition: the cache starts empty"
    );

    let resp = app
        .oneshot(authed(
            axum::http::Method::GET,
            "/api/sync/snapshot",
            Some("tenant-pop"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    assert_eq!(state.snapshot_cache.len(), 1, "the miss must populate");
    let entry = state
        .snapshot_cache
        .get("tenant-pop")
        .expect("the owning shard must hold the entry");
    let guard = entry.read().await;
    let data = guard.as_ref().expect("the entry must hold a value");
    assert!(
        !data.bytes.is_empty(),
        "the populated entry must carry the serialised snapshot"
    );
    assert!(
        !data.version.is_empty() || data.bytes.starts_with(b"{"),
        "the populated entry must carry a version stamp and JSON bytes"
    );
}

/// **O-M25: expiry still expires, and the expired entry is evicted** — the
/// sharded sweep must keep the exact staleness rule the global sweep had.
///
/// Backdates the entry past the 900s TTL, runs a request that recomputes it
/// (so the sweep runs), and then requires the entry's timestamp to have been
/// REFRESHED — a sweep that dropped live entries, or a hit path that still
/// served stale bytes, fails here.
#[tokio::test]
async fn snapshot_cache_sharded_sweep_keeps_fresh_and_evicts_stale() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Warm tenant-a and tenant-b on DIFFERENT shard keys would be ideal, but
    // the proof does not need it: both are live, and both must survive.
    for tenant in ["tenant-a", "tenant-b"] {
        let resp = app
            .clone()
            .oneshot(authed(
                axum::http::Method::GET,
                "/api/sync/snapshot",
                Some(tenant),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
    assert_eq!(state.snapshot_cache.len(), 2);

    // Backdate tenant-a past the TTL. tenant-b stays fresh.
    {
        let entry = state.snapshot_cache.get("tenant-a").unwrap();
        let mut guard = entry.write().await;
        let data = guard.as_mut().unwrap();
        data.generated_at = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(1800))
            .expect("instant arithmetic");
    }

    // A request for tenant-b is a HIT: it must not run the sweep, so it must
    // not drop or resurrect tenant-a either way.
    let resp = app
        .clone()
        .oneshot(authed(
            axum::http::Method::GET,
            "/api/sync/snapshot",
            Some("tenant-b"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        state.snapshot_cache.len(),
        2,
        "a hit must not evict anything"
    );

    // A MISS for a third tenant runs the sweep: tenant-a is expired and must
    // be evicted; tenant-b is fresh and must survive.
    let resp = app
        .oneshot(authed(
            axum::http::Method::GET,
            "/api/sync/snapshot",
            Some("tenant-c"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        !state.snapshot_cache.contains_key("tenant-a"),
        "the expired entry must be evicted by the sharded sweep"
    );
    assert!(
        state.snapshot_cache.contains_key("tenant-b"),
        "a live entry on another shard must survive the sweep"
    );
    assert!(
        state.snapshot_cache.contains_key("tenant-c"),
        "the tenant that triggered the sweep must keep its entry"
    );
}

/// **O-M25 — the test that matters: cross-tenant isolation under sharding.**
///
/// A sharded cache that hands back another tenant's snapshot is a data leak,
/// not a performance bug. Warm MANY tenants whose names all collide into the
/// same 16-shard space, then assert every tenant's hit still returns only its
/// own product — including tenants deliberately placed on the same shard as
/// a neighbour, which is the only way a shard-key bug could show.
#[tokio::test]
async fn snapshot_cache_shards_never_cross_tenants() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-shard', 'Owner', '[]')",
            [],
        )
        .unwrap();
        // 32 tenants: with 16 shards, collisions are certain (pigeonhole).
        for i in 0..32 {
            conn.execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
                 VALUES (?1, ?2, ?3, 100, 'MUR', ?4)",
                rusqlite::params![
                    format!("prod-shard-{i}"),
                    format!("SKU-SHARD-{i}"),
                    format!("Shard{i}"),
                    format!("tenant-shard-{i}")
                ],
            )
            .unwrap();
        }
    }
    let app = test_router_with_state(state.clone());

    // Warm every tenant (each miss inserts into the shard that owns it).
    for i in 0..32 {
        let resp = app
            .clone()
            .oneshot(authed(
                axum::http::Method::GET,
                "/api/sync/snapshot",
                Some(&format!("tenant-shard-{i}")),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
    assert_eq!(
        state.snapshot_cache.len(),
        32,
        "every tenant must own exactly one entry"
    );

    // Every HIT must return ONLY its own tenant's product — never a
    // neighbour on the same shard.
    for i in 0..32 {
        let resp = app
            .clone()
            .oneshot(authed(
                axum::http::Method::GET,
                "/api/sync/snapshot",
                Some(&format!("tenant-shard-{i}")),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let products = json["products"].as_array().unwrap();
        assert_eq!(
            products.len(),
            1,
            "tenant-shard-{i} must see exactly its own product, got {products:?}"
        );
        assert_eq!(
            products[0]["sku"],
            format!("SKU-SHARD-{i}"),
            "tenant-shard-{i} received another tenant's product"
        );
    }

    // Nothing leaked into any other tenant's cache handle either.
    for i in 0..32 {
        let entry = state
            .snapshot_cache
            .get(&format!("tenant-shard-{i}"))
            .expect("each tenant owns an entry");
        let guard = entry.read().await;
        let text = String::from_utf8(guard.as_ref().unwrap().bytes.to_vec()).unwrap();
        // Match the QUOTED sku, not a bare prefix: `SKU-SHARD-1` is a substring
        // of `SKU-SHARD-10`, so a prefix check false-fails on a neighbour AND
        // false-passes a leak of that neighbour.
        assert!(
            text.contains(&format!("\"SKU-SHARD-{i}\"")),
            "tenant-shard-{i}'s cached payload lost its own product"
        );
        let cached: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            cached["products"].as_array().unwrap().len(),
            1,
            "tenant-shard-{i}'s cached payload must hold exactly one product"
        );
        for other in 0..32 {
            if other != i {
                assert!(
                    !text.contains(&format!("\"SKU-SHARD-{other}\"")),
                    "tenant-shard-{i}'s cached payload contains tenant-shard-{other}'s product"
                );
            }
        }
    }
}

/// The raw-bytes snapshot cache must behave identically against live
/// PostgreSQL: first request queries + caches, second request is a hit
/// serving identical JSON with the same content-type.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_snapshot_cache_roundtrip() {
    let url = std::env::var(TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG snapshot-cache integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let tenant = format!("pg-snap-{}", uuid::Uuid::now_v7());
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: Some(pool.clone()),
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Seed one product for the tenant so the snapshot has content.
    {
        let client = pool.get().await.unwrap();
        let role_id = format!("role-{tenant}");
        client
            .execute(
                "INSERT INTO roles (id, name, permissions) VALUES ($1, $2, '[]')",
                &[&role_id, &role_id],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, track_serial, is_active, tenant_id)
                 VALUES ($1, $2, 'Widget', 100, 'USD', 1, 1, $3)",
                &[&format!("prod-{tenant}"), &format!("SKU-{tenant}"), &tenant],
            )
            .await
            .unwrap();
    }

    // Request 1 (cache miss) and request 2 (cache hit) must be identical.
    let mut bodies = Vec::new();
    for _ in 0..2 {
        let req = authed(axum::http::Method::GET, "/api/sync/snapshot", Some(&tenant));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap(),
            "application/json"
        );
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            json["products"].as_array().unwrap().len(),
            1,
            "PG snapshot must include the product"
        );
        bodies.push(json);
    }
    assert_eq!(
        bodies[0], bodies[1],
        "cache hit on PG must serve the identical snapshot"
    );

    // Cleanup.
    let client = pool.get().await.unwrap();
    client
        .execute("DELETE FROM products WHERE tenant_id = $1", &[&tenant])
        .await
        .unwrap();
    client
        .execute(
            "DELETE FROM roles WHERE id = $1",
            &[&format!("role-{tenant}")],
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn pull_returns_500_on_malformed_row() {
    // SYNC-10: a row that fails to decode must fail the whole pull
    // (5xx) rather than being silently dropped. Seed a row whose
    // retry_count is non-numeric (SQLite stores it as TEXT despite the
    // INTEGER affinity) so the SQLite row decoder's `get::<_, i64>` fails.
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, created_at, tenant_id) VALUES
             ('good', 'act', '{}', 'pending', 0, '2026-01-01T00:00:00Z', 'tenant-a'),
             ('bad', 'act', '{}', 'pending', 'not-a-number', '2026-01-02T00:00:00Z', 'tenant-a')",
        )
        .unwrap();
    }

    let req = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("tenant-a"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "malformed row must fail the pull, not be silently dropped"
    );
}

#[tokio::test]
async fn snapshot_tenant_isolation() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Seed a product for tenant-a only.
    {
        let conn = state.db.lock().await;
        // Seed a role so the FK on users is satisfied.
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ('r-owner', 'Owner', '[]')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             VALUES ('prod-a', 'SKU-A', 'Product A', 100, 'USD', 'tenant-a')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tax_rates (id, name, rate_bps, tenant_id)
             VALUES ('tax-a', 'Tax A', 800, 'tenant-a')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, tenant_id)
             VALUES ('user-a', 'alice', 'hash', 'Alice', 'r-owner', 'tenant-a')",
            [],
        )
        .unwrap();
    }

    // Tenant B's snapshot should be empty (no data seeded for tenant-b).
    let req_b = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-b"),
    );
    let resp_b = app.clone().oneshot(req_b).await.unwrap();
    assert_eq!(resp_b.status(), StatusCode::OK);
    let body_b = resp_b.into_body().collect().await.unwrap().to_bytes();
    let json_b: serde_json::Value = serde_json::from_slice(&body_b).unwrap();
    assert_eq!(
        json_b["products"].as_array().unwrap().len(),
        0,
        "tenant-b should see no products"
    );
    assert_eq!(
        json_b["tax_rates"].as_array().unwrap().len(),
        0,
        "tenant-b should see no tax rates"
    );
    assert_eq!(
        json_b["users"].as_array().unwrap().len(),
        0,
        "tenant-b should see no users"
    );

    // Tenant A's snapshot should contain the seeded data.
    let req_a = authed(
        axum::http::Method::GET,
        "/api/sync/snapshot",
        Some("tenant-a"),
    );
    let resp_a = app.oneshot(req_a).await.unwrap();
    assert_eq!(resp_a.status(), StatusCode::OK);
    let body_a = resp_a.into_body().collect().await.unwrap().to_bytes();
    let json_a: serde_json::Value = serde_json::from_slice(&body_a).unwrap();
    assert_eq!(
        json_a["products"].as_array().unwrap().len(),
        1,
        "tenant-a should see 1 product"
    );
    assert_eq!(json_a["products"][0]["sku"], "SKU-A");
    assert_eq!(
        json_a["tax_rates"].as_array().unwrap().len(),
        1,
        "tenant-a should see 1 tax rate"
    );
    assert_eq!(
        json_a["users"].as_array().unwrap().len(),
        1,
        "tenant-a should see 1 user"
    );
}

// ── Basic push/pull with auth ────────────────────────────────────

#[tokio::test]
async fn push_empty_array_returns_ok() {
    let app = test_router();
    let req = authed_post("/api/sync/push", "[]", Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn push_inserts_items_with_existing_ids() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    let id1 = uuid::Uuid::now_v7().to_string();
    let id2 = uuid::Uuid::now_v7().to_string();
    let body = format!(
        r#"[
            {{"id":"{id1}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}},
            {{"id":"{id2}","action":"update","payload":"{{\"x\":1}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:01:00Z","synced_at":null}}
        ]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let push_resp: PushResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(push_resp.results.len(), 2);
    assert!(matches!(push_resp.results[0], PushOutcome::Accepted));
    assert!(matches!(push_resp.results[1], PushOutcome::Accepted));

    // Verify both persisted
    let conn = state.db.lock().await;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id IN (?1, ?2)",
            rusqlite::params![id1, id2],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn push_duplicate_id_returns_rejected() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    let dup_id = uuid::Uuid::now_v7().to_string();

    // Insert first item directly (with explicit tenant_id)
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
             VALUES (?1, 'test', '{}', 'pending', '2026-01-01T00:00:00Z', 'default')",
            [&dup_id],
        )
        .unwrap();
    }

    // Try to push a duplicate
    let body = format!(
        r#"[{{"id":"{dup_id}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let push_resp: PushResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(push_resp.results.len(), 1);
    match &push_resp.results[0] {
        PushOutcome::Rejected { reason } => {
            assert!(reason.contains("duplicate"), "got: {reason}");
        }
        other => panic!("expected Rejected, got: {other:?}"),
    }
}

#[tokio::test]
async fn push_rejects_invalid_non_uuid_id() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // A hostile id (the round-119 injection string) must be rejected at
    // push, never persisted — defense-in-depth so only UUID ids ever
    // reach the prune DELETE path. A well-formed UUIDv7 in the same
    // batch must still be accepted (valid clients are not blocked).
    let hostile = "x'); CREATE TABLE hacked(id TEXT);--";
    let valid = uuid::Uuid::now_v7().to_string();
    let body = format!(
        r#"[
            {{"id":"{hostile}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}},
            {{"id":"{valid}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}
        ]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let push_resp: PushResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(push_resp.results.len(), 2);
    match &push_resp.results[0] {
        PushOutcome::Rejected { reason } => {
            assert!(
                reason.contains("invalid id"),
                "expected invalid-id rejection, got: {reason}"
            );
        }
        other => panic!("expected Rejected for hostile id, got: {other:?}"),
    }
    assert!(
        matches!(push_resp.results[1], PushOutcome::Accepted),
        "valid UUID must be accepted: {:?}",
        push_resp.results[1]
    );

    // The hostile id must never be persisted; the valid one must be.
    let conn = state.db.lock().await;
    let hostile_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id = ?1",
            [hostile],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hostile_count, 0, "hostile id was persisted!");
    let valid_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id = ?1",
            [&valid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(valid_count, 1, "valid UUID should be persisted");
    // The injected CREATE TABLE must never have executed.
    let hacked: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'hacked'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hacked, 0, "injected CREATE TABLE executed!");
}

/// The two-phase handler logic (UUID validation → single batch INSERT)
/// must report the right per-item outcome for a MIXED batch: an invalid
/// id, a fresh item, and a duplicate of an existing row. The duplicate
/// must not abort the valid insert — the batch survives it.
#[tokio::test]
async fn handler_mixed_batch_invalid_uuid_valid_duplicate() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Seed an existing row that the batch will duplicate.
    let dup_id = uuid::Uuid::now_v7().to_string();
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
             VALUES (?1, 'test', '{}', 'pending', '2026-01-01T00:00:00Z', 'default')",
            [&dup_id],
        )
        .unwrap();
    }

    let hostile = "not-a-uuid";
    let fresh = uuid::Uuid::now_v7().to_string();
    let body = format!(
        r#"[
            {{"id":"{hostile}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}},
            {{"id":"{fresh}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}},
            {{"id":"{dup_id}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}
        ]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let push_resp: PushResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(push_resp.results.len(), 3);
    match &push_resp.results[0] {
        PushOutcome::Rejected { reason } => {
            assert!(reason.contains("invalid id"), "got: {reason}");
        }
        other => panic!("expected invalid-id Rejected, got: {other:?}"),
    }
    assert!(
        matches!(push_resp.results[1], PushOutcome::Accepted),
        "fresh item must be Accepted: {:?}",
        push_resp.results[1]
    );
    match &push_resp.results[2] {
        PushOutcome::Rejected { reason } => {
            assert!(
                reason.contains("duplicate id"),
                "duplicate must be Rejected, got: {reason}"
            );
        }
        other => panic!("expected duplicate Rejected, got: {other:?}"),
    }

    // Exactly the fresh item was persisted; the duplicate and hostile id
    // were not double-inserted.
    let conn = state.db.lock().await;
    let fresh_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id = ?1",
            [&fresh],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fresh_count, 1, "fresh item must be persisted once");
    let dup_total: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id = ?1",
            [&dup_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dup_total, 1, "duplicate id must not be double-inserted");
}

/// The push response outcomes must be in the SAME ORDER as the request
/// items — the client (`apply_push_results`) zips `pending` against
/// `results` by index to mark items synced/failed. A regression hoisted
/// invalid-UUID rejections to the front, shifting outcomes for mixed
/// batches and marking the WRONG items as synced. RED: [valid, invalid,
/// valid] must return [Accepted, Rejected, Accepted] in request order.
#[tokio::test]
async fn push_outcomes_preserve_request_order_with_mixed_batch() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    let first = uuid::Uuid::now_v7().to_string();
    let hostile = "middle-not-a-uuid";
    let last = uuid::Uuid::now_v7().to_string();
    let body = format!(
        r#"[
            {{"id":"{first}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}},
            {{"id":"{hostile}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}},
            {{"id":"{last}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}
        ]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let push_resp: PushResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(push_resp.results.len(), 3, "one outcome per request item");

    // Index 0 = first item (valid) → Accepted.
    assert!(
        matches!(push_resp.results[0], PushOutcome::Accepted),
        "results[0] must be Accepted (first item), got: {:?}",
        push_resp.results[0]
    );
    // Index 1 = middle item (invalid) → Rejected.
    match &push_resp.results[1] {
        PushOutcome::Rejected { reason } => {
            assert!(reason.contains("invalid id"), "got: {reason}");
        }
        other => panic!("results[1] must be Rejected (middle item), got: {other:?}"),
    }
    // Index 2 = last item (valid) → Accepted.
    assert!(
        matches!(push_resp.results[2], PushOutcome::Accepted),
        "results[2] must be Accepted (last item), got: {:?}",
        push_resp.results[2]
    );
}

/// With `OZ_SKIP_PUSH_VALIDATION=1` (trusted server-to-server), a
/// non-UUID id must pass through the handler and be inserted — the
/// validation gate is the only thing stopping it.
#[tokio::test]
async fn push_batch_skip_validation_flag_accepts_non_uuid() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: true,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    let non_uuid = "server-generated-key-123";
    let body = format!(
        r#"[{{"id":"{non_uuid}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let push_resp: PushResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(push_resp.results.len(), 1);
    assert!(
        matches!(push_resp.results[0], PushOutcome::Accepted),
        "skip_push_validation must accept the non-UUID id: {:?}",
        push_resp.results[0]
    );

    let conn = state.db.lock().await;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id = ?1",
            [non_uuid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        count, 1,
        "non-UUID id must be persisted when validation is skipped"
    );
}

#[tokio::test]
async fn pull_returns_items_for_tenant() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Seed items for both tenants
    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('t1-a', 'act', '{}', 'pending', '2026-01-02T00:00:00Z', 'tenant-a'),
             ('t1-b', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-a'),
             ('t2-a', 'act', '{}', 'pending', '2026-01-03T00:00:00Z', 'tenant-b')",
        )
        .unwrap();
    }

    // Pull as tenant-a — should only see tenant-a's items
    let req = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("tenant-a"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let pull_resp: PullResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(pull_resp.items.len(), 2);
    assert_eq!(pull_resp.items[0].id, "t1-b");
    assert_eq!(pull_resp.items[1].id, "t1-a");
}

#[tokio::test]
async fn pull_tenant_isolation() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Seed items for both tenants
    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('a-only', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-a'),
             ('b-only', 'act', '{}', 'pending', '2026-01-02T00:00:00Z', 'tenant-b')",
        )
        .unwrap();
    }

    // Tenant B should NOT see tenant A's item
    let req = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("tenant-b"));
    let resp = app.clone().oneshot(req).await.unwrap();
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let pull_resp: PullResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(pull_resp.items.len(), 1);
    assert_eq!(pull_resp.items[0].id, "b-only");

    // Tenant A should NOT see tenant B's item
    let req_a = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("tenant-a"));
    let resp_a = app.oneshot(req_a).await.unwrap();
    let body_a = resp_a.into_body().collect().await.unwrap().to_bytes();
    let pull_a: PullResponse = serde_json::from_slice(&body_a).unwrap();
    assert_eq!(pull_a.items.len(), 1);
    assert_eq!(pull_a.items[0].id, "a-only");
}

#[tokio::test]
async fn pull_filters_by_since_and_tenant() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('old', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'default'),
             ('mid', 'act', '{}', 'pending', '2026-01-15T00:00:00Z', 'default'),
             ('new', 'act', '{}', 'pending', '2026-02-01T00:00:00Z', 'default'),
             ('other', 'act', '{}', 'pending', '2026-01-15T00:00:00Z', 'other-tenant')",
        )
        .unwrap();
    }

    // Should return mid and new for default tenant
    let req = authed_post(
        "/api/sync/pull",
        r#"{"since":"2026-01-15T00:00:00Z"}"#,
        None,
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let pull_resp: PullResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(pull_resp.items.len(), 2);
    assert_eq!(pull_resp.items[0].id, "mid");
    assert_eq!(pull_resp.items[1].id, "new");
}

// ── Status endpoint ─────────────────────────────────────────────

#[tokio::test]
async fn status_returns_ok() {
    let app = test_router();
    let req = authed(axum::http::Method::GET, "/api/sync/status", Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn status_returns_json() {
    let app = test_router();
    let req = authed(axum::http::Method::GET, "/api/sync/status", Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["status"], "ok");
    assert!(json["version"].is_string());
    assert_eq!(json["pending_count"], 0);
}

#[tokio::test]
async fn status_counts_only_current_tenant() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('a1', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-a'),
             ('a2', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-a'),
             ('b1', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-b')",
        )
        .unwrap();
    }

    // Tenant A sees 2 pending
    let req_a = authed(
        axum::http::Method::GET,
        "/api/sync/status",
        Some("tenant-a"),
    );
    let resp_a = app.clone().oneshot(req_a).await.unwrap();
    let body_a = resp_a.into_body().collect().await.unwrap().to_bytes();
    let json_a: serde_json::Value = serde_json::from_slice(&body_a).unwrap();
    assert_eq!(json_a["pending_count"], 2);

    // Tenant B sees 1 pending
    let req_b = authed(
        axum::http::Method::GET,
        "/api/sync/status",
        Some("tenant-b"),
    );
    let resp_b = app.clone().oneshot(req_b).await.unwrap();
    let body_b = resp_b.into_body().collect().await.unwrap().to_bytes();
    let json_b: serde_json::Value = serde_json::from_slice(&body_b).unwrap();
    assert_eq!(json_b["pending_count"], 1);
}

#[tokio::test]
async fn status_counts_zero_for_empty_tenant() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('x', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-a')",
        )
        .unwrap();
    }

    // Tenant C (no items) sees 0
    let req = authed(
        axum::http::Method::GET,
        "/api/sync/status",
        Some("tenant-c"),
    );
    let resp = app.oneshot(req).await.unwrap();
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["pending_count"], 0);
}

/// The tenant-count cache must serve the TTL'd value instead of re-scanning
/// `offline_queue` on every status poll. First read warms the cache; rows
/// added for new tenants afterwards are NOT visible until the cache
/// expires (the value only feeds tiered-heartbeat sizing).
#[tokio::test]
async fn tenant_count_cache_serves_stale_value_within_ttl() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };

    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('t1', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-a')",
        )
        .unwrap();
    }

    // First read warms the cache: 1 distinct tenant.
    assert_eq!(state.cached_tenant_count().await, 1);

    // A second tenant appears in the DB, but within the 60s TTL the cache
    // must serve the previous count (no rescan of offline_queue).
    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('t2', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-b')",
        )
        .unwrap();
    }

    assert_eq!(
        state.cached_tenant_count().await,
        1,
        "cache must serve the stale count within TTL"
    );
}

/// When the cache TTL expires, the next read must RESCAN and return the
/// updated tenant count. The cache's internal timestamp is backdated
/// directly (the test module can reach `TenantCountCache.0`) so no real
/// 60s wait is needed.
#[tokio::test]
async fn tenant_count_cache_refreshes_after_expiry() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };

    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('r1', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-a')",
        )
        .unwrap();
    }
    assert_eq!(state.cached_tenant_count().await, 1);

    // A second tenant appears AFTER the warm read.
    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('r2', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-b')",
        )
        .unwrap();
    }

    // Backdate the cached entry beyond the 60s TTL so the next read must
    // treat it as expired and rescan → 2.
    {
        let mut guard = state.tenant_count_cache.0.lock().await;
        let (_, count) = guard.as_ref().expect("cache must be warm");
        *guard = Some((
            std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(120))
                .expect("instant arithmetic"),
            *count,
        ));
    }

    assert_eq!(
        state.cached_tenant_count().await,
        2,
        "expired cache must rescan and see the new tenant"
    );
}

/// The cache must behave identically on the real PostgreSQL backend:
/// warm at N, serve stale within TTL, rescan after expiry.
///
/// Runs on a DEDICATED throwaway database: `distinct_tenant_count` is a
/// global aggregate over the whole `offline_queue`, so sharing the dev DB
/// with parallel PG tests (which write their own rows) makes the count
/// non-deterministic. The temp DB is process-unique and dropped after.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_tenant_count_cache() {
    let url = std::env::var(TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Admin connection (raw, no schema) to create the throwaway DB.
    let admin_pool = match crate::db::DbPool::connect_postgres(&url, false, 20, false).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG tenant-count cache integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let admin = admin_pool.get().await.expect("admin client");
    let db_name = format!("oz_tenant_count_{}", std::process::id());
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop stale database should succeed");
    if let Err(e) = admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
    {
        eprintln!("PG tenant-count cache test skipped: cannot CREATE DATABASE ({e})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url.as_str(), None),
    };
    let (head, _old_db) = base
        .rsplit_once('/')
        .expect("URL must have a database path");
    let db_url = match query {
        Some(q) => format!("{head}/{db_name}?{q}"),
        None => format!("{head}/{db_name}"),
    };

    // The dedicated DB: full schema applied here, no other test touches it.
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG tenant-count cache integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let tenant = format!("pg-cache-{}", uuid::Uuid::now_v7());

    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: Some(pool.clone()),
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };

    // Seed two tenants directly in PG.
    {
        let client = pool.get().await.unwrap();
        for i in 0..2 {
            client
                .execute(
                    "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
                     VALUES ($1, 'act', '{}', 'pending', '2026-01-01T00:00:00Z', $2)",
                    &[&format!("{tenant}-item-{i}"), &format!("{tenant}-t{i}")],
                )
                .await
                .unwrap();
        }
    }

    // Warm: 2 distinct tenants.
    assert_eq!(state.cached_tenant_count().await, 2);

    // Add a third tenant; within TTL the cache still serves 2.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
                 VALUES ($1, 'act', '{}', 'pending', '2026-01-01T00:00:00Z', $2)",
                &[&format!("{tenant}-item-3"), &format!("{tenant}-t3")],
            )
            .await
            .unwrap();
    }
    assert_eq!(
        state.cached_tenant_count().await,
        2,
        "cache must serve stale count within TTL on PG"
    );

    // Expire the cache → rescan sees 3.
    {
        let mut guard = state.tenant_count_cache.0.lock().await;
        let (_, count) = guard.as_ref().expect("cache must be warm");
        *guard = Some((
            std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(120))
                .expect("instant arithmetic"),
            *count,
        ));
    }
    assert_eq!(
        state.cached_tenant_count().await,
        3,
        "expired PG cache must rescan"
    );

    // Cleanup: drop the dedicated database.
    let admin = admin_pool.get().await.expect("admin client for cleanup");
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop dedicated database should succeed");
}

/// Concurrent cold reads must all agree on the same count and leave the
/// cache populated — no double-count, no panic under parallel warm-up.
#[tokio::test]
async fn tenant_count_cache_concurrent_first_reads() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };

    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
             ('c1', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-a'),
             ('c2', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-b'),
             ('c3', 'act', '{}', 'pending', '2026-01-01T00:00:00Z', 'tenant-c')",
        )
        .unwrap();
    }

    let mut handles = Vec::new();
    for _ in 0..8 {
        let state = state.clone();
        handles.push(tokio::spawn(
            async move { state.cached_tenant_count().await },
        ));
    }
    let mut counts = Vec::with_capacity(handles.len());
    for handle in handles {
        counts.push(handle.await.unwrap());
    }
    assert!(
        counts.iter().all(|c| *c == 3),
        "all concurrent reads must agree on 3, got: {counts:?}"
    );

    // Cache is now warm — a subsequent read is served without rescanning.
    assert_eq!(state.cached_tenant_count().await, 3);
}

// ── Plan enforcement (ADR sync-plan-gating) ─────────────────────

#[tokio::test]
async fn free_tenant_push_rejected_when_enforced() {
    let app = test_router_with_plan_enforcement(true);
    // No plan row → fail closed to free.
    let req = authed_post("/api/sync/push", r#"[]"#, Some("tenant-free-no-row"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        json["error"], "plan_required",
        "a free tenant must get a structured plan_required rejection"
    );
}

#[tokio::test]
async fn explicitly_free_tenant_push_rejected_when_enforced() {
    let app = test_router_with_plan("tenant-free", "free", true).await;
    let req = authed_post("/api/sync/push", r#"[]"#, Some("tenant-free"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "plan_required");
}

#[tokio::test]
async fn pro_tenant_push_accepted_when_enforced() {
    let app = test_router_with_plan("tenant-pro", "pro", true).await;
    let id = uuid::Uuid::now_v7().to_string();
    let body = format!(
        r#"[{{"id":"{id}","action":"complete_sale","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("tenant-pro"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "a pro tenant must be able to push when enforcement is on"
    );
}

#[tokio::test]
async fn free_tenant_push_allowed_when_not_enforced() {
    // Dev mode: OZ_ENFORCE_PLANS unset — everything works as before.
    let app = test_router_with_plan("tenant-free", "free", false).await;
    let id = uuid::Uuid::now_v7().to_string();
    let body = format!(
        r#"[{{"id":"{id}","action":"complete_sale","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("tenant-free"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "dev mode must not gate free tenants"
    );
}

#[tokio::test]
async fn status_endpoint_also_gated_by_plan() {
    let app = test_router_with_plan_enforcement(true);
    let req = authed(
        axum::http::Method::GET,
        "/api/sync/status",
        Some("tenant-gated"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "plan_required");
}

// ── Transport type compatibility ─────────────────────────────────

#[tokio::test]
async fn push_response_uses_transport_types() {
    let app = test_router();
    let req = authed_post("/api/sync/push", "[]", Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let push_resp: PushResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert!(push_resp.results.is_empty());
}

#[tokio::test]
async fn pull_response_uses_transport_types() {
    let app = test_router();
    let req = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let pull_resp: PullResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(pull_resp.items, []);
}

// ── Validation ──────────────────────────────────────────────────

#[tokio::test]
async fn push_rejects_malformed_json() {
    let app = test_router();
    let token = test_token(Some("default"));
    let req = Request::builder()
        .method("POST")
        .uri("/api/sync/push")
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(Body::from("not json"))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ── Anchor expiry (P-1 retention) ────────────────────────────

#[tokio::test]
async fn pull_returns_410_when_anchor_expired() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    // Seed an item with a known timestamp.
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
             VALUES ('a1', 'act', '{}', 'pending', '2026-04-15T00:00:00Z', 'default')",
            [],
        )
        .unwrap();
    }

    // Pull with a `since` timestamp older than the oldest row.
    // The anchor (2025-01-01) is before the oldest row (2026-04-15),
    // so the server should return 410 Gone.
    let req = authed_post(
        "/api/sync/pull",
        r#"{"since":"2025-01-01T00:00:00Z"}"#,
        None,
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::GONE);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["error"], "anchor_expired");
    assert_eq!(json["oldest_available"], "2026-04-15T00:00:00.000Z");
}

#[tokio::test]
async fn pull_succeeds_when_anchor_is_fresh() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());

    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
             VALUES ('a1', 'act', '{}', 'pending', '2026-04-15T00:00:00Z', 'default')",
            [],
        )
        .unwrap();
    }

    // Pull with a `since` timestamp newer than the oldest row.
    // The anchor (2026-05-01) is after the oldest row, so normal
    // response is expected.
    let req = authed_post(
        "/api/sync/pull",
        r#"{"since":"2026-05-01T00:00:00Z"}"#,
        None,
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let pull_resp: PullResponse = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(pull_resp.items, []); // since is after the only row
}

#[tokio::test]
async fn pull_null_since_never_expired() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state);

    // Initial sync (since = null) should always succeed regardless
    // of what's in the DB.
    let req = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// An EMPTY queue plus a stale anchor must fail closed: the rows the client
/// is missing may simply have been pruned, and an empty 200 would make the
/// terminal believe it is current forever. There is no retained row to name,
/// so the response carries no `oldest_available` and the client resyncs.
#[tokio::test]
async fn pull_returns_410_when_the_queue_is_empty_and_the_anchor_predates_retention() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state);

    let stale = (chrono::Utc::now() - chrono::Duration::days(200)).to_rfc3339();
    let req = authed_post(
        "/api/sync/pull",
        &format!(r#"{{"since":"{stale}"}}"#),
        Some("default"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::GONE);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["error"], "anchor_expired");
    assert!(
        json.get("oldest_available").is_none(),
        "nothing is retained to hand out: {json}"
    );
}

/// The companion direction: an empty queue with a FRESH anchor proves the
/// client is current (everything it could be missing is still inside the
/// horizon), so it must not be pushed into a pointless resync.
#[tokio::test]
async fn pull_succeeds_when_the_queue_is_empty_and_the_anchor_is_recent() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state);

    let recent = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339();
    let req = authed_post(
        "/api/sync/pull",
        &format!(r#"{{"since":"{recent}"}}"#),
        None,
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// A non-parseable anchor against an empty queue cannot be ordered against
/// the horizon at all, so it takes the same fail-closed answer.
#[tokio::test]
async fn pull_returns_410_for_an_unparseable_anchor_when_the_queue_is_empty() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state);

    let req = authed_post(
        "/api/sync/pull",
        r#"{"since":"not-a-timestamp"}"#,
        Some("default"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::GONE);
}

#[tokio::test]
async fn pull_rejects_malformed_json() {
    let app = test_router();
    let token = test_token(Some("default"));
    let req = Request::builder()
        .method("POST")
        .uri("/api/sync/pull")
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(Body::from("not json"))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ── P152: Rate Limiting Integration Tests ────────────────────────

/// Helper: send `count` authed POST requests and return all status codes.
async fn send_n_push_requests(app: &Router, tenant: Option<&str>, n: usize) -> Vec<StatusCode> {
    let mut codes = Vec::with_capacity(n);
    let token = test_token(tenant);
    for _ in 0..n {
        let req = Request::builder()
            .method("POST")
            .uri("/api/sync/push")
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(Body::from("[]"))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        codes.push(resp.status());
    }
    codes
}

/// Helper: create a SyncState with a shared RateLimiterState for
/// cross-request rate limit testing.
fn shared_state() -> SyncState {
    SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    }
}

#[tokio::test]
async fn rate_limit_429_when_push_limit_exceeded() {
    let state = shared_state();
    let app = test_router_with_state(state);

    // First 100 requests should be OK (push limit = 100/min).
    let codes = send_n_push_requests(&app, Some("tenant-rl"), 101).await;

    assert_eq!(codes[0..100].iter().filter(|c| c.is_success()).count(), 100);
    assert_eq!(codes[100], StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn rate_limit_429_includes_retry_after_header() {
    let state = shared_state();
    let app = test_router_with_state(state);

    // Exhaust the push limit.
    let _ = send_n_push_requests(&app, Some("tenant-hdr"), 100).await;

    // 101st request should return 429 with Retry-After header.
    let token = test_token(Some("tenant-hdr"));
    let req = Request::builder()
        .method("POST")
        .uri("/api/sync/push")
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(Body::from("[]"))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);

    let retry_after = resp.headers().get("Retry-After");
    assert!(retry_after.is_some(), "429 must include Retry-After header");
    let secs: u64 = retry_after.unwrap().to_str().unwrap().parse().unwrap();
    assert!(secs > 0, "Retry-After must be positive: {secs}");

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["error"], "rate_limit_exceeded");
    assert!(json["retry_after_seconds"].as_u64().unwrap() > 0);
}

/// Bucket isolation, asserted from ONE exhausted bucket — O-T11.
///
/// Formerly two tests, `rate_limit_tenant_isolation` and
/// `rate_limit_endpoint_isolation`, each of which burned a full 100-request
/// burst purely as SETUP: they differed only in which neighbour they then
/// checked was unaffected. Bringing a bucket to its cap costs
/// `capacity + 1` HTTP round trips through auth + plan gate + body parse +
/// handler (`rate_limit.rs` push `capacity: 100`), and requests past the
/// cap prove nothing the cap-crossing request did not. Both neighbours can be
/// probed against the SAME exhausted bucket, because the bucket key is
/// `"{tenant_id}|{prefix}"` — tenant-a is not tenant-b, and push is not pull —
/// so the two isolation axes never interfere. One 100-request setup, four
/// assertions that together contain every assertion the two originals made:
///
/// | # | request | expected | was asserted by |
/// |---|---|---|---|
/// | 1 | tenant-a / push (101st) | 429 | both originals |
/// | 2 | tenant-b / push | 200 OK | `rate_limit_tenant_isolation` |
/// | 3 | tenant-a / pull | 200 OK | `rate_limit_endpoint_isolation` |
///
/// (Row 1 was asserted by both originals, on separate tenants; here it is one
/// request on one tenant, which is the whole point of the fold.)
#[tokio::test]
async fn rate_limit_buckets_are_isolated_per_tenant_and_per_endpoint() {
    let state = shared_state();
    let app = test_router_with_state(state);

    // Exhaust tenant A's push limit (the only 100-request burst in this test).
    let _ = send_n_push_requests(&app, Some("tenant-a"), 100).await;

    // 1. Tenant A's 101st PUSH request must be 429.
    let token_a = test_token(Some("tenant-a"));
    let req_a = Request::builder()
        .method("POST")
        .uri("/api/sync/push")
        .header("Authorization", format!("Bearer {token_a}"))
        .header("Content-Type", "application/json")
        .body(Body::from("[]"))
        .unwrap();
    let resp_a = app.clone().oneshot(req_a).await.unwrap();
    assert_eq!(
        resp_a.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "tenant A's push bucket is exhausted"
    );

    // 2. Tenant isolation: a DIFFERENT TENANT on the SAME endpoint still
    //    succeeds — its bucket is keyed separately.
    let token_b = test_token(Some("tenant-b"));
    let req_b = Request::builder()
        .method("POST")
        .uri("/api/sync/push")
        .header("Authorization", format!("Bearer {token_b}"))
        .header("Content-Type", "application/json")
        .body(Body::from("[]"))
        .unwrap();
    let resp_b = app.clone().oneshot(req_b).await.unwrap();
    assert_eq!(
        resp_b.status(),
        StatusCode::OK,
        "tenant B should not be rate-limited when tenant A is exhausted"
    );

    // 3. Endpoint isolation: the SAME TENANT on a DIFFERENT endpoint still
    //    succeeds — pull has its own 300/min bucket.
    let req_pull = Request::builder()
        .method("POST")
        .uri("/api/sync/pull")
        .header("Authorization", format!("Bearer {token_a}"))
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"since":null}"#))
        .unwrap();
    let resp_pull = app.oneshot(req_pull).await.unwrap();
    assert_eq!(
        resp_pull.status(),
        StatusCode::OK,
        "pull should not be rate-limited when push is exhausted"
    );
}

#[tokio::test]
async fn rate_limit_burst_allowance() {
    let state = shared_state();
    let app = test_router_with_state(state);

    // Burst of 50 requests should all succeed (push capacity = 100).
    let codes = send_n_push_requests(&app, Some("tenant-burst"), 50).await;
    assert!(
        codes.iter().all(|c| c.is_success()),
        "first 50 requests should all succeed within burst allowance"
    );

    // Next 50 should also succeed (we're still within 100 burst).
    let codes2 = send_n_push_requests(&app, Some("tenant-burst"), 50).await;
    assert!(codes2.iter().all(|c| c.is_success()));

    // 101st should be 429.
    let codes3 = send_n_push_requests(&app, Some("tenant-burst"), 1).await;
    assert_eq!(codes3[0], StatusCode::TOO_MANY_REQUESTS);
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn rate_limit_status_endpoint_within_burst_limit() {
    let state = shared_state();
    let app = test_router_with_state(state);

    // /api/sync/status has a 300/min limit. 50 rapid GETs should all pass.
    // Health endpoints (/health, /api/health) are in the main router
    // (build_router in main.rs) which does NOT apply rate_limit_middleware —
    // they are exempt by architecture, so no 429 test is needed for them.
    let token = test_token(Some("tenant-status"));
    for _ in 0..50 {
        let req = Request::builder()
            .method("GET")
            .uri("/api/sync/status")
            .header("Authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert!(
            resp.status().is_success(),
            "status endpoint should not be rate-limited at 50 requests (300/min limit)"
        );
    }
}

// ── Pool wait bound (SOTA finding D) ─────────────────────────────

/// Build a PG-backed SyncState + router whose pool is `max_size(1)`.
async fn pg_router_with_pool_size(
    url: &str,
    size: usize,
) -> Option<(axum::Router, deadpool_postgres::Pool, SyncState)> {
    let pool = match crate::db::DbPool::connect_postgres(url, false, size, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG pool-bound integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return None;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: Some(pool.clone()),
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());
    Some((app, pool, state))
}

/// The end-to-end version of the pool wait bound: with a fully-exhausted
/// PG pool (max_size(1), connection held), a real push request must
/// complete with a 500 within ~5s — NOT hang indefinitely. This is the
/// doc §7.2 scenario through the full handler → store → pool stack.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_push_returns_500_when_pool_exhausted() {
    let url = std::env::var(TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((app, pool, _state)) = pg_router_with_pool_size(&url, 1).await else {
        return;
    };

    // Exhaust the pool: take the single connection and hold it.
    let _held = pool.get().await.expect("first get should succeed");

    let id = uuid::Uuid::now_v7().to_string();
    let body = format!(
        r#"[{{"id":"{id}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("default"));

    // Guard with 15s: a regression that removes the 5s wait_timeout
    // fails the test instead of hanging the whole suite.
    let result = tokio::time::timeout(std::time::Duration::from_secs(15), app.oneshot(req)).await;
    let resp = match result {
        Err(_) => panic!("push hung beyond 15s — wait_timeout lost"),
        Ok(Ok(resp)) => resp,
        Ok(Err(_)) => unreachable!("tower oneshot error is infallible"),
    };

    assert_eq!(
        resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "exhausted pool must fail fast with 500, not hang"
    );
}

/// After the held connection is dropped, the same router must serve
/// requests again — the pool must not be permanently poisoned by the
/// timeout path.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_pool_recovers_after_exhaustion() {
    let url = std::env::var(TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((app, pool, _state)) = pg_router_with_pool_size(&url, 1).await else {
        return;
    };

    // Exhaust → push fails fast.
    {
        let _held = pool.get().await.expect("first get should succeed");
        let id = uuid::Uuid::now_v7().to_string();
        let body = format!(
            r#"[{{"id":"{id}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}]"#
        );
        let req = authed_post("/api/sync/push", &body, Some("default"));
        let resp =
            tokio::time::timeout(std::time::Duration::from_secs(15), app.clone().oneshot(req))
                .await
                .expect("push must complete within 15s")
                .expect("tower oneshot error is infallible");
        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    } // held connection dropped here → slot freed

    // The SAME router now succeeds: the pool recovers.
    let id = uuid::Uuid::now_v7().to_string();
    let body = format!(
        r#"[{{"id":"{id}","action":"create","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}]"#
    );
    let req = authed_post("/api/sync/push", &body, Some("default"));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "pool must recover after drop"
    );

    // Verify the item actually persisted in PG (the handler wrote through
    // the PG store, not the SQLite fallback).
    let client = pool.get().await.unwrap();
    let count: i64 = client
        .query_one("SELECT COUNT(*) FROM offline_queue WHERE id = $1", &[&id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);
    client
        .execute("DELETE FROM offline_queue WHERE id = $1", &[&id])
        .await
        .unwrap();
}

// ── C50: the push metric label classifier ─────────────────────
//
// The `sync_pushes_total` `outcome` label is what makes duplicate-id
// replays visible as `conflict` instead of being buried in `rejected`.
// Before C50 the classifier re-typed the `"duplicate id:"` literal
// instead of calling the shared predicate, so the producer
// (`sync_store/{sqlite,pg}.rs`) and the classifier could drift apart
// silently. These tests assert BOTH directions, because a classifier that
// always answers `conflict` is as useless as one that never does.

/// A duplicate-id rejection is labelled `conflict`.
#[test]
fn duplicate_id_rejection_is_labelled_conflict() {
    let reason = format!(
        "{}{}",
        kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX,
        "0190a4b2-0000-7000-8000-000000000000"
    );
    let outcome = PushOutcome::Rejected { reason };
    assert_eq!(
        push_outcome_label(&outcome),
        "conflict",
        "a replay the server already holds is a conflict, not a rejection"
    );
}

/// A genuine rejection is labelled `rejected` — the carve-out must not
/// swallow real failures. Both non-duplicate reasons the handler can
/// produce are covered.
#[test]
fn genuine_rejection_is_labelled_rejected() {
    for reason in [
        "invalid id: not-a-uuid",
        "missing batch outcome for 0190a4b2",
        "pg insert failed: deadlock detected",
    ] {
        let outcome = PushOutcome::Rejected {
            reason: reason.into(),
        };
        assert_eq!(
            push_outcome_label(&outcome),
            "rejected",
            "{reason:?} is not a replay and must not be labelled conflict"
        );
    }
}

/// The predicate is `starts_with`, so the classification must be ANCHORED:
/// a reason that merely mentions a duplicate id is still a rejection.
#[test]
fn duplicate_prefix_in_the_middle_is_labelled_rejected() {
    let outcome = PushOutcome::Rejected {
        reason: "pg insert failed: duplicate id: retried".into(),
    };
    assert_eq!(
        push_outcome_label(&outcome),
        "rejected",
        "only a reason that BEGINS with the prefix is a replay"
    );
}

/// `Accepted` and `Conflict` keep their labels.
#[test]
fn accepted_and_conflict_labels_are_unchanged() {
    assert_eq!(push_outcome_label(&PushOutcome::Accepted), "accepted");
    let server_copy = kasirmu_core::offline::OfflineQueueItem::new("sale.create", "{}");
    assert_eq!(
        push_outcome_label(&PushOutcome::Conflict(server_copy)),
        "conflict"
    );
}

/// C50 (3): the two sides SHARE the rule rather than agreeing by luck.
///
/// The classifier must call the client's predicate, and the prefix the
/// producer formats into its reason must be the same constant — so a reword
/// of `DUPLICATE_ID_REJECTION_PREFIX` moves both sides at once and cannot
/// silently split the metric from the thing it measures.
///
/// Asserted on the SOURCE, because the coupling is a compile-time fact that
/// no runtime value can distinguish: two independent literals that happen to
/// be equal today behave identically at runtime and diverge tomorrow. This
/// pins the call, not the current equality.
#[test]
fn metric_classifier_shares_the_client_predicate() {
    let src = include_str!("sync_api.rs");
    let classifier = src
        .split("fn push_outcome_label(")
        .nth(1)
        .expect("push_outcome_label must exist in sync_api.rs");
    assert!(
        classifier.contains("kasirmu_core::sync_client::is_duplicate_id_rejection"),
        "the metric classifier must call the shared predicate, not re-type the prefix"
    );
    assert!(
        !classifier.contains("starts_with(\"duplicate id:\")"),
        "the hand-written prefix literal must not come back"
    );

    // The PRODUCER side: C50 pinned these by VALUE ("the fence forbids changing
    // them"), which caught a one-sided reword but could not stop a producer from
    // re-typing the literal. C50b lifted that fence so every site calls the
    // constant, which SUBSUMES the value check: a source naming the constant
    // necessarily contains its value, and one that copies the value without
    // naming it is caught by `every_duplicate_id_producer_calls_the_shared_constant`.
    // Kept as the weaker belt-and-braces assertion rather than deleted, because it
    // still fails loudly and by name if a producer is reverted to a literal.
    for (name, producer) in [
        ("sync_store/sqlite.rs", include_str!("sync_store/sqlite.rs")),
        ("sync_store/pg.rs", include_str!("sync_store/pg.rs")),
        ("sync_store/push.rs", include_str!("sync_store/push.rs")),
    ] {
        assert!(
            producer.contains("DUPLICATE_ID_REJECTION_PREFIX")
                || producer.contains(kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX),
            "{name} must take its prefix from the shared constant, by name or by value; if it was reworded, reword it there too"
        );
    }
}

/// C50b: the producers must CALL the constant, not merely contain its value.
///
/// The pin above is honest about its own limit -- it checks that each producer's
/// source contains the constant's VALUE verbatim, which catches a reword moving
/// one side only, but cannot stop a producer from re-typing the literal. C50's
/// fence forbade changing those files; that fence is now lifted, so this asserts
/// the stronger property: one constant PRODUCES and CLASSIFIES the reason, so a
/// change moves both ends by construction rather than by agreement.
///
/// Why an `include_str!` assertion and not a behavioural one: the coupling is a
/// compile-time fact. Two independent literals that happen to be equal today
/// produce byte-identical reasons at runtime and diverge tomorrow, so no
/// assertion on the OUTPUT can distinguish the shapes this test must tell apart.
#[test]
fn every_duplicate_id_producer_calls_the_shared_constant() {
    // Every site that builds a duplicate-id reason, by file. The fallback
    // arms were missed by the original item, which named only the two
    // backend modules -- they now share `duplicate_outcome` in
    // `sync_store/push.rs`.
    for (name, producer) in [
        ("sync_store/sqlite.rs", include_str!("sync_store/sqlite.rs")),
        ("sync_store/pg.rs", include_str!("sync_store/pg.rs")),
        ("sync_store/push.rs", include_str!("sync_store/push.rs")),
    ] {
        assert!(
            producer.contains("DUPLICATE_ID_REJECTION_PREFIX"),
            "{name} must build its reason FROM the shared constant, not a copy of its value"
        );
        assert!(
            !producer.contains("\"duplicate id:\""),
            "{name} still types the literal; the constant must be the only author of the prefix"
        );
    }
    // And the classifier side, so both halves of C50/C50b are covered by one leg.
    // Scoped to the FUNCTION, not the file: `sync_api.rs` quotes the old literal in
    // the doc comment that explains the C50 fix, and a file-wide assertion would
    // forbid the comment that records why the code changed. The sibling pin below
    // scopes the same way for the same reason.
    let api = include_str!("sync_api.rs");
    let classifier = api
        .split("fn push_outcome_label(")
        .nth(1)
        .expect("push_outcome_label must exist in sync_api.rs");
    assert!(
        !classifier.contains("starts_with(\"duplicate id:\")"),
        "the classifier must not re-type the prefix either"
    );
}

// ── Conflict review routes (ADR #43 conflict surface) ─────────────────────

/// `GET /api/sync/conflicts` is registered and tenant-scoped: an empty
/// tenant yields a well-formed list with count 0. This is the HTTP half of
/// the conflict surface pinning that the persistence + endpoint pair the
/// `conflict_resolution.rs` `next:` note used to ask for is actually wired.
#[tokio::test]
async fn list_conflicts_route_is_registered_and_empty_by_default() {
    let app = test_router();
    let req = authed(
        axum::http::Method::GET,
        "/api/sync/conflicts",
        Some("tenant-a"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["count"], 0, "a fresh tenant has no flagged conflicts");
    assert!(
        json["conflicts"]
            .as_array()
            .expect("conflicts is an array")
            .is_empty(),
        "the list must be present and empty, not absent"
    );
}

/// `POST /api/sync/conflicts/:id/resolve` reports 404 for an id that does
/// not exist rather than 500 or a silent success. The route must be
/// registered for the resolve half of the surface to be reachable at all.
#[tokio::test]
async fn resolve_conflict_route_reports_404_for_an_unknown_id() {
    let app = test_router();
    let req = authed_post(
        "/api/sync/conflicts/does-not-exist/resolve",
        r#"{"resolution":"keep-local"}"#,
        Some("tenant-a"),
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::NOT_FOUND,
        "an unknown conflict id is a 404, not a server error"
    );
}

// ── G3.5 min-version floor (426) ──────────────────────────────

fn test_router_with_floor(min: Option<&str>) -> Router {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    sync_router_with_floor(state, false, None, min.map(str::to_owned))
}

async fn status_with_version(
    app: Router,
    version: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let token = test_token(Some("default"));
    let mut builder = Request::builder()
        .method("GET")
        .uri("/api/sync/status")
        .header("Authorization", format!("Bearer {token}"));
    if let Some(v) = version {
        builder = builder.header("x-kasirmu-app-version", v);
    }
    let resp = app
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap_or_default())
}

#[tokio::test]
async fn version_floor_below_min_gets_426_upgrade_required() {
    let (status, json) =
        status_with_version(test_router_with_floor(Some("0.1.0")), Some("0.0.43")).await;
    assert_eq!(status, StatusCode::UPGRADE_REQUIRED);
    assert_eq!(json["error"], "upgrade_required");
    assert_eq!(json["min_app_version"], "0.1.0");
    assert_eq!(json["app_version"], "0.0.43");
}

#[tokio::test]
async fn version_floor_at_and_above_min_pass() {
    for v in ["0.1.0", "0.1.1", "1.0.0", "0.2"] {
        let (status, _) = status_with_version(test_router_with_floor(Some("0.1.0")), Some(v)).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "version {v} must pass the 0.1.0 floor"
        );
    }
}

#[tokio::test]
async fn version_floor_missing_or_garbage_version_gets_426() {
    for v in [None, Some(""), Some("banana"), Some("0.x.1")] {
        let (status, json) = status_with_version(test_router_with_floor(Some("0.1.0")), v).await;
        assert_eq!(
            status,
            StatusCode::UPGRADE_REQUIRED,
            "version {v:?} cannot prove it meets the floor"
        );
        assert_eq!(json["error"], "upgrade_required");
    }
}

#[tokio::test]
async fn version_floor_unset_is_permissive() {
    for v in [None, Some("0.0.1"), Some("banana")] {
        let (status, _) = status_with_version(test_router_with_floor(None), v).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "no floor configured must permit {v:?}"
        );
    }
}

#[test]
fn parse_app_version_shapes() {
    assert_eq!(parse_app_version("0.0.43"), Some(vec![0, 0, 43]));
    assert_eq!(parse_app_version("1.2"), Some(vec![1, 2]));
    assert_eq!(parse_app_version("1.2.3-beta.1"), Some(vec![1, 2, 3]));
    assert_eq!(parse_app_version(""), None);
    assert_eq!(parse_app_version("1..2"), None);
    assert_eq!(parse_app_version("v1.2.3"), None);
}

// ── Push semantic caps + pull page byte budget (parser hardening) ───
//
// Client contract: at most 100 items per push
// (DEFAULT_MAX_OUTBOX_BATCH_ITEMS on both the daemon and legacy
// paths), daemon batches at most 64 KiB estimated. The server must
// enforce semantic caps itself — a body limit alone admits thousands
// of tiny items or one giant payload, and the pull page (500 items)
// had no byte bound at all.

fn capped_push_item(id: &str, action: &str, payload: &str) -> String {
    format!(
        r#"{{"id":"{id}","action":"{action}","payload":"{payload}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}"#
    )
}

#[tokio::test]
async fn push_over_item_count_cap_is_413() {
    let app = test_router();
    let items: Vec<String> = (0..101)
        .map(|_| capped_push_item(&uuid::Uuid::now_v7().to_string(), "create", "{}"))
        .collect();
    let body = format!("[{}]", items.join(","));
    let resp = app
        .oneshot(authed_post("/api/sync/push", &body, Some("default")))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::PAYLOAD_TOO_LARGE,
        "101 items exceeds the 100-item client batch contract"
    );
}

#[tokio::test]
async fn push_at_item_count_cap_is_accepted() {
    let app = test_router();
    let items: Vec<String> = (0..100)
        .map(|_| capped_push_item(&uuid::Uuid::now_v7().to_string(), "create", "{}"))
        .collect();
    let body = format!("[{}]", items.join(","));
    let resp = app
        .oneshot(authed_post("/api/sync/push", &body, Some("default")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "100 items is the contract");
}

#[tokio::test]
async fn push_body_over_route_limit_is_413() {
    let app = test_router();
    // One item, payload past the 1 MiB route body limit (16x the
    // 64 KiB daemon batch): refused at the extractor, before parse.
    let payload = "x".repeat(1024 * 1024 + 100);
    let body = format!(
        "[{}]",
        capped_push_item(&uuid::Uuid::now_v7().to_string(), "create", &payload)
    );
    let resp = app
        .oneshot(authed_post("/api/sync/push", &body, Some("default")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn push_item_over_payload_cap_rejected_per_item_sibling_accepted() {
    let app = test_router();
    // 600 KiB payload: inside the 1 MiB body limit, past the 512 KiB
    // per-payload cap (8x a whole daemon batch — no legitimate single
    // mutation approaches it). Per-item rejection, not a batch 413:
    // the sibling must still land, and the poison item gets a verdict
    // instead of blocking the queue behind it forever.
    let big = capped_push_item(
        &uuid::Uuid::now_v7().to_string(),
        "create",
        &"x".repeat(600 * 1024),
    );
    let small = capped_push_item(&uuid::Uuid::now_v7().to_string(), "create", "{}");
    let body = format!("[{big},{small}]");
    let resp = app
        .oneshot(authed_post("/api/sync/push", &body, Some("default")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let push_resp: PushResponse = serde_json::from_slice(&bytes).unwrap();
    match &push_resp.results[0] {
        PushOutcome::Rejected { reason } => {
            assert!(reason.contains("payload"), "reason names the cap: {reason}")
        }
        other => panic!("oversized payload must be rejected, got {other:?}"),
    }
    assert!(matches!(push_resp.results[1], PushOutcome::Accepted));
}

#[tokio::test]
async fn push_item_over_action_and_id_caps_rejected_without_echoing_them() {
    let app = test_router();
    let long_action = capped_push_item(&uuid::Uuid::now_v7().to_string(), &"a".repeat(300), "{}");
    let long_id = capped_push_item(&"i".repeat(200), "create", "{}");
    let body = format!("[{long_action},{long_id}]");
    let resp = app
        .oneshot(authed_post("/api/sync/push", &body, Some("default")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let push_resp: PushResponse = serde_json::from_slice(&bytes).unwrap();
    for (idx, needle) in [(0, "action"), (1, "id")] {
        match &push_resp.results[idx] {
            PushOutcome::Rejected { reason } => {
                assert!(reason.contains(needle), "reason names {needle}: {reason}");
                assert!(
                    reason.len() < 200,
                    "reason must not echo the oversized value: {} bytes",
                    reason.len()
                );
            }
            other => panic!("item {idx} must be rejected, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn pull_page_byte_budget_trims_and_cursor_continues() {
    let state = SyncState {
        db: Arc::new(Mutex::new(fresh_db())),
        snapshot_cache: SnapshotCache::default(),
        rate_limiter: RateLimiterState::new(),
        pg: None,
        skip_push_validation: false,
        tenant_count_cache: TenantCountCache::default(),
    };
    let app = test_router_with_state(state.clone());
    // 20 rows x 100 KiB payload: under the 500-item page count, far
    // over any sane page byte budget once envelope/escaping is charged.
    {
        let conn = state.db.lock().await;
        let payload = "x".repeat(100 * 1024);
        for i in 0..20 {
            conn.execute(
                "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
                 VALUES (?1, 'act', ?2, 'pending', ?3, 'tenant-a')",
                rusqlite::params![
                    format!("big-{i:02}"),
                    payload,
                    format!("2026-01-01T00:{i:02}:00Z")
                ],
            )
            .unwrap();
        }
    }
    let resp = app
        .clone()
        .oneshot(authed_post(
            "/api/sync/pull",
            r#"{"since":null}"#,
            Some("tenant-a"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let page: PullResponse = serde_json::from_slice(&bytes).unwrap();
    assert!(
        !page.items.is_empty() && page.items.len() < 20,
        "page must trim to the byte budget but always progress, got {}",
        page.items.len()
    );
    let cursor = page
        .next_cursor
        .clone()
        .expect("trimmed page must carry a continuation cursor");
    let body = serde_json::json!({ "since": null, "cursor": cursor }).to_string();
    let resp = app
        .oneshot(authed_post("/api/sync/pull", &body, Some("tenant-a")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let rest: PullResponse = serde_json::from_slice(&bytes).unwrap();
    let mut ids: Vec<&str> = page
        .items
        .iter()
        .chain(rest.items.iter())
        .map(|i| i.id.as_str())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 20, "cursor continuation returns every row once");
}

/// A garbage or far-future anchor sorts above every real stamp as
/// text, so the pull answered an empty 200 and the client believed it
/// was current forever. It must take the recoverable 410 instead,
/// even when rows are retained.
#[tokio::test]
async fn pull_returns_410_for_garbage_or_future_anchor_with_rows_retained() {
    for since in ["zzzz", "9999-01-01T00:00:00Z", ""] {
        let state = SyncState {
            db: Arc::new(Mutex::new(fresh_db())),
            snapshot_cache: SnapshotCache::default(),
            rate_limiter: RateLimiterState::new(),
            pg: None,
            skip_push_validation: false,
            tenant_count_cache: TenantCountCache::default(),
        };
        let app = test_router_with_state(state.clone());
        {
            let conn = state.db.lock().await;
            conn.execute(
                "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
                 VALUES ('a1', 'act', '{}', 'pending', '2026-04-15T00:00:00.000Z', 'default')",
                [],
            )
            .unwrap();
        }
        let req = authed_post(
            "/api/sync/pull",
            &format!(r#"{{"since":"{since}"}}"#),
            Some("default"),
        );
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::GONE,
            "since={since:?} must fail closed"
        );
    }
}

/// A garbage cursor used to be dropped (no pipe) or compared as text
/// above every row (pipe with garbage stamp): either way the page
/// stream silently ended or restarted. A persisted cursor the server
/// cannot order must take the recoverable 410, not an empty 200.
#[tokio::test]
async fn pull_returns_410_for_garbage_cursor() {
    for cursor in [
        "not-a-cursor",
        "zzzz|a1",
        "9999-01-01T00:00:00Z|a1",
        "|a1",
        "2026-04-15T00:00:00.000Z|",
    ] {
        let state = SyncState {
            db: Arc::new(Mutex::new(fresh_db())),
            snapshot_cache: SnapshotCache::default(),
            rate_limiter: RateLimiterState::new(),
            pg: None,
            skip_push_validation: false,
            tenant_count_cache: TenantCountCache::default(),
        };
        let app = test_router_with_state(state.clone());
        {
            let conn = state.db.lock().await;
            conn.execute(
                "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
                 VALUES ('a1', 'act', '{}', 'pending', '2026-04-15T00:00:00.000Z', 'default')",
                [],
            )
            .unwrap();
        }
        let req = authed_post(
            "/api/sync/pull",
            &format!(r#"{{"since":null,"cursor":"{cursor}"}}"#),
            Some("default"),
        );
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::GONE,
            "cursor={cursor:?} must fail closed"
        );
    }
}
