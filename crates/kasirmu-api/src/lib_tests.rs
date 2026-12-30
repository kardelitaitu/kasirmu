use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_API_SECRET_ENV: &str = "OZ_API_SECRET";
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

/// Helper: open an in-memory connection with all migrations pre-applied.
fn fresh_conn() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

/// Helper: build a router backed by an empty in-memory database.
fn test_app() -> Router {
    let state = AppState::test(fresh_conn());
    router(state)
}

/// Helper: build a router with an operator admin key configured (D1
/// residual — master-data writes require `X-Admin-Key` when set).
fn test_app_with_admin_key() -> Router {
    let mut state = AppState::test(fresh_conn());
    state.admin_key = Some("operator-key".into());
    router(state)
}

/// Helper: build a router with seeded products, categories, and inventory.
fn test_app_seeded() -> Router {
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour) VALUES
            ('cat-drinks', 'Drinks',  '#06b6d4'),
            ('cat-food',   'Food',    '#f97316');
         INSERT INTO products (id, sku, name, price_minor, currency, category_id) VALUES
            ('prod-1', 'DRINK-001', 'Espresso',        350, 'USD', 'cat-drinks'),
            ('prod-2', 'FOOD-001',  'Bagel',           450, 'USD', 'cat-food'),
            ('prod-3', 'DRINK-002', 'Green Tea',       275, 'USD', 'cat-drinks');
         INSERT INTO inventory (product_id, qty) VALUES
            ('prod-1', 50),
            ('prod-2', 12);",
    )
    .unwrap();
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

// ── Helpers ───────────────────────────────────────────────────

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("parse JSON body")
}

