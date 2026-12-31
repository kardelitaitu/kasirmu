//! ADR-87 D4/D5 sub-slice 4B: named API key auth integration.
//!
//! The fake verifier stands in for `kasirmu-local-api`'s store-backed
//! implementation; the router, scope gate, audit middleware, and JWT
//! path under test are the real ones.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::api_audit::{ApiWriteEvent, AuditSink};
use crate::{AppState, RouterOptions, router_with_options};

fn key(n: u64) -> String {
    format!("kasir_{n:064x}")
}

fn valid(name: &str, permissions: &[&str]) -> ApiKeyOutcome {
    ApiKeyOutcome::Valid(VerifiedApiKey {
        key_id: format!("key-id-{name}"),
        name: name.to_string(),
        permissions: permissions.iter().map(|p| p.to_string()).collect(),
    })
}

/// In-memory verifier: presented string -> outcome, plus a flip-able
/// revocation flag for the accounting key (no-cache pin) and a touch
/// recorder (off-path last_used pin).
struct FakeVerifier {
    outcomes: HashMap<String, ApiKeyOutcome>,
    accounting_revoked: Arc<AtomicBool>,
    touches: Arc<Mutex<Vec<String>>>,
}

impl ApiKeyVerifier for FakeVerifier {
    fn verify(&self, presented: &str, _served_store_id: Option<&str>) -> ApiKeyOutcome {
        if presented == key(1) && self.accounting_revoked.load(Ordering::SeqCst) {
            return ApiKeyOutcome::Revoked;
        }
        self.outcomes
            .get(presented)
            .cloned()
            .unwrap_or(ApiKeyOutcome::Unknown)
    }

    fn touch(&self, key_id: &str) {
        self.touches.lock().unwrap().push(key_id.to_string());
    }
}

struct Fake {
    verifier: Arc<FakeVerifier>,
    revoked: Arc<AtomicBool>,
    touches: Arc<Mutex<Vec<String>>>,
}

fn fake() -> Fake {
    let revoked = Arc::new(AtomicBool::new(false));
    let touches = Arc::new(Mutex::new(Vec::new()));
    let outcomes = HashMap::from([
        (key(1), valid("accounting", &["sales:view"])),
        (key(2), valid("catalog", &["products:read"])),
        (key(3), ApiKeyOutcome::Revoked),
        (key(4), ApiKeyOutcome::Expired),
        (key(5), ApiKeyOutcome::WrongStore),
        (key(6), valid("stock-sync", &["inventory:adjust"])),
    ]);
    Fake {
        verifier: Arc::new(FakeVerifier {
            outcomes,
            accounting_revoked: revoked.clone(),
            touches: touches.clone(),
        }),
        revoked,
        touches,
    }
}

#[derive(Default)]
struct Collector(Mutex<Vec<ApiWriteEvent>>);

impl AuditSink for Collector {
    fn record(&self, event: &ApiWriteEvent) {
        self.0.lock().unwrap().push(event.clone());
    }
}

static SECRET_SEQ: AtomicU64 = AtomicU64::new(0);

/// Router mounted the way the local API mounts it: single-tenant
/// marker outside, verifier + audit sink through `RouterOptions`.
/// Returns the router and its signing secret (unique per app so the
/// process-global revocation registry cannot leak between tests).
fn app(
    verifier: Option<Arc<dyn ApiKeyVerifier>>,
    audit: Option<Arc<dyn AuditSink>>,
) -> (axum::Router, String) {
    let secret = format!(
        "api-key-auth-test-secret-{}",
        SECRET_SEQ.fetch_add(1, Ordering::SeqCst)
    );
    let mut state = AppState::test(kasirmu_core::migrations::fresh_db());
    state.admin_key = Some("operator-key".into());
    state.api_secret = secret.clone();
    let router = router_with_options(
        state,
        RouterOptions {
            openapi_json: None,
            audit,
            api_keys: verifier.map(|verifier| ApiKeyAuth {
                verifier,
                served_store_id: Some("store-a".to_string()),
            }),
            host_allowlist: None,
            lan_tier: None,
            lan_rate_limiter: None,
        },
    )
    .layer(axum::middleware::from_fn(
        |mut req: axum::extract::Request, next: axum::middleware::Next| async move {
            req.extensions_mut()
                .insert(crate::routes::tokens::SingleTenantSurface);
            next.run(req).await
        },
    ));
    (router, secret)
}

