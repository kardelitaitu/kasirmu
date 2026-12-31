use super::*;
use crate::DEFAULT_CORS_ORIGINS;
use crate::router;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use std::sync::Arc;
use tokio::sync::Mutex;
use tower::ServiceExt;

fn test_app() -> axum::Router {
    let conn = kasirmu_core::migrations::fresh_db();
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        pg: None,
        admin_key: None,
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };
    router(state)
}

async fn body_json(resp: axum::response::Response) -> serde_json::Value {
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("parse JSON body")
}

fn put_plan(uri: &str, body: &str, admin_key: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("PUT")
        .uri(uri)
        .header("Content-Type", "application/json");
    if let Some(key) = admin_key {
        builder = builder.header("X-Admin-Key", key);
    }
    builder.body(Body::from(body.to_owned())).unwrap()
}

fn authed_get(uri: &str, tenant_id: Option<&str>) -> Request<Body> {
    let token = crate::auth::create_token("test", Some(1), tenant_id, None)
        .unwrap()
        .token;
    Request::builder()
        .method("GET")
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

// ── Self plan read (ADR sync-plan-gating follow-up) ──────────

#[tokio::test]
async fn get_my_plan_returns_pro_after_set() {
    let app = test_app();
    // Seed a pro plan for tenant-a via the admin endpoint.
    let resp = app
        .clone()
        .oneshot(put_plan(
            "/api/v1/tenants/tenant-a/plan",
            r#"{"plan":"pro"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = app
        .oneshot(authed_get("/api/v1/tenants/me/plan", Some("tenant-a")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["tenant_id"], "tenant-a");
    assert_eq!(json["plan"], "pro");
}

#[tokio::test]
async fn get_my_plan_defaults_to_free_when_no_row() {
    let app = test_app();
    let resp = app
        .oneshot(authed_get("/api/v1/tenants/me/plan", Some("tenant-nobody")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["tenant_id"], "tenant-nobody");
    assert_eq!(json["plan"], "free", "missing row must fail closed to free");
}

#[tokio::test]
async fn get_my_plan_requires_auth() {
    let app = test_app();
    let req = Request::builder()
        .method("GET")
        .uri("/api/v1/tenants/me/plan")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn set_plan_pro_returns_stored_plan() {
    let app = test_app();
    let resp = app
        .oneshot(put_plan(
            "/api/v1/tenants/tenant-a/plan",
            r#"{"plan":"pro"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["tenant_id"], "tenant-a");
    assert_eq!(json["plan"], "pro");
}

#[tokio::test]
async fn set_plan_free_accepted() {
    let app = test_app();
    let resp = app
        .oneshot(put_plan(
            "/api/v1/tenants/tenant-a/plan",
            r#"{"plan":"free"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["plan"], "free");
}

#[tokio::test]
async fn set_plan_unknown_plan_rejected() {
    let app = test_app();
    let resp = app
        .oneshot(put_plan(
            "/api/v1/tenants/tenant-a/plan",
            r#"{"plan":"enterprise"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "unknown_plan");
}

#[tokio::test]
async fn set_plan_rejects_invalid_tenant_id() {
    let app = test_app();
    // Same charset rule as settings.rs — a tenant ID outside `[A-Za-z0-9_-]`
    // or longer than 64 must be rejected before touching the store. Use an
    // overlong (65-char) ID: it is URI-safe, so the request builds, and
    // `valid_tenant` rejects it.
    let tenant = "t".repeat(65);
    let uri = format!("/api/v1/tenants/{tenant}/plan");
    let resp = app
        .oneshot(put_plan(&uri, r#"{"plan":"pro"}"#, None))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_tenant");
}

#[tokio::test]
async fn set_plan_requires_admin_key_when_configured() {
    let conn = kasirmu_core::migrations::fresh_db();
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        pg: None,
        admin_key: Some("super-secret".to_string()),
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };
    let app = router(state);

    // No key → 401.
    let resp = app
        .clone()
        .oneshot(put_plan(
            "/api/v1/tenants/tenant-a/plan",
            r#"{"plan":"pro"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Wrong key → 401.
    let resp = app
        .clone()
        .oneshot(put_plan(
            "/api/v1/tenants/tenant-a/plan",
            r#"{"plan":"pro"}"#,
            Some("wrong-key"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Correct key → 200.
    let resp = app
        .oneshot(put_plan(
            "/api/v1/tenants/tenant-a/plan",
            r#"{"plan":"pro"}"#,
            Some("super-secret"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// A broken plan store is a 500 naming the phase — never "free"
/// (which would silently downgrade a paying tenant's panel and sync
/// gate) and never a 200 on a write that did not land.
#[tokio::test]
async fn plan_db_failure_is_500_not_free() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("DROP TABLE tenant_plans").unwrap();
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        pg: None,
        admin_key: None,
        api_secret: String::default(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };
    let app = router(state);

    let resp = app
        .clone()
        .oneshot(authed_get("/api/v1/tenants/me/plan", Some("tenant-a")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "plan_read_failed");

    let resp = app
        .oneshot(put_plan(
            "/api/v1/tenants/tenant-a/plan",
            r#"{"plan":"pro"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "plan_update_failed");
}

/// Defence in depth, handler level: through `router(...)` the admin
/// middleware answers 401 first, so the in-handler check only runs
/// when a mount wires this handler without that middleware. Pin it
/// directly — and prove the refused write assigned no plan.
#[tokio::test]
async fn set_plan_handler_refuses_without_admin_key_even_unmounted() {
    let mut state = AppState::test(kasirmu_core::migrations::fresh_db());
    state.admin_key = Some("super-secret".to_string());

    for headers in [HeaderMap::new(), {
        let mut h = HeaderMap::new();
        h.insert("x-admin-key", "wrong".parse().unwrap());
        h
    }] {
        let resp = set_tenant_plan_handler(
            State(state.clone()),
            headers,
            Path("tenant-a".to_string()),
            Json(SetPlanRequest { plan: "pro".into() }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body_json(resp).await["error"], "invalid_admin_key");
    }

    // No plan was assigned: the tenant still reads as free.
    let db = state.db.lock().await;
    let store = kasirmu_core::db::Store::new(&db);
    assert!(store.get_tenant_plan("tenant-a").unwrap().is_none());
}

/// A lazily-built pool pointed at an unreachable port: nothing connects
/// until `get()`, which then fails — the storage-error shape.
fn unreachable_pg_pool() -> deadpool_postgres::Pool {
    use deadpool_postgres::Manager;
    use std::str::FromStr;
    let config = tokio_postgres::Config::from_str("postgres://nobody@127.0.0.1:1/none")
        .expect("valid postgres URL");
    let manager = Manager::new(config, tokio_postgres::NoTls);
    deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .build()
        .expect("pool build")
}

const DEAD_PG_SECRET: &str = "dead-pg-plan-test-secret-32b-ok!";

fn dead_pg_app() -> axum::Router {
    let mut state = AppState::test(kasirmu_core::migrations::fresh_db());
    state.pg = Some(unreachable_pg_pool());
    state.api_secret = DEAD_PG_SECRET.to_string();
    // Revocation is consulted on every authenticated request and fails
    // closed when its store is unreadable. Pre-install the SQLite
    // backend under this test's unique secret (first registration
    // wins) so auth reads revocation from SQLite while the plan read
    // still hits the dead PG pool -- the failure under test.
    crate::revocation::install_backend(
        DEAD_PG_SECRET,
        crate::revocation::Backend::Sqlite(state.db.clone()),
    );
    router(state)
}

fn authed_get_with_secret(uri: &str, tenant_id: Option<&str>, secret: &str) -> Request<Body> {
    let token = crate::auth::create_token("test", Some(1), tenant_id, Some(secret))
        .unwrap()
        .token;
    Request::builder()
        .method("GET")
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

/// A PG storage failure on the plan read must surface as a retryable
/// 500, never as the missing-row answer: `get_my_plan` defaults a
/// missing row to Free, so a swallowed error would silently tell a
/// paying tenant (and the panel rendering its upgrade prompt) that
/// the tenant is on Free while sync gating reads the same store.
#[tokio::test]
async fn get_my_plan_pg_storage_failure_is_500_not_free() {
    let resp = dead_pg_app()
        .oneshot(authed_get_with_secret(
            "/api/v1/tenants/me/plan",
            Some("tenant-a"),
            DEAD_PG_SECRET,
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "a dead PG pool is not a missing plan row"
    );
    assert_eq!(body_json(resp).await["error"], "plan_read_failed");
}

/// The write door mirrors the read: assigning Pro over a dead pool
/// must not answer 200 with the stored plan, or the admin believes
/// the upgrade landed while gating still reads the old row.
#[tokio::test]
async fn set_plan_pg_storage_failure_is_500_not_stored() {
    let resp = dead_pg_app()
        .oneshot(put_plan(
            "/api/v1/tenants/tenant-a/plan",
            r#"{"plan":"pro"}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "a dead PG pool cannot store a plan assignment"
    );
    assert_eq!(body_json(resp).await["error"], "plan_update_failed");
}