fn auth_get(uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

fn post_json(uri: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

// ── Health endpoint ──────────────────────────────────────────

#[tokio::test]
async fn health_returns_ok() {
    let req = Request::builder()
        .uri("/api/v1/health")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn health_returns_json_with_status_and_version() {
    let req = Request::builder()
        .uri("/api/v1/health")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    let json = body_json(resp).await;
    assert_eq!(json["status"], "ok");
    assert!(json["version"].is_string(), "version should be a string");
}

// ── Token endpoint ───────────────────────────────────────────

#[tokio::test]
async fn token_creation_returns_200() {
    let req = post_json("/api/v1/tokens", r#"{"label":"test","expiry_hours":1}"#);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn token_creation_returns_token_fields() {
    let req = post_json(
        "/api/v1/tokens",
        r#"{"label":"my-script","expiry_hours":8}"#,
    );
    let resp = test_app().oneshot(req).await.unwrap();
    let json = body_json(resp).await;
    let token = &json["token"];
    assert!(token["token"].is_string(), "token field should be a string");
    assert!(
        token["expires_at"].is_string(),
        "expires_at should be a string"
    );
    assert!(token["token_id"].is_string(), "token_id should be a string");
}

#[tokio::test]
async fn token_creation_with_default_expiry() {
    let req = post_json("/api/v1/tokens", r#"{"label":"no-expiry"}"#);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(json["token"]["token"].is_string());
}

#[tokio::test]
async fn token_creation_missing_label_returns_error() {
    let req = post_json("/api/v1/tokens", r#"{}"#);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn token_creation_invalid_json() {
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/tokens")
        .header("Content-Type", "application/json")
        .body(Body::from("not json"))
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn token_creation_wrong_method_get() {
    let req = Request::builder()
        .method("GET")
        .uri("/api/v1/tokens")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn token_creation_empty_body() {
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/tokens")
        .header("Content-Type", "application/json")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn token_creation_wrong_content_type() {
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/tokens")
        .header("Content-Type", "text/plain")
        .body(Body::from(r#"{"label":"test"}"#))
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn two_tokens_have_different_values() {
    let app = test_app();
    let req1 = post_json("/api/v1/tokens", r#"{"label":"a"}"#);
    let req2 = post_json("/api/v1/tokens", r#"{"label":"b"}"#);
    let json1 = body_json(app.clone().oneshot(req1).await.unwrap()).await;
    let json2 = body_json(app.oneshot(req2).await.unwrap()).await;
    assert_ne!(
        json1["token"]["token"].as_str(),
        json2["token"]["token"].as_str(),
        "two tokens should have different JWT strings"
    );
    assert_ne!(
        json1["token"]["token_id"].as_str(),
        json2["token"]["token_id"].as_str(),
        "two tokens should have different IDs"
    );
}

// ── Auth middleware ───────────────────────────────────────────

#[tokio::test]
async fn protected_route_rejects_without_token() {
    let req = Request::builder()
        .uri("/api/v1/products")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn protected_route_accepts_valid_token() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/products", &token.token);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn protected_route_rejects_expired_token() {
    let token = auth::create_token("expired", Some(-1), None, None).unwrap();
    let req = auth_get("/api/v1/products", &token.token);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn protected_route_rejects_malformed_header() {
    let req = Request::builder()
        .uri("/api/v1/products")
        .header("Authorization", "NotBearer xyz")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn protected_route_rejects_empty_auth_header() {
    let req = Request::builder()
        .uri("/api/v1/products")
        .header("Authorization", "")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn protected_route_rejects_garbage_token() {
    let req = auth_get("/api/v1/products", "not.a.real.jwt");
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn protected_route_rejects_tampered_token() {
    let token = auth::create_token("tamper", Some(24), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/products", &format!("{}x", token.token));
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ── Structured 401 bodies (ADR sync-auth-hardening P4) ────────

#[tokio::test]
async fn missing_token_reports_missing_token_body() {
    let req = Request::builder()
        .uri("/api/v1/products")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let json = body_json(resp).await;
    assert_eq!(
        json["error"], "missing_token",
        "no header must report missing_token, not token_expired"
    );
}

#[tokio::test]
async fn expired_token_reports_token_expired_body() {
    let token = auth::create_token("expired", Some(-1), None, None).unwrap();
    let req = auth_get("/api/v1/products", &token.token);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let json = body_json(resp).await;
    assert_eq!(
        json["error"], "token_expired",
        "an expired signature must report token_expired so the client refreshes"
    );
}

#[tokio::test]
async fn garbage_token_reports_invalid_token_body() {
    let req = auth_get("/api/v1/products", "not.a.real.jwt");
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let json = body_json(resp).await;
    assert_eq!(
        json["error"], "invalid_token",
        "a malformed token must NOT report token_expired"
    );
}

#[tokio::test]
async fn tampered_token_reports_invalid_token_body() {
    let token = auth::create_token("tamper", Some(24), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/products", &format!("{}x", token.token));
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let json = body_json(resp).await;
    assert_eq!(
        json["error"], "invalid_token",
        "a tampered signature must NOT report token_expired"
    );
}

#[tokio::test]
async fn expired_token_response_carries_www_authenticate() {
    let token = auth::create_token("expired", Some(-1), None, None).unwrap();
    let req = auth_get("/api/v1/products", &token.token);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(
        resp.headers().get(axum::http::header::WWW_AUTHENTICATE),
        Some(&axum::http::HeaderValue::from_static("Bearer")),
        "P4 responses must advertise Bearer auth"
    );
}

// ── Product endpoints (empty DB) ─────────────────────────────

#[tokio::test]
async fn products_list_returns_empty_array() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/products", &token.token);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    // Spec 0046b §3.4: the snapshot is wrapped with the missing_hashes nudge.
    assert!(
        json["products"].is_array(),
        "should return a products array"
    );
    assert_eq!(
        json["products"].as_array().unwrap().len(),
        0,
        "should be empty"
    );
    assert!(json["missing_hashes"].is_null() || json["missing_hashes"].is_array());
}

#[tokio::test]
async fn product_get_by_sku_requires_auth() {
    let req = Request::builder()
        .uri("/api/v1/products/ABC123")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn product_get_by_sku_returns_null_for_unknown() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/products/ABC123", &token.token);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(json.is_null(), "should return null for unknown SKU");
}

// ── Product endpoints (seeded DB) ────────────────────────────

#[tokio::test]
async fn products_list_returns_seeded_products() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/products", &token.token);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let arr = json["products"].as_array().unwrap();
    assert_eq!(arr.len(), 3, "should return 3 seeded products");
    assert!(json["missing_hashes"].is_null() || json["missing_hashes"].is_array());
}

#[tokio::test]
async fn product_get_by_sku_returns_detail_with_stock() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/products/DRINK-001", &token.token);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["sku"], "DRINK-001");
    assert_eq!(json["name"], "Espresso");
    assert_eq!(json["price"]["minor_units"], 350);
    assert_eq!(json["price"]["currency"], "USD");
    assert_eq!(json["category_id"], "cat-drinks");
    assert_eq!(json["category_name"], "Drinks");
    assert_eq!(json["stock_qty"], 50);
    // New fields from the Product domain type.
    assert_eq!(json["id"], "prod-1");
    assert!(json["barcode"].is_null());
    assert!(json["created_at"].is_string());
    assert!(json["updated_at"].is_string());
}

#[tokio::test]
async fn product_get_by_sku_returns_null_for_existing_but_unstocked() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    // DRINK-002 exists but has no inventory row.
    let req = auth_get("/api/v1/products/DRINK-002", &token.token);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["sku"], "DRINK-002");
    assert_eq!(json["name"], "Green Tea");
    assert_eq!(json["price"]["minor_units"], 275);
    assert!(json["stock_qty"].is_null(), "no inventory row → null stock");
}

// ── Product creation endpoint ───────────────────────────────

fn auth_post_json(uri: &str, token: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn create_product_returns_201() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body =
        r#"{"sku":"NEW-001","name":"New Item","price":{"minor_units":199,"currency":"USD"}}"#;
    let req = auth_post_json("/api/v1/products", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn create_product_returns_fields() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"sku":"NEW-002","name":"Widget","price":{"minor_units":499,"currency":"USD"},"category_id":"cat-drinks","barcode":"5901234123457"}"#;
    let req = auth_post_json("/api/v1/products", &token.token, body);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["sku"], "NEW-002");
    assert_eq!(json["name"], "Widget");
    assert_eq!(json["price"]["minor_units"], 499);
    assert_eq!(json["price"]["currency"], "USD");
    assert_eq!(json["category_id"], "cat-drinks");
    assert_eq!(json["barcode"], "5901234123457");
    assert!(json["id"].is_string());
    assert!(json["created_at"].is_string());
    assert!(json["updated_at"].is_string());
}

#[tokio::test]
async fn create_product_with_initial_stock() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"sku":"STOCKED-1","name":"Stocked","price":{"minor_units":100,"currency":"USD"},"initial_stock":25}"#;
    let req = auth_post_json("/api/v1/products", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["stock_qty"], 25);
}

#[tokio::test]
async fn create_product_with_zero_stock_no_inventory_row() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"sku":"NOSTOCK-1","name":"NoStock","price":{"minor_units":100,"currency":"USD"},"initial_stock":0}"#;
    let req = auth_post_json("/api/v1/products", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert!(json["stock_qty"].is_null(), "zero stock → no inventory row");
}

#[tokio::test]
async fn create_product_duplicate_sku_returns_409() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body =
        r#"{"sku":"DRINK-001","name":"Duplicate","price":{"minor_units":100,"currency":"USD"}}"#;
    let req = auth_post_json("/api/v1/products", &token.token, body);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn create_product_requires_auth() {
    let body = r#"{"sku":"NEW-001","name":"New","price":{"minor_units":100,"currency":"USD"}}"#;
    let req = post_json("/api/v1/products", body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn create_product_empty_sku_returns_400() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"sku":"   ","name":"Bad","price":{"minor_units":100,"currency":"USD"}}"#;
    let req = auth_post_json("/api/v1/products", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_product_empty_name_returns_400() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"sku":"SKU-OK","name":"","price":{"minor_units":100,"currency":"USD"}}"#;
    let req = auth_post_json("/api/v1/products", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_product_negative_price_returns_400() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"sku":"SKU-OK","name":"Bad Price","price":{"minor_units":-1,"currency":"USD"}}"#;
    let req = auth_post_json("/api/v1/products", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_product_negative_initial_stock_returns_400() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"sku":"SKU-OK","name":"Bad Stock","price":{"minor_units":100,"currency":"USD"},"initial_stock":-5}"#;
    let req = auth_post_json("/api/v1/products", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ── Stock adjustment endpoint ───────────────────────────────

fn auth_patch_json(uri: &str, token: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method("PATCH")
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn patch_stock_sell_reduces_qty() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"delta":-10}"#;
    let req = auth_patch_json("/api/v1/products/DRINK-001/stock", &token.token, body);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["sku"], "DRINK-001");
    assert_eq!(json["previous_qty"], 50);
    assert_eq!(json["new_qty"], 40);
}

#[tokio::test]
async fn patch_stock_restock_increases_qty() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"delta":25}"#;
    let req = auth_patch_json("/api/v1/products/DRINK-001/stock", &token.token, body);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["previous_qty"], 50);
    assert_eq!(json["new_qty"], 75);
}

#[tokio::test]
async fn patch_stock_oversell_returns_422() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"delta":-100}"#;
    let req = auth_patch_json("/api/v1/products/DRINK-001/stock", &token.token, body);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn patch_stock_unknown_product_returns_404() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"delta":10}"#;
    let req = auth_patch_json("/api/v1/products/NOPE-999/stock", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn patch_stock_no_inventory_row_treats_as_zero() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    // DRINK-002 exists but has no inventory row.
    let body = r#"{"delta":30}"#;
    let req = auth_patch_json("/api/v1/products/DRINK-002/stock", &token.token, body);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["previous_qty"], 0);
    assert_eq!(json["new_qty"], 30);
}

#[tokio::test]
async fn patch_stock_requires_auth() {
    let body = r#"{"delta":10}"#;
    let req = Request::builder()
        .method("PATCH")
        .uri("/api/v1/products/DRINK-001/stock")
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ── Tax rate creation endpoint ──────────────────────────────

#[tokio::test]
async fn create_tax_rate_returns_201() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"name":"VAT 10%","rate_bps":1000,"is_default":true,"is_inclusive":false}"#;
    let req = auth_post_json("/api/v1/tax-rates", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn create_tax_rate_returns_fields() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"name":"GST 5%","rate_bps":500,"is_default":false,"is_inclusive":true}"#;
    let req = auth_post_json("/api/v1/tax-rates", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["name"], "GST 5%");
    assert_eq!(json["rate_bps"], 500);
    assert_eq!(json["is_default"].as_bool(), Some(false));
    assert_eq!(json["is_inclusive"].as_bool(), Some(true));
    assert!(json["id"].is_string());
    assert!(json["created_at"].is_string());
}

#[tokio::test]
async fn create_tax_rate_requires_auth() {
    let body = r#"{"name":"Tax","rate_bps":100,"is_default":false,"is_inclusive":false}"#;
    let req = post_json("/api/v1/tax-rates", body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ── User creation endpoint ───────────────────────────────────

/// Helper: build a router with seeded roles (required for user creation).
fn test_app_with_roles() -> Router {
    let conn = fresh_conn();
    kasirmu_core::db::Store::new(&conn)
        .seed_default_roles()
        .unwrap();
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

#[tokio::test]
async fn create_user_returns_201() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"username":"newstaff","pin_hash":"abc123","display_name":"New Staff","role_id":"role-staff"}"#;
    let req = auth_post_json("/api/v1/users", &token.token, body);
    let resp = test_app_with_roles().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn create_user_returns_fields() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"username":"staff-user","pin_hash":"hash456","display_name":"Staff User","role_id":"role-owner"}"#;
    let req = auth_post_json("/api/v1/users", &token.token, body);
    let resp = test_app_with_roles().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["username"], "staff-user");
    assert_eq!(json["display_name"], "Staff User");
    assert_eq!(json["role_id"], "role-owner");
    assert_eq!(json["is_active"].as_bool(), Some(true));
    assert!(json["id"].is_string());
    assert!(json["created_at"].is_string());
}

#[tokio::test]
async fn create_user_requires_auth() {
    let body =
        r#"{"username":"staff","pin_hash":"hash","display_name":"Staff","role_id":"role-staff"}"#;
    let req = post_json("/api/v1/users", body);
    let resp = test_app_with_roles().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ── Category endpoints ───────────────────────────────────────

#[tokio::test]
async fn categories_list_requires_auth() {
    let req = Request::builder()
        .uri("/api/v1/categories")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn categories_list_returns_empty_array() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/categories", &token.token);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(json.is_array(), "should return a JSON array");
    assert_eq!(json.as_array().unwrap().len(), 0, "should be empty");
}

#[tokio::test]
async fn categories_list_returns_seeded_categories() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/categories", &token.token);
    let resp = test_app_seeded().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    let arr = json.as_array().unwrap();
    assert_eq!(arr.len(), 2, "should return 2 seeded categories");
    assert_eq!(arr[0]["name"], "Drinks");
    assert_eq!(arr[0]["colour"], "#06b6d4");
    assert_eq!(arr[1]["name"], "Food");
    assert_eq!(arr[1]["colour"], "#f97316");
}

// ── Sale endpoints ───────────────────────────────────────────

#[tokio::test]
async fn create_sale_returns_201() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{
        "lines": [
            {"sku": "COFFEE", "qty": 2, "unit_price": {"minor_units": 350, "currency": "USD"}}
        ]
    }"#;
    let req = auth_post_json("/api/v1/sales", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["status"], "pending");
    assert_eq!(json["line_count"], 1);
    assert_eq!(json["total"]["minor_units"], 700);
    assert!(json["id"].is_string());
    assert!(json["lines"].is_array());
    assert_eq!(json["lines"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn create_sale_multi_line() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{
        "lines": [
            {"sku": "COFFEE", "qty": 2, "unit_price": {"minor_units": 350, "currency": "USD"}},
            {"sku": "BAGEL",  "qty": 1, "unit_price": {"minor_units": 450, "currency": "USD"}}
        ]
    }"#;
    let req = auth_post_json("/api/v1/sales", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["line_count"], 2);
    assert_eq!(json["total"]["minor_units"], 1150);
    let lines = json["lines"].as_array().unwrap();
    assert_eq!(lines[0]["line_position"], 1);
    assert_eq!(lines[1]["line_position"], 2);
    assert_eq!(lines[0]["sku"], "COFFEE");
    assert_eq!(lines[1]["sku"], "BAGEL");
}

#[tokio::test]
async fn create_sale_empty_lines_rejected() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let body = r#"{"lines": []}"#;
    let req = auth_post_json("/api/v1/sales", &token.token, body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn create_sale_requires_auth() {
    let body =
        r#"{"lines": [{"sku":"X","qty":1,"unit_price":{"minor_units":100,"currency":"USD"}}]}"#;
    let req = post_json("/api/v1/sales", body);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn get_sale_returns_detail() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    // Create a sale first.
    let create_body = r#"{
        "lines": [
            {"sku": "COFFEE", "qty": 2, "unit_price": {"minor_units": 350, "currency": "USD"}}
        ]
    }"#;
    let app = test_app();
    let create_req = auth_post_json("/api/v1/sales", &token.token, create_body);
    let create_resp = app.clone().oneshot(create_req).await.unwrap();
    let create_json = body_json(create_resp).await;
    let sale_id = create_json["id"].as_str().unwrap().to_string();

    // Fetch the sale.
    let get_req = auth_get(&format!("/api/v1/sales/{sale_id}"), &token.token);
    let get_resp = app.oneshot(get_req).await.unwrap();
    assert_eq!(get_resp.status(), StatusCode::OK);
    let json = body_json(get_resp).await;
    assert_eq!(json["id"], sale_id);
    assert_eq!(json["status"], "pending");
    assert_eq!(json["line_count"], 1);
}

#[tokio::test]
async fn get_sale_not_found_returns_null() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let req = auth_get("/api/v1/sales/nonexistent-id", &token.token);
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert!(json.is_null());
}

#[tokio::test]
async fn get_sale_requires_auth() {
    let req = Request::builder()
        .uri("/api/v1/sales/some-id")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn update_sale_status_pending_to_active() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let app = test_app();

    // Create a sale.
    let create_body = r#"{
        "lines": [{"sku": "TEA", "qty": 1, "unit_price": {"minor_units": 200, "currency": "USD"}}]
    }"#;
    let create_req = auth_post_json("/api/v1/sales", &token.token, create_body);
    let create_resp = app.clone().oneshot(create_req).await.unwrap();
    let sale_id = body_json(create_resp).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Transition to active.
    let patch_body = r#"{"status": "active"}"#;
    let patch_req = auth_patch_json(
        &format!("/api/v1/sales/{sale_id}/status"),
        &token.token,
        patch_body,
    );
    let patch_resp = app.clone().oneshot(patch_req).await.unwrap();
    assert_eq!(patch_resp.status(), StatusCode::OK);
    let json = body_json(patch_resp).await;
    assert_eq!(json["status"], "active");
    assert!(json["updated_at"].is_string());
}

#[tokio::test]
async fn update_sale_status_full_flow() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let app = test_app();

    let create_body = r#"{
        "lines": [{"sku": "A", "qty": 1, "unit_price": {"minor_units": 100, "currency": "USD"}}]
    }"#;
    let create_req = auth_post_json("/api/v1/sales", &token.token, create_body);
    let create_resp = app.clone().oneshot(create_req).await.unwrap();
    let sale_id = body_json(create_resp).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Active -> Completed.
    let r1 = auth_patch_json(
        &format!("/api/v1/sales/{sale_id}/status"),
        &token.token,
        r#"{"status": "active"}"#,
    );
    let resp1 = app.clone().oneshot(r1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);

    let r2 = auth_patch_json(
        &format!("/api/v1/sales/{sale_id}/status"),
        &token.token,
        r#"{"status": "completed"}"#,
    );
    let resp2 = app.clone().oneshot(r2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    assert_eq!(body_json(resp2).await["status"], "completed");
}

#[tokio::test]
async fn update_sale_status_invalid_transition_returns_422() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let app = test_app();

    let create_body = r#"{
        "lines": [{"sku": "B", "qty": 1, "unit_price": {"minor_units": 100, "currency": "USD"}}]
    }"#;
    let create_req = auth_post_json("/api/v1/sales", &token.token, create_body);
    let create_resp = app.clone().oneshot(create_req).await.unwrap();
    let sale_id = body_json(create_resp).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Pending -> Completed is invalid.
    let req = auth_patch_json(
        &format!("/api/v1/sales/{sale_id}/status"),
        &token.token,
        r#"{"status": "completed"}"#,
    );
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn update_sale_status_not_found_returns_404() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let req = auth_patch_json(
        "/api/v1/sales/nope-999/status",
        &token.token,
        r#"{"status": "active"}"#,
    );
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn update_sale_status_requires_auth() {
    let req = Request::builder()
        .method("PATCH")
        .uri("/api/v1/sales/some-id/status")
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"status": "active"}"#))
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ── Memo serving layer (2026-09-07 cloud-read ruling) ─────────────

#[tokio::test]
async fn memo_active_read_requires_auth() {
    let req = Request::builder()
        .uri("/api/v1/memos/active?terminal_id=t1")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::UNAUTHORIZED,
        "the active read is JWT-protected — the original public-router placement would 500 here"
    );
}