fn bearer(method: &str, uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

async fn error_code(resp: axum::response::Response) -> String {
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["error"].as_str().unwrap_or_default().to_string()
}

#[test]
fn key_shape_is_prefix_plus_64_lowercase_hex() {
    assert!(looks_like_api_key(&key(1)));
    assert!(!looks_like_api_key("kasir_xyz"));
    assert!(!looks_like_api_key(&format!("kasir_{}", "A".repeat(64))));
    assert!(!looks_like_api_key(&format!("kasir_{}", "a".repeat(63))));
    assert!(!looks_like_api_key(&format!("kasir_{}", "a".repeat(65))));
    assert!(!looks_like_api_key("eyJhbGciOiJIUzI1NiJ9"));
}

#[test]
fn synthesized_claims_are_scoped_and_never_terminal_or_tenant() {
    let verified = VerifiedApiKey {
        key_id: "key-id-1".into(),
        name: "accounting".into(),
        permissions: vec!["sales:view".into()],
    };
    let claims = synthesize_claims(&verified, 1_700_000_000);
    assert_eq!(claims.sub, "accounting");
    assert_eq!(claims.jti, "key-id-1");
    assert_eq!(claims.permissions, Some(vec!["sales:view".to_string()]));
    assert_eq!(claims.terminal_id, None);
    assert_eq!(claims.tenant_id, None);
    assert_eq!(claims.iat, 1_700_000_000);
    // One hour: claims live for one request only (the verifier already
    // checked the key's real expiry); a sane, bounded exp keeps any
    // downstream lifetime logic from treating the key as immortal.
    assert_eq!(claims.exp, 1_700_000_000 + 3600);
}

/// `exp = now + 3600` must saturate, not overflow: the caller
/// bounds `now` to a real epoch today, but this is a public
/// synthesiser and an extreme `now` panicking (debug) or wrapping
/// to a long-expired `exp` (release) is exactly the timestamp-
/// overflow class refused elsewhere in this crate.
#[test]
fn synthesized_claims_saturate_at_extreme_now() {
    let verified = VerifiedApiKey {
        key_id: "key-id-1".into(),
        name: "accounting".into(),
        permissions: vec![],
    };
    let claims = synthesize_claims(&verified, usize::MAX);
    assert_eq!(claims.iat, usize::MAX);
    assert_eq!(claims.exp, usize::MAX);
    let claims = synthesize_claims(&verified, usize::MAX - 10);
    assert_eq!(claims.exp, usize::MAX);
}

#[tokio::test]
async fn valid_key_reads_sales_list() {
    let fake = fake();
    let (app, _secret) = app(Some(fake.verifier.clone()), None);
    let resp = app
        .oneshot(bearer("GET", "/api/v1/sales", &key(1)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn key_without_sales_view_is_insufficient_scope() {
    let fake = fake();
    let (app, _secret) = app(Some(fake.verifier.clone()), None);
    let resp = app
        .oneshot(bearer("GET", "/api/v1/sales", &key(2)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(resp).await, "insufficient_scope");
}

#[tokio::test]
async fn key_refusals_use_existing_401_taxonomy() {
    let fake = fake();
    let cases = [
        (key(99), "invalid_token"), // unknown
        (key(3), "token_revoked"),
        (key(4), "token_expired"),
        (key(5), "invalid_token"), // wrong store: no oracle code
        ("kasir_not-hex".to_string(), "invalid_token"), // malformed
        (format!("kasir_{}", "g".repeat(64)), "invalid_token"),
    ];
    for (presented, code) in cases {
        let (app, _secret) = app(Some(fake.verifier.clone()), None);
        let resp = app
            .oneshot(bearer("GET", "/api/v1/sales", &presented))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{presented}");
        assert_eq!(
            resp.headers()
                .get(axum::http::header::WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok()),
            Some("Bearer"),
            "{presented}"
        );
        assert_eq!(error_code(resp).await, code, "{presented}");
    }
}

#[tokio::test]
async fn mount_without_verifier_rejects_keys_as_invalid_token() {
    // Cloud / standalone shape: no verifier configured, so a kasir_
    // bearer is just an invalid token — never a JWT attempt that
    // could succeed some other way.
    let (app, _secret) = app(None, None);
    let resp = app
        .oneshot(bearer("GET", "/api/v1/sales", &key(1)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(error_code(resp).await, "invalid_token");
}

#[tokio::test]
async fn revocation_lands_on_the_next_request_no_cache() {
    let fake = fake();
    let (app, _secret) = app(Some(fake.verifier.clone()), None);
    let resp = app
        .clone()
        .oneshot(bearer("GET", "/api/v1/sales", &key(1)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    fake.revoked.store(true, Ordering::SeqCst);
    let resp = app
        .oneshot(bearer("GET", "/api/v1/sales", &key(1)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(error_code(resp).await, "token_revoked");
}

#[tokio::test]
async fn legacy_and_terminal_jwts_still_work_beside_keys() {
    let fake = fake();
    let (app, secret) = app(Some(fake.verifier.clone()), None);
    let legacy = crate::auth::create_token_full("legacy", Some(1), None, None, None, Some(&secret))
        .unwrap()
        .token;
    let resp = app
        .clone()
        .oneshot(bearer("GET", "/api/v1/sales", &legacy))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "legacy JWT");

    let terminal = crate::auth::create_token_full(
        "terminal-1",
        Some(1),
        None,
        Some("term-1"),
        Some(&["sales:view".to_string()]),
        Some(&secret),
    )
    .unwrap()
    .token;
    let resp = app
        .oneshot(bearer("GET", "/api/v1/sales", &terminal))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "terminal JWT");
}

#[tokio::test]
async fn write_scoped_key_replaces_admin_factor_on_grantable_route() {
    // Slice 5A (ADR-87 D6): inventory:adjust clears the
    // WRITE_KEY_MAP gate AND the handler scope arm replaces the
    // X-Admin-Key factor, so no admin header is needed. The product
    // does not exist in this fixture, so 404 (not 401) is the proof
    // authorisation passed; the stocked success path is pinned in
    // routes::write_auth tests.
    let fake = fake();
    let (app, _secret) = app(Some(fake.verifier.clone()), None);
    let req = Request::builder()
        .method("PATCH")
        .uri("/api/v1/products/SKU-1/stock")
        .header("Authorization", format!("Bearer {}", key(6)))
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"delta":1}"#))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(resp).await, "product not found");
}

#[tokio::test]
async fn key_write_audit_event_carries_key_id_jwt_write_does_not() {
    let fake = fake();
    let collector = Arc::new(Collector::default());
    let (app, secret) = app(
        Some(fake.verifier.clone()),
        Some(collector.clone() as Arc<dyn AuditSink>),
    );
    // Key write (scope authorises; product missing -> 404, the
    // audit middleware records refused writes too).
    let req = Request::builder()
        .method("PATCH")
        .uri("/api/v1/products/SKU-1/stock")
        .header("Authorization", format!("Bearer {}", key(6)))
        .header("X-Admin-Key", "operator-key")
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"delta":1}"#))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let legacy = crate::auth::create_token_full("legacy", Some(1), None, None, None, Some(&secret))
        .unwrap()
        .token;
    let req = Request::builder()
        .method("PATCH")
        .uri("/api/v1/products/SKU-1/stock")
        .header("Authorization", format!("Bearer {legacy}"))
        .header("X-Admin-Key", "operator-key")
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"delta":1}"#))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let events = collector.0.lock().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].key_id.as_deref(), Some("key-id-stock-sync"));
    assert_eq!(events[0].token_label.as_deref(), Some("stock-sync"));
    assert_eq!(events[1].key_id, None, "JWT writes carry no key id");
}

#[tokio::test]
async fn valid_key_use_touches_last_used_off_request_path() {
    let fake = fake();
    let (app, _secret) = app(Some(fake.verifier.clone()), None);
    let resp = app
        .oneshot(bearer("GET", "/api/v1/sales", &key(1)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    // Touch is spawned off the request path; poll briefly.
    for _ in 0..100 {
        if fake
            .touches
            .lock()
            .unwrap()
            .iter()
            .any(|t| t == "key-id-accounting")
        {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("touch never landed: {:?}", fake.touches.lock().unwrap());
}

/// A repeated `Authorization` header is an ambiguous credential:
/// `headers.get` reads the first value only, so which credential
/// authenticated the request depended on header order — a valid key
/// followed by garbage passed, and any intermediary that appends
/// its own header (or a client that smuggles a second one past a
/// proxy that reads the last) disagrees with this door about who
/// called. The duplicate-idempotency-key and duplicate-query-param
/// refusals set the house rule: a repeated known header refuses
/// rather than narrowing to one value. Both orders, and a key/JWT
/// pair, answer the same `invalid_token`.
#[tokio::test]
async fn duplicate_authorization_headers_refuse_instead_of_first_wins() {
    let fake = fake();
    let (app, secret) = app(Some(fake.verifier.clone()), None);
    let jwt = crate::auth::create_token_full("script", None, None, None, None, Some(&secret))
        .expect("mint")
        .token;
    let cases: Vec<(String, String)> = vec![
        (key(1), "garbage".to_string()),
        ("garbage".to_string(), key(1)),
        (key(1), jwt.clone()),
        (jwt, key(1)),
        (key(1), key(1)),
    ];
    for (first, second) in cases {
        let req = Request::builder()
            .method("GET")
            .uri("/api/v1/sales")
            .header("Authorization", format!("Bearer {first}"))
            .header("Authorization", format!("Bearer {second}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            req.headers()
                .get_all(axum::http::header::AUTHORIZATION)
                .iter()
                .count(),
            2,
            "fixture must really carry two Authorization headers"
        );
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "duplicate Authorization must refuse, not first-wins"
        );
        assert_eq!(error_code(resp).await, "invalid_token");
    }
    assert!(
        fake.touches.lock().unwrap().is_empty(),
        "a refused duplicate must not touch last_used"
    );
}