/// MSL-35: the memo sync write is tenant-scoped, and its guard is a
/// sibling of `require_admin_write` that enforces only HALF of it.
///
/// `require_admin_write` (routes/tokens.rs:153) applies two defences: the
/// admin key (when configured) AND a terminal-scope denial. `require_tenant_write`
/// (routes/memos.rs:41) is documented as mirroring it "but tenant-scoped instead
/// of global", yet it checks `terminal_id.is_none() && !admin_key_authorised(...)`
/// — so a token that carries a `terminal_id` SKIPS the admin-key check entirely.
///
/// The guard's own comment claims the exemption applies "only when the
/// deployment chose to allow terminal credentials at all" — the code never
/// consults `AppState::allow_terminal_credentials`, which the sibling that MINTS
/// terminal tokens does check (routes/tokens.rs:198).
///
/// On the desktop local API that flag is FALSE (kasirmu-local-api/src/lib.rs:515)
/// and the memo routes are mounted there anyway (via `router_with_openapi`), so
/// this pins the rule the surface means to enforce: a terminal-scoped token must
/// not write tenant-wide memo state on a deployment that disabled device
/// credentials.
#[tokio::test]
async fn memo_sync_refuses_a_terminal_token_when_device_credentials_are_disabled() {
    let conn = fresh_conn();
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        pg: None,
        // An admin key IS configured, so `require_admin_write` would demand it.
        admin_key: Some("operator-secret".to_string()),
        api_secret: String::default(),
        // The embedder has opted OUT of device credentials.
        allow_terminal_credentials: false,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };
    // A token that carries a terminal scope and NO admin key header.
    let token = auth::create_token_full(
        "terminal-1",
        Some(1),
        Some("tenant-1"),
        Some("term-1"),
        None,
        Some(""),
    )
    .unwrap();
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/memos/sync")
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {}", token.token))
        .body(Body::from(r#"{"memos":[]}"#))
        .unwrap();
    let resp = router(state).oneshot(req).await.unwrap();
    // 403, not merely "not 200": with the guard absent the request sails past
    // the admin-key check and lands on the PG-unavailable branch as 503, so an
    // `assert_ne!(OK)` would pass for the wrong reason. Naming the status is
    // what makes this test able to fail.
    assert_eq!(
        resp.status(),
        StatusCode::FORBIDDEN,
        "a terminal-scoped token must be refused outright on a surface with device credentials disabled"
    );
}

#[tokio::test]
async fn memo_ack_requires_auth() {
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/memos/memo-1/ack")
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"acknowledged_by": "user-1"}"#))
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ── Edge cases ───────────────────────────────────────────────────────

#[tokio::test]
async fn unknown_route_returns_401() {
    let req = Request::builder()
        .uri("/api/v1/nonexistent")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn root_returns_401() {
    let req = Request::builder().uri("/").body(Body::empty()).unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

// ── Security headers (docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md §11) ──

#[test]
fn security_header_hsts_only_in_production() {
    assert_eq!(security_header_value(true), Some("max-age=31536000"));
    assert_eq!(security_header_value(false), None);
}

#[tokio::test]
async fn security_headers_present_on_health() {
    let resp = test_app()
        .oneshot(
            Request::builder()
                .uri("/api/v1/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.headers()["x-content-type-options"],
        "nosniff",
        "X-Content-Type-Options must prevent MIME sniffing"
    );
    assert_eq!(resp.headers()["x-frame-options"], "DENY");
    assert_eq!(
        resp.headers()["content-security-policy"],
        "default-src 'self'"
    );
    // HSTS is production-gated; the default test env is dev.
    assert!(resp.headers().get("strict-transport-security").is_none());
}

// ── CORS allowlist (docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md §11) ────

#[test]
fn parse_cors_origins_defaults_to_documented_allowlist() {
    assert_eq!(
        parse_cors_origins(None),
        DEFAULT_CORS_ORIGINS
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    );
}

#[test]
fn parse_cors_origins_parses_comma_list() {
    assert_eq!(
        parse_cors_origins(Some(" https://a.com ,https://b.com ".into())),
        vec!["https://a.com".to_string(), "https://b.com".to_string()]
    );
}

#[test]
fn parse_cors_origins_star_means_allow_all() {
    assert_eq!(parse_cors_origins(Some("*".into())), vec!["*".to_string()]);
}

#[test]
fn parse_cors_origins_blank_denies_all() {
    assert_eq!(
        parse_cors_origins(Some(" ".into())),
        [] as [std::string::String; 0]
    );
}

#[test]
fn parse_cors_origins_dedups_non_adjacent_preserving_order() {
    // "a,b,a" used to keep both `a`s — Vec::dedup only collapses
    // adjacent runs, despite the doc promising a de-duplicated list.
    assert_eq!(
        parse_cors_origins(Some("https://a.com,https://b.com,https://a.com".into())),
        vec!["https://a.com".to_string(), "https://b.com".to_string()],
    );
}

#[tokio::test]
async fn cors_allowed_origin_is_echoed() {
    let req = Request::builder()
        .uri("/api/v1/health")
        .header("Origin", "https://kasir.mu")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let allow_origin = resp
        .headers()
        .get("access-control-allow-origin")
        .map(|v| v.to_str().unwrap());
    assert_eq!(allow_origin, Some("https://kasir.mu"));
}

/// Windows WebView2 uses `http://tauri.localhost` as the Tauri v2
/// webview origin (macOS/Linux use `tauri://localhost`). Both must be
/// echoed so the unified cloud server's `/api/health` serves the
/// activation screen's direct webview fetch on every platform.
#[tokio::test]
async fn cors_allows_windows_webview_origin() {
    let req = Request::builder()
        .uri("/api/v1/health")
        .header("Origin", "http://tauri.localhost")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let allow_origin = resp
        .headers()
        .get("access-control-allow-origin")
        .map(|v| v.to_str().unwrap());
    assert_eq!(allow_origin, Some("http://tauri.localhost"));
}

#[tokio::test]
async fn cors_disallowed_origin_gets_no_header() {
    let req = Request::builder()
        .uri("/api/v1/health")
        .header("Origin", "http://evil.example")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "request still served");
    assert!(
        resp.headers().get("access-control-allow-origin").is_none(),
        "disallowed origin must not receive CORS headers"
    );
}

#[tokio::test]
async fn cors_preflight_allowed_origin_returns_allow_header() {
    let req = Request::builder()
        .method("OPTIONS")
        .uri("/api/v1/products")
        .header("Origin", "https://kasir.mu")
        .header("Access-Control-Request-Method", "GET")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("access-control-allow-origin")
            .map(|v| v.to_str().unwrap()),
        Some("https://kasir.mu")
    );
}

#[tokio::test]
async fn cors_preflight_disallowed_origin_gets_no_allow_header() {
    let req = Request::builder()
        .method("OPTIONS")
        .uri("/api/v1/products")
        .header("Origin", "http://evil.example")
        .header("Access-Control-Request-Method", "GET")
        .body(Body::empty())
        .unwrap();
    let resp = test_app().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers().get("access-control-allow-origin").is_none(),
        "preflight from a disallowed origin must not be authorized"
    );
}

// ── API-1: production secret gate ────────────────────────────────

#[test]
fn api1_production_requires_api_secret() {
    let err = crate::validate_production_secrets(true, None, Some("admin-key")).unwrap_err();
    assert!(err.contains("OZ_PRODUCTION=1 requires OZ_API_SECRET"));
}

#[test]
fn api1_production_rejects_empty_api_secret() {
    let err = crate::validate_production_secrets(true, Some("   "), Some("admin-key")).unwrap_err();
    assert!(err.contains("OZ_PRODUCTION=1 requires OZ_API_SECRET"));
}

#[test]
fn api1_production_requires_admin_key() {
    let err = crate::validate_production_secrets(true, Some("secret"), None).unwrap_err();
    assert!(err.contains("OZ_PRODUCTION=1 requires OZ_ADMIN_KEY"));
}

#[test]
fn api1_production_rejects_both_missing() {
    // The API-secret gate fires first; admin key is checked on the next
    // boot attempt after the operator fixes the secret.
    let err = crate::validate_production_secrets(true, None, None).unwrap_err();
    assert!(err.contains("OZ_API_SECRET"));
}

#[test]
fn api1_production_accepts_both_secrets() {
    crate::validate_production_secrets(true, Some("secret"), Some("admin-key")).unwrap();
}

#[test]
fn api1_dev_mode_allows_missing_secrets() {
    // Dev mode (no OZ_PRODUCTION) keeps the zero-config startup.
    crate::validate_production_secrets(false, None, None).unwrap();
}

#[test]
fn api1_signing_secret_fallback_is_dev_constant() {
    // The fallback constant itself is unchanged (dev zero-config startup);
    // production refusal happens at serve() before any mint/validate.
    // NOTE: signing_secret reads OZ_API_SECRET from the process env — tests
    // cannot mutate it safely in parallel, so this asserts the pure
    // fallback path via an empty provided value and empty env is NOT
    // guaranteed. Instead assert the DEV constant through provided=None
    // only when the env var is absent in the test environment.
    if std::env::var(OZ_API_SECRET_ENV).is_err() {
        let secret = crate::auth::signing_secret_for_tests();
        assert_eq!(secret, "oz-pos-dev-secret-change-in-production");
    }
}

// ── D1 residual (API-4): admin-key write tier ────────────────────────

/// POST with a JWT plus an optional `X-Admin-Key` header.
fn post_json_with_admin_key(
    uri: &str,
    token: &str,
    body: &str,
    admin_key: Option<&str>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json");
    if let Some(key) = admin_key {
        builder = builder.header("x-admin-key", key);
    }
    builder.body(Body::from(body.to_owned())).unwrap()
}

/// PATCH with a JWT plus an optional `X-Admin-Key` header.
fn patch_with_admin_key(
    uri: &str,
    token: &str,
    body: &str,
    admin_key: Option<&str>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method("PATCH")
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json");
    if let Some(key) = admin_key {
        builder = builder.header("x-admin-key", key);
    }
    builder.body(Body::from(body.to_owned())).unwrap()
}

/// DELETE with a JWT plus an optional `X-Admin-Key` header.
fn delete_with_admin_key(uri: &str, token: &str, admin_key: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("DELETE")
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"));
    if let Some(key) = admin_key {
        builder = builder.header("x-admin-key", key);
    }
    builder.body(Body::empty()).unwrap()
}

/// Mint a terminal-scoped token (device credential — must be denied for
/// master-data writes even with a valid admin key header).
fn terminal_token() -> String {
    // A tenant claim is REQUIRED on the multi-tenant router
    // (`CLOUD-TENANT-MISSING-BECOMES-DEFAULT-01`), so the fixture carries one.
    auth::create_token_scoped("device", Some(1), Some("default"), Some("term-1"), None)
        .unwrap()
        .token
}

#[tokio::test]
async fn write_routes_require_admin_key_when_configured() {
    let app = test_app_with_admin_key();
    let token = auth::create_token("script", Some(1), Some("default"), None).unwrap();

    let cases: Vec<(&str, &str, Request<Body>)> = vec![
        (
            "POST /api/v1/products",
            "create_product",
            post_json_with_admin_key(
                "/api/v1/products",
                &token.token,
                r#"{"sku":"GATED-1","name":"Gated","price":{"minor_units":100,"currency":"USD"}}"#,
                None,
            ),
        ),
        (
            "PATCH /api/v1/products/{sku}/stock",
            "patch_stock",
            patch_with_admin_key(
                "/api/v1/products/GATED-1/stock",
                &token.token,
                r#"{"delta":5}"#,
                None,
            ),
        ),
        (
            "POST /api/v1/tax-rates",
            "create_tax_rate",
            post_json_with_admin_key(
                "/api/v1/tax-rates",
                &token.token,
                r#"{"name":"Gated VAT","rate_bps":1000,"is_default":false,"is_inclusive":false}"#,
                None,
            ),
        ),
        (
            "POST /api/v1/exchange-rates",
            "create_rate",
            post_json_with_admin_key(
                "/api/v1/exchange-rates",
                &token.token,
                r#"{"from_currency":"USD","to_currency":"IDR","rate_millionths":16000000}"#,
                None,
            ),
        ),
        (
            "DELETE /api/v1/exchange-rates/{id}",
            "delete_rate",
            delete_with_admin_key("/api/v1/exchange-rates/some-id", &token.token, None),
        ),
    ];

    for (label, _op, req) in cases {
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{label} must require the admin key when configured (no header → 401)"
        );
        let json = body_json(resp).await;
        assert_eq!(
            json["error"], "invalid_admin_key",
            "{label} must return invalid_admin_key"
        );
    }
}

#[tokio::test]
async fn write_routes_reject_terminal_tokens_with_admin_key() {
    let app = test_app_with_admin_key();
    let token = terminal_token();

    let cases: Vec<(&str, Request<Body>)> = vec![
        (
            "POST /api/v1/products",
            post_json_with_admin_key(
                "/api/v1/products",
                &token,
                r#"{"sku":"GATED-2","name":"Gated","price":{"minor_units":100,"currency":"USD"}}"#,
                Some("operator-key"),
            ),
        ),
        (
            "POST /api/v1/tax-rates",
            post_json_with_admin_key(
                "/api/v1/tax-rates",
                &token,
                r#"{"name":"Gated VAT 2","rate_bps":1000,"is_default":false,"is_inclusive":false}"#,
                Some("operator-key"),
            ),
        ),
        (
            "POST /api/v1/exchange-rates",
            post_json_with_admin_key(
                "/api/v1/exchange-rates",
                &token,
                r#"{"from_currency":"USD","to_currency":"EUR","rate_millionths":920000}"#,
                Some("operator-key"),
            ),
        ),
    ];

    for (label, req) in cases {
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "{label} must reject terminal-scoped tokens (403) even with the admin key"
        );
        let json = body_json(resp).await;
        assert_eq!(json["error"], "insufficient_scope");
    }
}

#[tokio::test]
async fn write_routes_accept_admin_key_when_configured() {
    let app = test_app_with_admin_key();
    let token = auth::create_token("script", Some(1), Some("default"), None).unwrap();

    let resp = app
        .clone()
        .oneshot(post_json_with_admin_key(
            "/api/v1/products",
            &token.token,
            r#"{"sku":"OK-1","name":"Fine","price":{"minor_units":100,"currency":"USD"}}"#,
            Some("operator-key"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let resp = app
        .oneshot(post_json_with_admin_key(
            "/api/v1/tax-rates",
            &token.token,
            r#"{"name":"Fine VAT","rate_bps":1000,"is_default":false,"is_inclusive":false}"#,
            Some("operator-key"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
}

// ── router_with_openapi (review MED-4 regression) ────────────────

#[tokio::test]
async fn docs_route_is_served_inside_the_outer_layers() {
    let state = AppState::test(fresh_conn());
    let app = router_with_openapi(
        state,
        Some(serde_json::json!({"openapi": "3.1.0", "x-test": true})),
        None,
    );
    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    // The route must sit INSIDE the security-headers layer — it did not
    // when the desktop appended it to the returned Router<()> (MED-4).
    assert_eq!(
        resp.headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff"),
        "docs route must carry the security headers every other route gets"
    );
    let body = body_json(resp).await;
    assert_eq!(body["x-test"], serde_json::json!(true));
}

#[tokio::test]
async fn plain_router_does_not_serve_the_docs_route() {
    let app = test_app();
    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    // The document is only served when explicitly injected. Unknown
    // paths hit the protected group's auth-layered fallback (axum's
    // `.layer` wraps the not-found service too) — 401 without a bearer,
    // never a 200 with a spec body.
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

/// API-SALE-VOID-SKIPS-REVERSALS-01: a status flip is not a void.
///
/// The audited void path restores stock, reverses loyalty and records the actor and
/// reason in one transaction (`crates/kasirmu-bridge/src/void.rs:56`). This route writes
/// the `status` column and nothing else, so allowing `voided` here would leave the shop
/// holding cash it refunded and stock it never put back, with no trail. `active` and
/// `completed` remain allowed — they are markers, not reversals.
#[tokio::test]
async fn a_status_flip_to_voided_is_refused_with_the_audited_path_named() {
    let token = auth::create_token("test", Some(1), Some("default"), None).unwrap();
    let app = test_app();

    let create_body = r#"{
        "lines": [{"sku": "A", "qty": 1, "unit_price": {"minor_units": 100, "currency": "USD"}}]
    }"#;
    let create_req = auth_post_json("/api/v1/sales", &token.token, create_body);
    let sale_id = body_json(app.clone().oneshot(create_req).await.unwrap()).await["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Reach the state from which a void would be legal, so the refusal below is the
    // route's own rule and not an invalid-transition side effect. A created sale
    // starts `pending`, so it is walked through the legal transitions first.
    for status in ["active", "completed"] {
        let r = auth_patch_json(
            &format!("/api/v1/sales/{sale_id}/status"),
            &token.token,
            &format!(r#"{{"status": "{status}"}}"#),
        );
        assert_eq!(
            app.clone().oneshot(r).await.unwrap().status(),
            StatusCode::OK,
            "the fixture must reach completed before the void attempt"
        );
    }

    let void = auth_patch_json(
        &format!("/api/v1/sales/{sale_id}/status"),
        &token.token,
        r#"{"status": "voided"}"#,
    );
    let resp = app.clone().oneshot(void).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body = body_json(resp).await;
    let message = body["error"].as_str().unwrap_or_default();
    assert!(
        message.contains("audited void path"),
        "the refusal must name the path that can void, got: {message}"
    );
}

// ── ADR-75: legacy full-write is a loopback fact, not a cloud one ───

/// The cloud surface: same router, `MountSurface::Cloud`.
fn test_app_cloud() -> Router {
    let mut state = AppState::test(fresh_conn());
    state.surface = crate::mount::MountSurface::Cloud;
    router(state)
}

/// A legacy token: no `permissions` claim (the shape every pre-read-tier
/// mint, including the local door, produces), carrying a tenant so the
/// tenant-claim guard is not the refusal under test.
fn legacy_token() -> String {
    auth::create_token("legacy", Some(1), Some("default"), None)
        .unwrap()
        .token
}

const ADR75_SALE_BODY: &str = r#"{
    "lines": [{"sku": "A", "qty": 1, "unit_price": {"minor_units": 100, "currency": "USD"}}]
}"#;

/// D2+D4 (multi-tenant half): sale write, sale status flip (the void
/// route) and topology publish are all refused for a legacy token,
/// naming the scoped-token remedy — no route-by-route check involved.
#[tokio::test]
async fn adr75_cloud_surface_refuses_legacy_writes() {
    let app = test_app_cloud();
    let token = legacy_token();
    let cases: Vec<(&str, Request<Body>)> = vec![
        (
            "POST /api/v1/sales",
            auth_post_json("/api/v1/sales", &token, ADR75_SALE_BODY),
        ),
        (
            "PATCH /api/v1/sales/{id}/status",
            auth_patch_json(
                "/api/v1/sales/00000000-0000-0000-0000-000000000000/status",
                &token,
                r#"{"status": "voided"}"#,
            ),
        ),
        (
            "POST /api/v1/topology/publish",
            auth_post_json("/api/v1/topology/publish", &token, r#"{}"#),
        ),
    ];
    for (label, req) in cases {
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "{label} from a legacy token must be refused on a multi-tenant mount"
        );
        let json = body_json(resp).await;
        assert_eq!(json["error"], "insufficient_scope", "{label}");
        let message = json["message"].as_str().unwrap_or_default();
        assert!(
            message.contains("scoped token"),
            "{label} refusal must name the scoped-token remedy, got: {message}"
        );
    }
}

/// D1: full read stays full read on the multi-tenant mount.
#[tokio::test]
async fn adr75_cloud_surface_keeps_legacy_full_read() {
    let app = test_app_cloud();
    let token = legacy_token();
    let resp = app
        .oneshot(auth_get("/api/v1/products", &token))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// D4 (loopback half): the same three writes are NOT refused by the
/// gate on a loopback mount — pinned so D2 is not "fixed" into breaking
/// the operator tier. Sale create + status flip succeed outright;
/// topology publish reaches its handler (its own plan/validation rules
/// may refuse, but never with the gate's `insufficient_scope`).
#[tokio::test]
async fn adr75_loopback_mount_keeps_legacy_full_write() {
    let app = test_app();
    let token = legacy_token();

    let create = app
        .clone()
        .oneshot(auth_post_json("/api/v1/sales", &token, ADR75_SALE_BODY))
        .await
        .unwrap();
    assert!(
        create.status().is_success(),
        "loopback legacy sale write must succeed, got {}",
        create.status()
    );
    let sale_id = body_json(create).await["id"].as_str().unwrap().to_string();

    let flip = app
        .clone()
        .oneshot(auth_patch_json(
            &format!("/api/v1/sales/{sale_id}/status"),
            &token,
            r#"{"status": "active"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(flip.status(), StatusCode::OK);

    let publish = app
        .oneshot(auth_post_json("/api/v1/topology/publish", &token, r#"{}"#))
        .await
        .unwrap();
    let status = publish.status();
    if status == StatusCode::FORBIDDEN {
        let json = body_json(publish).await;
        assert_ne!(
            json["error"], "insufficient_scope",
            "loopback topology publish must reach its handler, not the ADR-75 gate"
        );
    }
}

/// The local-door token shape (`LOCALAPI-TOKEN-NO-SCOPE-01`): no
/// permissions AND no tenant claim. On the loopback mount (which also
/// declares itself single-tenant, as `kasirmu-local-api` does) it still
/// writes; presented to the multi-tenant mount its write is refused
/// `insufficient_scope` — the local mint must not become a cloud write
/// credential.
#[tokio::test]
async fn adr75_local_token_writes_on_loopback_not_on_cloud() {
    let local_token = auth::create_token("local-script", Some(1), None, None)
        .unwrap()
        .token;

    let loopback = test_app().layer(axum::middleware::from_fn(
        |mut req: Request<Body>, next: axum::middleware::Next| async move {
            req.extensions_mut()
                .insert(routes::tokens::SingleTenantSurface);
            next.run(req).await
        },
    ));
    let resp = loopback
        .oneshot(auth_post_json(
            "/api/v1/sales",
            &local_token,
            ADR75_SALE_BODY,
        ))
        .await
        .unwrap();
    assert!(
        resp.status().is_success(),
        "local token must keep writing on the loopback mount, got {}",
        resp.status()
    );

    let resp = test_app_cloud()
        .oneshot(auth_post_json(
            "/api/v1/sales",
            &local_token,
            ADR75_SALE_BODY,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(resp).await["error"], "insufficient_scope");
}

// ── OZ_PRODUCTION parsing / image dir / serve startup ──────────
//
// The three OZ_PRODUCTION readers used to carry disagreeing literal
// sets: boot gate + image dir took TRUE/ON but not yes, HSTS took yes
// but not TRUE/ON. `yes` therefore served HSTS over the dev-secret
// fallback. One parser, union set, case-insensitive.

#[test]
fn production_value_accepts_the_union_of_the_old_literal_sets() {
    for v in [
        "1", "true", "TRUE", "True", "on", "ON", "yes", "YES", " yes ",
    ] {
        assert!(is_production_value(Some(v)), "{v:?} must mean production");
    }
    for v in ["", "0", "false", "off", "no", "production", "2"] {
        assert!(
            !is_production_value(Some(v)),
            "{v:?} must not mean production"
        );
    }
    assert!(!is_production_value(None));
}

#[test]
fn resolve_image_dir_explicit_value_wins_verbatim() {
    assert_eq!(
        resolve_image_dir(Some("/srv/img".into()), true),
        std::path::PathBuf::from("/srv/img")
    );
    assert_eq!(
        resolve_image_dir(Some("/srv/img".into()), false),
        std::path::PathBuf::from("/srv/img")
    );
}

#[test]
fn resolve_image_dir_defaults_follow_production() {
    assert_eq!(
        resolve_image_dir(None, true),
        std::path::PathBuf::from("/data/images")
    );
    assert_eq!(
        resolve_image_dir(None, false),
        std::path::PathBuf::from("./data/images")
    );
    // Blank is not an explicit choice: it falls through to the default.
    assert_eq!(
        resolve_image_dir(Some("   ".into()), true),
        std::path::PathBuf::from("/data/images")
    );
    assert_eq!(
        resolve_image_dir(Some(String::default()), false),
        std::path::PathBuf::from("./data/images")
    );
}

/// Unique scratch dir under the OS temp dir; caller removes it.
fn serve_scratch_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kasirmu-api-serve-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn build_serve_state_opens_migrates_and_creates_image_dir() {
    let dir = serve_scratch_dir();
    let db_path = dir.join("kasir.db");
    let image_dir = dir.join("nested").join("images");
    let state = build_serve_state(
        db_path.to_string_lossy().into_owned(),
        Some("operator-key".into()),
        Some("signing-secret".into()),
        true,
        image_dir.clone(),
        0,
        vec!["https://kasir.mu".into()],
    )
    .expect("production state with both secrets must build");
    assert!(image_dir.is_dir(), "image dir must be created on startup");
    assert!(db_path.is_file(), "database file must be created");
    // The standalone door may bind past loopback: legacy tokens are
    // read-only here (ADR-75).
    assert_eq!(state.surface, crate::mount::MountSurface::Cloud);
    assert!(state.allow_terminal_credentials);
    assert_eq!(state.admin_key.as_deref(), Some("operator-key"));
    assert_eq!(state.api_secret, "signing-secret");
    assert_eq!(state.cors_origins, vec!["https://kasir.mu".to_string()]);
    assert!(state.pg.is_none());
    drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_serve_state_refuses_production_without_secrets() {
    let dir = serve_scratch_dir();
    let err = build_serve_state(
        dir.join("kasir.db").to_string_lossy().into_owned(),
        None,
        None,
        true,
        dir.join("images"),
        0,
        Vec::new(),
    )
    .err()
    .expect("production without secrets must refuse");
    assert!(
        err.to_string().contains("startup rejected"),
        "unexpected error: {err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_serve_state_blank_admin_key_is_no_admin_key() {
    let dir = serve_scratch_dir();
    // A whitespace-only OZ_ADMIN_KEY must not count as configured: in
    // production it still trips the secret gate...
    let err = build_serve_state(
        dir.join("kasir.db").to_string_lossy().into_owned(),
        Some("   ".into()),
        Some("signing-secret".into()),
        true,
        dir.join("images"),
        0,
        Vec::new(),
    )
    .err()
    .expect("blank admin key must not satisfy the production gate");
    assert!(
        err.to_string().contains("OZ_ADMIN_KEY"),
        "unexpected: {err}"
    );
    // ...and in dev it resolves to None (open mint), not a blank key
    // no header could ever match.
    let state = build_serve_state(
        dir.join("kasir.db").to_string_lossy().into_owned(),
        Some("   ".into()),
        None,
        false,
        dir.join("images"),
        0,
        Vec::new(),
    )
    .expect("dev state must build");
    assert_eq!(state.admin_key, None);
    assert_eq!(state.api_secret, "");
    drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_serve_state_unopenable_db_path_is_an_error_not_a_panic() {
    let dir = serve_scratch_dir();
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let err = build_serve_state(
        blocker.join("kasir.db").to_string_lossy().into_owned(),
        None,
        None,
        false,
        dir.join("images"),
        0,
        Vec::new(),
    )
    .err()
    .expect("db under a regular file must refuse");
    assert!(
        err.to_string().contains("failed to open API database"),
        "unexpected error: {err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_serve_state_image_dir_that_is_a_file_is_an_error() {
    let dir = serve_scratch_dir();
    let image_file = dir.join("images");
    std::fs::write(&image_file, b"not a directory").unwrap();
    let err = build_serve_state(
        dir.join("kasir.db").to_string_lossy().into_owned(),
        None,
        None,
        false,
        image_file,
        0,
        Vec::new(),
    )
    .err()
    .expect("image dir as a file must refuse");
    assert!(
        err.to_string().contains("creating image directory"),
        "unexpected error: {err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn bind_and_serve_answers_health_over_a_real_socket() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    // Reserve-then-release to learn a free port; the rebind race window
    // is the standard ephemeral-port test tradeoff.
    let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let server = tokio::spawn(bind_and_serve(
        std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        AppState::test(fresh_conn()),
        std::future::pending(),
    ));
    let mut last_err = String::default();
    let mut response = String::default();
    for _ in 0..50 {
        match tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
            Ok(mut stream) => {
                stream
                    .write_all(b"GET /api/v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
                stream.read_to_string(&mut response).await.unwrap();
                break;
            }
            Err(e) => {
                last_err = e.to_string();
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }
    }
    server.abort();
    assert!(
        response.contains("200"),
        "health over socket failed ({last_err}): {response:?}"
    );
    assert!(response.contains("\"status\":\"ok\""), "body: {response:?}");
    // Security headers ride every response, socket path included.
    assert!(
        response
            .to_lowercase()
            .contains("x-content-type-options: nosniff"),
        "headers: {response:?}"
    );
}

#[tokio::test]
async fn bind_and_serve_refuses_an_occupied_port() {
    let holder = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
    let port = holder.local_addr().unwrap().port();
    let err = bind_and_serve(
        std::net::SocketAddr::from(([0, 0, 0, 0], port)),
        AppState::test(fresh_conn()),
        std::future::pending(),
    )
    .await
    .expect_err("occupied port must refuse, not panic");
    assert!(
        err.to_string().contains("failed to bind API address"),
        "unexpected error: {err}"
    );
    drop(holder); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

// ── Postgres-backed router (cloud mount shape) ─────────────────
//
// Every route handler is dual-backend: `state.pg = Some(pool)` is the
// cloud server's mount, `None` the desktop/dev SQLite branch. The
// SQLite arms are covered above; the PG arms of products / tax-rates /
// exchange-rates / plans / sales / tokens / images were not exercised
// through the router at all (only `pg::*` functions directly, and the
// settings route). These round-trips run the real router against a
// throwaway database (full PG_INIT schema) so handler dispatch, tenant
// scoping, admin gating and error mapping are pinned on the branch
// production actually serves.
//
// Mount shape note: surface stays Loopback here. On the cloud surface
// mount the read gate refuses every legacy-token write and every
// read-tier-token write outside the memo channel, so the master-data
// write handlers are unreachable there by policy (ADR-75); what is
// under test is the handlers' PG branch, not that policy.

/// Build a router on a throwaway PG database. `None` (with the skip
/// printed) when no throwaway database could be created; under the
/// `pg-tests` feature that is a panic, per the R17 ruling — a coverage
/// or CI run that asked for PG tests must not silently pass without
/// them. Returns the app, a state clone (for the one handler with no
/// registered route, tax-rate update), the db name and the admin pool
/// for cleanup.
async fn pg_router(
    prefix: &str,
) -> Option<(
    Router,
    AppState,
    String,
    deadpool_postgres::Pool,
    deadpool_postgres::Pool,
)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, prefix).await
    else {
        eprintln!("PG router test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return None;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let query_pool = pool.clone();
    let mut state = AppState::test(fresh_conn());
    state.pg = Some(pool);
    state.admin_key = Some("operator-key".into());
    let app = router(state.clone());
    Some((app, state, db_name, admin_pool, query_pool))
}

/// One request against the PG router: optional bearer token, optional
/// operator admin key, optional JSON body, one optional extra header.
fn pg_req(
    method: &str,
    uri: &str,
    token: Option<&str>,
    admin: bool,
    body: Option<&str>,
    extra: Option<(&str, &str)>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("Authorization", format!("Bearer {token}"));
    }
    if admin {
        builder = builder.header("X-Admin-Key", "operator-key");
    }
    if let Some((name, value)) = extra {
        builder = builder.header(name, value);
    }
    match body {
        Some(body) => builder
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

fn pg_token(tenant: &str) -> String {
    auth::create_token("pg-router", Some(1), Some(tenant), None)
        .unwrap()
        .token
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_router_master_data_roundtrip() {
    let Some((app, state, db_name, admin_pool, _query_pool)) =
        pg_router("oz_api_routes_master").await
    else {
        return;
    };
    let tenant_a = "pg-tenant-a";
    let token_a = pg_token(tenant_a);
    let token_b = pg_token("pg-tenant-b");

    // Products: create (admin-gated), duplicate, paged list, get,
    // cross-tenant invisibility, stock adjust + oversell + unknown.
    let create = r#"{"sku":"PG-001","name":"Pg Widget","price":{"minor_units":499,"currency":"USD"},"initial_stock":10}"#;
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/products",
            Some(&token_a),
            true,
            Some(create),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["sku"], "PG-001");
    assert_eq!(json["stock_qty"], 10);

    // The admin gate is not decorative on the PG branch either.
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/products",
            Some(&token_a),
            false,
            Some(create),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/products",
            Some(&token_a),
            true,
            Some(create),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::CONFLICT,
        "duplicate SKU for the tenant"
    );

    let create2 =
        r#"{"sku":"PG-002","name":"Pg Gadget","price":{"minor_units":100,"currency":"USD"}}"#;
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/products",
            Some(&token_a),
            true,
            Some(create2),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/products?limit=1",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["products"].as_array().unwrap().len(), 1);
    assert_eq!(json["has_more"].as_bool(), Some(true));
    let next_after = json["next_after"].as_str().unwrap().to_owned();
    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            &format!("/api/v1/products?limit=1&after={next_after}"),
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert_eq!(json["products"].as_array().unwrap().len(), 1);
    assert_eq!(json["has_more"].as_bool(), Some(false));
    assert!(json["next_after"].is_null());

    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/products/PG-001",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(body_json(resp).await["name"], "Pg Widget");
    // Another tenant's catalogue does not contain it: null, not a leak.
    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/products/PG-001",
            Some(&token_b),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert!(body_json(resp).await.is_null());
    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/products/NOPE-404",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert!(body_json(resp).await.is_null());

    let resp = app
        .clone()
        .oneshot(pg_req(
            "PATCH",
            "/api/v1/products/PG-001/stock",
            Some(&token_a),
            true,
            Some(r#"{"delta":5}"#),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["previous_qty"], 10);
    assert_eq!(json["new_qty"], 15);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "PATCH",
            "/api/v1/products/PG-001/stock",
            Some(&token_a),
            true,
            Some(r#"{"delta":-99}"#),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "adjustment would cause negative stock");
    assert_eq!(json["delta"], -99);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "PATCH",
            "/api/v1/products/NOPE-404/stock",
            Some(&token_a),
            true,
            Some(r#"{"delta":1}"#),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Tax rates: create through the router; update through the handler
    // directly (it has no registered route yet, so the router cannot
    // reach its PG arm); a scope target of no tenant is refused.
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/tax-rates",
            Some(&token_a),
            true,
            Some(r#"{"name":"VAT 10%","rate_bps":1000,"is_default":true,"is_inclusive":false}"#),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let tax_id = body_json(resp).await["id"].as_str().unwrap().to_owned();

    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/tax-rates",
            Some(&token_a),
            true,
            Some(r#"{"name":"Scoped","rate_bps":500,"is_default":false,"is_inclusive":false,"location_id":"no-such-location"}"#),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "foreign scope target refused"
    );

    let mut headers = axum::http::HeaderMap::new();
    headers.insert("x-admin-key", "operator-key".parse().unwrap());
    let claims = auth::ApiTokenClaims {
        sub: "pg-router".into(),
        jti: "jti-pg".into(),
        exp: 9_999_999_999,
        iat: 1_000_000_000,
        tenant_id: Some(tenant_a.into()),
        terminal_id: None,
        permissions: None,
    };
    let resp = crate::routes::tax_rates::update_tax_rate(
        axum::extract::State(state.clone()),
        headers.clone(),
        axum::Extension(claims.clone()),
        axum::extract::Path(tax_id.clone()),
        axum::Json(crate::routes::tax_rates::UpdateTaxRateRequest {
            name: "VAT 11%".into(),
            rate_bps: 1100,
            is_default: true,
            is_inclusive: true,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
            rounding_mode: Some("half_up".into()),
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["name"], "VAT 11%");
    assert_eq!(json["rate_bps"], 1100);

    // Updating another tenant's rate reads as not-found, not a rewrite.
    let mut foreign_claims = claims;
    foreign_claims.tenant_id = Some("pg-tenant-b".into());
    let resp = crate::routes::tax_rates::update_tax_rate(
        axum::extract::State(state.clone()),
        headers,
        axum::Extension(foreign_claims),
        axum::extract::Path(tax_id),
        axum::Json(crate::routes::tax_rates::UpdateTaxRateRequest {
            name: "Hijack".into(),
            rate_bps: 1,
            is_default: false,
            is_inclusive: false,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
            rounding_mode: None,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Exchange rates: create, duplicate date, newer date, history,
    // latest list, pair lookup (case-insensitive), unknown pair,
    // delete, delete-again.
    let rate1 = r#"{"from_currency":"USD","to_currency":"IDR","rate_millionths":16000000,"effective_date":"2026-01-01"}"#;
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/exchange-rates",
            Some(&token_a),
            true,
            Some(rate1),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let rate1_id = body_json(resp).await["id"].as_str().unwrap().to_owned();

    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/exchange-rates",
            Some(&token_a),
            true,
            Some(rate1),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT, "same pair + date");

    let rate2 = r#"{"from_currency":"USD","to_currency":"IDR","rate_millionths":16500000,"source":"bank","effective_date":"2026-02-01"}"#;
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/exchange-rates",
            Some(&token_a),
            true,
            Some(rate2),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/exchange-rates",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(body_json(resp).await.as_array().unwrap().len(), 2);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/exchange-rates/latest",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert_eq!(json.as_array().unwrap().len(), 1);
    assert_eq!(json[0]["rate_millionths"], 16500000);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/exchange-rates/latest/usd/idr",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["rate_millionths"], 16500000);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/exchange-rates/latest/USD/EUR",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "DELETE",
            &format!("/api/v1/exchange-rates/{rate1_id}"),
            Some(&token_a),
            true,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let resp = app
        .clone()
        .oneshot(pg_req(
            "DELETE",
            &format!("/api/v1/exchange-rates/{rate1_id}"),
            Some(&token_a),
            true,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Plans: no row reads as free; the admin PUT stores pro and the
    // caller's own read reflects it; another tenant stays free.
    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/tenants/me/plan",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(body_json(resp).await["plan"], "free");

    let resp = app
        .clone()
        .oneshot(pg_req(
            "PUT",
            &format!("/api/v1/tenants/{tenant_a}/plan"),
            None,
            true,
            Some(r#"{"plan":"pro"}"#),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["plan"], "pro");

    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/tenants/me/plan",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(body_json(resp).await["plan"], "pro");
    let resp = app
        .oneshot(pg_req(
            "GET",
            "/api/v1/tenants/me/plan",
            Some(&token_b),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(body_json(resp).await["plan"], "free");

    drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_router_sales_tokens_images_settings_roundtrip() {
    let Some((app, state, db_name, admin_pool, query_pool)) =
        pg_router("oz_api_routes_sales").await
    else {
        return;
    };
    let tenant_a = "pg-tenant-a";
    let token_a = pg_token(tenant_a);
    let token_b = pg_token("pg-tenant-b");

    // Terminal registration + client-credentials mint on PG: the minted
    // token carries the terminal preset and reads products; a wrong
    // secret is refused; the tenant comes from the registration.
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/terminals",
            None,
            true,
            Some(&format!(
                r#"{{"terminal_id":"pg-term-1","label":"Front","tenant_id":"{tenant_a}"}}"#
            )),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let device_secret = body_json(resp).await["device_secret"]
        .as_str()
        .unwrap()
        .to_owned();

    let mint = format!(
        r#"{{"label":"till","client_id":"pg-term-1","client_secret":"{device_secret}","tenant_id":"pg-tenant-b"}}"#
    );
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/tokens",
            None,
            false,
            Some(&mint),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let terminal_token = body_json(resp).await["token"]["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let claims = auth::validate_token(&terminal_token).await.unwrap();
    assert_eq!(
        claims.tenant_id.as_deref(),
        Some(tenant_a),
        "body tenant ignored"
    );
    assert_eq!(claims.terminal_id.as_deref(), Some("pg-term-1"));
    assert!(claims.permissions.is_some(), "terminal preset bound");

    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/products",
            Some(&terminal_token),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let bad_mint = r#"{"label":"till","client_id":"pg-term-1","client_secret":"wrong"}"#;
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/tokens",
            None,
            false,
            Some(bad_mint),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(resp).await["error"], "invalid_credentials");

    // Sales on PG: guarded create, replay with the same key answers
    // the original sale (200, same id), unguarded create is a second
    // sale, tenant-scoped read, status walk + invalid transition.
    let sale_body =
        r#"{"lines":[{"sku":"PG-001","qty":2,"unit_price":{"minor_units":350,"currency":"USD"}}]}"#;
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/sales",
            Some(&token_a),
            false,
            Some(sale_body),
            Some(("Idempotency-Key", "pg-key-1")),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let sale = body_json(resp).await;
    let sale_id = sale["id"].as_str().unwrap().to_owned();
    assert_eq!(sale["status"], "pending");
    assert_eq!(sale["total"]["minor_units"], 700);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/sales",
            Some(&token_a),
            false,
            Some(sale_body),
            Some(("Idempotency-Key", "pg-key-1")),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "replay, not a second sale");
    assert_eq!(body_json(resp).await["id"], sale_id);

    // The same key under another tenant is a different slot.
    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/sales",
            Some(&token_b),
            false,
            Some(sale_body),
            Some(("Idempotency-Key", "pg-key-1")),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_ne!(body_json(resp).await["id"], sale_id);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "POST",
            "/api/v1/sales",
            Some(&token_a),
            false,
            Some(sale_body),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "unguarded create books anew"
    );
    assert_ne!(body_json(resp).await["id"], sale_id);

    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            &format!("/api/v1/sales/{sale_id}"),
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert_eq!(json["id"], sale_id);
    assert_eq!(json["line_count"], 1);
    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            &format!("/api/v1/sales/{sale_id}"),
            Some(&token_b),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert!(
        body_json(resp).await.is_null(),
        "cross-tenant sale read is null"
    );
    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            "/api/v1/sales/nope-404",
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert!(body_json(resp).await.is_null());

    // Pending -> completed skips active: refused on PG too.
    let resp = app
        .clone()
        .oneshot(pg_req(
            "PATCH",
            &format!("/api/v1/sales/{sale_id}/status"),
            Some(&token_a),
            false,
            Some(r#"{"status":"completed"}"#),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    for status in ["active", "completed"] {
        let resp = app
            .clone()
            .oneshot(pg_req(
                "PATCH",
                &format!("/api/v1/sales/{sale_id}/status"),
                Some(&token_a),
                false,
                Some(&format!(r#"{{"status":"{status}"}}"#)),
                None,
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "transition to {status}");
        assert_eq!(body_json(resp).await["status"], status);
    }

    let resp = app
        .clone()
        .oneshot(pg_req(
            "PATCH",
            "/api/v1/sales/nope-404/status",
            Some(&token_a),
            false,
            Some(r#"{"status":"active"}"#),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // Images missing-set on PG: a referenced hash is not missing, an
    // unreferenced one is, duplicates collapse.
    let known = "0123456789abcdef";
    let unknown = "fedcba9876543210";
    {
        let client = query_pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO image_refs (tenant_id, hash, refcount) VALUES ($1, $2, 1)",
                &[&tenant_a, &known],
            )
            .await
            .unwrap();
    }
    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            &format!("/api/v1/images:missing?hashes={known},{unknown},{unknown}"),
            Some(&token_a),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        body_json(resp).await["missing_hashes"],
        serde_json::json!([unknown])
    );
    // Tenant B holds no reference to either.
    let resp = app
        .clone()
        .oneshot(pg_req(
            "GET",
            &format!("/api/v1/images:missing?hashes={known}"),
            Some(&token_b),
            false,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(
        body_json(resp).await["missing_hashes"],
        serde_json::json!([known])
    );

    // Settings on PG: write, read back, explicit null deletes the
    // scoped override (the Delete op arm), read shows the fallback.
    let resp = app
        .clone()
        .oneshot(pg_req(
            "PUT",
            "/api/v1/settings",
            None,
            true,
            Some(&format!(
                r#"{{"tenant":"{tenant_a}","store_name":"Pg Store"}}"#
            )),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["store_name"], "Pg Store");

    let resp = app
        .clone()
        .oneshot(pg_req(
            "PUT",
            "/api/v1/settings",
            None,
            true,
            Some(&format!(r#"{{"tenant":"{tenant_a}","store_name":null}}"#)),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(body_json(resp).await["store_name"].is_null());

    drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(query_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

// ── Wave5 network doors: auth before body extraction ─────────────────
//
// The admin-only routes used to sit on the public router with the admin
// check INSIDE the handler, so axum ran the `Json<T>` extractor first: an
// unauthenticated caller could force up to the body cap of buffering and
// JSON parsing per request, and a malformed body answered 400/422 instead
// of 401 — proof the credential was never consulted first.

#[tokio::test]
async fn admin_routes_reject_before_body_extraction() {
    let app = test_app_with_admin_key();
    for (method, uri) in [
        ("POST", "/api/v1/terminals"),
        ("POST", "/api/v1/tokens/revoke"),
        ("PUT", "/api/v1/tenants/acme/plan"),
        ("PUT", "/api/v1/settings"),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Content-Type", "application/json")
            .body(Body::from("{not json"))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {uri} without the admin key must answer 401 before \
             the body is extracted, got {}",
            resp.status()
        );
        assert_eq!(body_json(resp).await["error"], "invalid_admin_key");
    }
}

#[tokio::test]
async fn oversize_body_is_refused_with_413() {
    // Pin the explicit body cap: a body past MAX_REQUEST_BODY_BYTES must
    // be refused by the extractor limit, not buffered whole.
    let app = test_app();
    let big = "x".repeat(crate::door::MAX_REQUEST_BODY_BYTES + 1);
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/tokens")
        .header("Content-Type", "application/json")
        .body(Body::from(big))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[test]
fn resolve_bind_addr_defaults_to_loopback() {
    assert_eq!(
        resolve_bind_addr(None, 3099).unwrap(),
        std::net::SocketAddr::from(([127, 0, 0, 1], 3099))
    );
    assert_eq!(
        resolve_bind_addr(Some("  ".into()), 3099).unwrap(),
        std::net::SocketAddr::from(([127, 0, 0, 1], 3099))
    );
    assert_eq!(
        resolve_bind_addr(Some("0.0.0.0".into()), 3099).unwrap(),
        std::net::SocketAddr::from(([0, 0, 0, 0], 3099))
    );
    assert!(resolve_bind_addr(Some("example.com".into()), 3099).is_err());
}

#[test]
fn non_loopback_bind_requires_both_secrets() {
    let lan: std::net::SocketAddr = "0.0.0.0:3099".parse().unwrap();
    let loopback: std::net::SocketAddr = "127.0.0.1:3099".parse().unwrap();
    // Loopback keeps the zero-config dev shape.
    validate_bind_secrets(loopback, None, None).unwrap();
    // Past loopback, neither secret may fall back — production flag or not.
    assert!(validate_bind_secrets(lan, None, Some("admin")).is_err());
    assert!(validate_bind_secrets(lan, Some("secret"), None).is_err());
    assert!(validate_bind_secrets(lan, Some("  "), Some("admin")).is_err());
    validate_bind_secrets(lan, Some("secret"), Some("admin")).unwrap();
}

/// `OZ_CORS_ORIGINS=*` is the explicit dev opt-in: any origin is
/// allowed. It must take the allow-any arm, not be treated as a
/// literal origin named "*" that no browser ever sends.
#[tokio::test]
async fn cors_star_allows_any_origin() {
    let mut state = AppState::test(fresh_conn());
    state.cors_origins = vec!["*".to_string()];
    let resp = router(state)
        .oneshot(
            Request::builder()
                .uri("/api/v1/health")
                .header("Origin", "http://anything.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("access-control-allow-origin")
            .map(|v| v.to_str().unwrap()),
        Some("*")
    );
}

/// A blank `OZ_CORS_ORIGINS` parses to an empty allowlist — fail
/// closed: no origin receives CORS headers, while the request
/// itself is still served for non-browser clients.
#[tokio::test]
async fn cors_empty_allowlist_denies_every_origin() {
    let mut state = AppState::test(fresh_conn());
    state.cors_origins = Vec::new();
    let resp = router(state)
        .oneshot(
            Request::builder()
                .uri("/api/v1/health")
                .header("Origin", "https://kasir.mu")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers().get("access-control-allow-origin").is_none(),
        "empty allowlist must deny every cross-origin request"
    );
}

// ── router_with_openapi audit sink wiring ─────────────────────────────

/// The audit middleware is unit-tested in `api_audit_tests`, but the
/// `Some(sink)` arm that actually layers it onto the protected routes in
/// `router_with_openapi` was exercised by no test in this crate (the
/// desktop local API is the only production caller, and its coverage
/// counts there, not here). Pin the wiring end to end: an authenticated
/// creation is recorded with its created id, while an unauthenticated
/// write (401, auth outermost) and an authenticated read record nothing.
#[tokio::test]
async fn router_with_audit_sink_records_authenticated_writes_only() {
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct Collector(StdMutex<Vec<api_audit::ApiWriteEvent>>);
    impl api_audit::AuditSink for Collector {
        fn record(&self, event: &api_audit::ApiWriteEvent) {
            self.0.lock().unwrap().push(event.clone());
        }
    }

    let sink = Arc::new(Collector::default());
    let state = AppState::test(fresh_conn());
    let app = router_with_openapi(
        state,
        None,
        Some(sink.clone() as Arc<dyn api_audit::AuditSink>),
    );
    let token = auth::create_token("audit-wiring", Some(1), Some("default"), None).unwrap();
    let body =
        r#"{"sku":"AUDIT-001","name":"Audited","price":{"minor_units":100,"currency":"USD"}}"#;

    // Unauthenticated write: auth refuses before the audit layer runs.
    let resp = app
        .clone()
        .oneshot(post_json("/api/v1/products", body))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert!(
        sink.0.lock().unwrap().is_empty(),
        "a 401 must not become a write-audit event"
    );

    // Authenticated creation: recorded once, naming the created row, and
    // the response body still reaches the caller intact.
    let resp = app
        .clone()
        .oneshot(auth_post_json("/api/v1/products", &token.token, body))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    let created_id = json["id"].as_str().expect("created id").to_string();
    {
        let events = sink.0.lock().unwrap();
        assert_eq!(events.len(), 1, "exactly one audited write: {events:?}");
        assert_eq!(events[0].method, "POST");
        assert_eq!(events[0].path, "/api/v1/products");
        assert_eq!(events[0].status, 201);
        assert_eq!(events[0].token_label.as_deref(), Some("audit-wiring"));
        assert_eq!(
            events[0].resource_id.as_deref(),
            Some(created_id.as_str()),
            "the event must name the row the creation made"
        );
    }

    // Authenticated read: not a write, records nothing.
    let resp = app
        .oneshot(auth_get("/api/v1/products", &token.token))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        sink.0.lock().unwrap().len(),
        1,
        "a GET must not add a write-audit event"
    );
}

// ── serve composition + HSTS arm ──────────────────────────────────────

/// The production arm of the security-headers middleware: HSTS rides
/// alongside the always-on headers, and dev omits exactly HSTS. Pinned
/// on the extracted insertion because the middleware reads
/// `OZ_PRODUCTION` from process env, which parallel tests must not
/// mutate; `security_headers_present_on_health` pins the dev shape
/// end to end through the router.
#[test]
fn insert_security_headers_production_adds_hsts_dev_omits_it() {
    let mut prod = axum::http::HeaderMap::new();
    insert_security_headers(&mut prod, true);
    assert_eq!(prod["strict-transport-security"], "max-age=31536000");
    assert_eq!(prod["x-content-type-options"], "nosniff");
    assert_eq!(prod["x-frame-options"], "DENY");
    assert_eq!(prod["content-security-policy"], "default-src 'self'");

    let mut dev = axum::http::HeaderMap::new();
    insert_security_headers(&mut dev, false);
    assert!(dev.get("strict-transport-security").is_none());
    assert_eq!(dev["x-content-type-options"], "nosniff");
}

/// Drive `serve_with_values` expecting a startup refusal. The timeout
/// is the point: a refusal that regressed into actually binding would
/// serve forever, so the test must fail rather than hang the suite.
async fn serve_refusal(
    bind_env: Option<String>,
    admin_key: Option<String>,
    api_secret_env: Option<String>,
) -> String {
    let dir = serve_scratch_dir();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        serve_with_values(
            dir.join("kasir.db").to_string_lossy().into_owned(),
            admin_key,
            api_secret_env,
            false,
            dir.join("images"),
            0,
            Vec::new(),
            bind_env,
        ),
    )
    .await
    .expect("startup refusal must return, not bind and serve");
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Ok(()) => panic!("this configuration must refuse to serve"),
        Err(e) => e.to_string(),
    }
}

#[tokio::test]
async fn serve_refuses_a_bind_value_that_is_not_an_ip() {
    let err = serve_refusal(Some("example.com".into()), None, None).await;
    assert!(err.contains("startup rejected"), "unexpected: {err}");
    assert!(err.contains("OZ_API_BIND"), "unexpected: {err}");
    assert!(err.contains("example.com"), "unexpected: {err}");
}

/// The composition pin for the non-loopback gate: each secret alone is
/// not enough past loopback, even with the production flag off — the
/// zero-config door must never become a LAN API with a dev-secret
/// fallback or an open token mint.
#[tokio::test]
async fn serve_refuses_non_loopback_bind_without_both_secrets() {
    let err = serve_refusal(Some("0.0.0.0".into()), Some("operator-key".into()), None).await;
    assert!(err.contains("OZ_API_SECRET"), "unexpected: {err}");

    // A whitespace-only secret is no secret.
    let err = serve_refusal(
        Some("0.0.0.0".into()),
        Some("operator-key".into()),
        Some("   ".into()),
    )
    .await;
    assert!(err.contains("OZ_API_SECRET"), "unexpected: {err}");

    let err = serve_refusal(Some("0.0.0.0".into()), None, Some("signing-secret".into())).await;
    assert!(err.contains("OZ_ADMIN_KEY"), "unexpected: {err}");
}

/// Graceful shutdown: once the shutdown future resolves, the server
/// returns Ok instead of running until killed — the exit arm
/// `serve()` relies on when its caller drops the future.
#[tokio::test]
async fn bind_and_serve_returns_ok_on_graceful_shutdown() {
    let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(bind_and_serve(
        std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        AppState::test(fresh_conn()),
        async move {
            let _ = shutdown_rx.await;
        },
    ));
    // Wait until the socket actually accepts before signalling, so the
    // Ok below proves a serving server shut down, not a bind that
    // never happened.
    let mut accepting = false;
    for _ in 0..50 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_ok()
        {
            accepting = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(accepting, "server never started accepting");
    shutdown_tx.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("graceful shutdown must complete")
        .expect("server task must not panic")
        .expect("graceful shutdown returns Ok");
}
