//! ADR-88 D10: per-request LAN tier gate — free refuses all, Plus
//! reads but grantable writes refuse naming Pro, Pro writes pass,
//! and a downgrade lands on the next request without a restart
//! (the provider is consulted per request, never cached).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::api_key_auth::{ApiKeyAuth, ApiKeyOutcome, ApiKeyVerifier, VerifiedApiKey};
use crate::mount::{MountSurface, lan_host_allowlist};
use crate::{AppState, RouterOptions, router_with_options};

const KEY: &str = "kasir_0000000000000000000000000000000000000000000000000000000000000001";

struct FakeVerifier;

impl ApiKeyVerifier for FakeVerifier {
    fn verify(&self, presented: &str, _served: Option<&str>) -> ApiKeyOutcome {
        if presented == KEY {
            ApiKeyOutcome::Valid(VerifiedApiKey {
                key_id: "key-1".into(),
                name: "sync".into(),
                // Read + grantable-write scope, so only the tier
                // gate can refuse the write below.
                permissions: vec!["products:read".into(), "inventory:adjust".into()],
            })
        } else {
            ApiKeyOutcome::Unknown
        }
    }
    fn touch(&self, _key_id: &str) {}
}

/// Provider whose answer the test flips mid-flight: the downgrade
/// proof. If the middleware cached the first answer, the flipped
/// requests would keep the old verdict.
#[derive(Clone)]
struct FlippingProvider(Arc<Mutex<LanTierAccess>>);

impl LanTierProvider for FlippingProvider {
    fn lan_tier_access(&self) -> LanTierAccess {
        *self.0.lock().unwrap()
    }
}

fn lan_app(provider: Option<Arc<dyn LanTierProvider>>) -> axum::Router {
    let mut state = AppState::test(kasirmu_core::migrations::fresh_db());
    state.surface = MountSurface::Lan;
    state.admin_key = None;
    state.api_secret = "lan-tier-test-secret".into();
    state.cors_origins = Vec::new();
    router_with_options(
        state,
        RouterOptions {
            openapi_json: Some(crate::spec::lan_spec("192.168.1.50".parse().unwrap(), 3100)),
            audit: None,
            api_keys: Some(ApiKeyAuth {
                verifier: Arc::new(FakeVerifier),
                served_store_id: Some("store-a".into()),
            }),
            host_allowlist: Some(lan_host_allowlist("192.168.1.50".parse().unwrap())),
            lan_tier: provider,
            lan_rate_limiter: None,
        },
    )
}

fn req(method: &str, uri: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "192.168.1.50:3100")
        .header("authorization", format!("Bearer {KEY}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn status_and_error(
    app: &axum::Router,
    request: Request<Body>,
) -> (StatusCode, serde_json::Value) {
    let resp = app.clone().oneshot(request).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (status, json)
}

fn read_req() -> Request<Body> {
    req("GET", "/api/v1/products", "")
}

/// Grantable write (PATCH stock, `inventory:adjust`): the handler
/// may answer 404 for the unknown SKU once the gate passes — the
/// tier assertions are about 403 vs not-403.
fn write_req() -> Request<Body> {
    req(
        "PATCH",
        "/api/v1/products/NOPE/stock",
        r#"{"delta":1,"reason":"tier-test"}"#,
    )
}

#[test]
fn grantable_write_classification_matches_write_key_map() {
    assert!(is_grantable_write("PATCH", "/api/v1/products/ABC/stock"));
    assert!(is_grantable_write("POST", "/api/v1/sales"));
    assert!(is_grantable_write("POST", "/api/v1/images:batch"));
    // Read-class POST is a read for tier purposes.
    assert!(!is_grantable_write("POST", "/api/v1/topology/plan"));
    // Admin-only / terminal channel: scope gate's refusal, not tier.
    assert!(!is_grantable_write("POST", "/api/v1/users"));
    assert!(!is_grantable_write("POST", "/api/v1/memos/x/ack"));
    assert!(!is_grantable_write("GET", "/api/v1/products"));
    assert!(!is_grantable_write("DELETE", "/api/v1/products/ABC"));
}

#[tokio::test]
async fn free_tier_refuses_reads_and_writes_naming_paid_remedy() {
    let app = lan_app(Some(Arc::new(FixedLanTierProvider(
        LanTierAccess::NoAccess,
    ))));
    for request in [read_req(), write_req()] {
        let (status, body) = status_and_error(&app, request).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], "lan_tier_required");
        assert!(
            body["message"].as_str().unwrap().contains("paid plan"),
            "remedy named: {body}"
        );
    }
}

#[tokio::test]
async fn missing_provider_fails_closed() {
    let app = lan_app(None);
    let (status, body) = status_and_error(&app, read_req()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "lan_tier_required");
}

#[tokio::test]
async fn plus_reads_but_grantable_write_refuses_naming_pro() {
    let app = lan_app(Some(Arc::new(FixedLanTierProvider(LanTierAccess::Read))));
    let (status, _) = status_and_error(&app, read_req()).await;
    assert_eq!(status, StatusCode::OK, "Plus read continues");
    let (status, body) = status_and_error(&app, write_req()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "lan_tier_required");
    assert!(
        body["message"].as_str().unwrap().contains("Pro"),
        "Pro remedy named: {body}"
    );
}

#[tokio::test]
async fn pro_write_passes_the_tier_gate() {
    let app = lan_app(Some(Arc::new(FixedLanTierProvider(
        LanTierAccess::ReadWrite,
    ))));
    let (status, body) = status_and_error(&app, write_req()).await;
    assert_ne!(status, StatusCode::FORBIDDEN, "tier gate passed: {body}");
    assert_ne!(body["error"], "lan_tier_required");
}

#[tokio::test]
async fn downgrade_takes_effect_without_restart() {
    let cell = Arc::new(Mutex::new(LanTierAccess::ReadWrite));
    let app = lan_app(Some(Arc::new(FlippingProvider(cell.clone()))));

    let (status, _) = status_and_error(&app, write_req()).await;
    assert_ne!(status, StatusCode::FORBIDDEN, "Pro write passes");

    // Downgrade below Pro: writes refuse, reads continue — same
    // router, no restart, provider consulted per request.
    *cell.lock().unwrap() = LanTierAccess::Read;
    let (status, body) = status_and_error(&app, write_req()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "lan_tier_required");
    let (status, _) = status_and_error(&app, read_req()).await;
    assert_eq!(status, StatusCode::OK, "read survives downgrade to Plus");

    // Lapse to free: reads refuse too.
    *cell.lock().unwrap() = LanTierAccess::NoAccess;
    let (status, _) = status_and_error(&app, read_req()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "lapse refuses reads");

    // Upgrade back: the next request passes again.
    *cell.lock().unwrap() = LanTierAccess::ReadWrite;
    let (status, _) = status_and_error(&app, read_req()).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn unauthenticated_peer_learns_nothing_about_tier() {
    // Tier runs inside auth: no key on a free plan is the same 401
    // as on any plan — no plan oracle for the segment.
    let app = lan_app(Some(Arc::new(FixedLanTierProvider(
        LanTierAccess::NoAccess,
    ))));
    let request = Request::builder()
        .method("GET")
        .uri("/api/v1/products")
        .header("host", "192.168.1.50:3100")
        .body(Body::empty())
        .unwrap();
    let (status, body) = status_and_error(&app, request).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "invalid_token");
}

#[tokio::test]
async fn subtracted_route_stays_404_not_tier_refusal() {
    let app = lan_app(Some(Arc::new(FixedLanTierProvider(
        LanTierAccess::NoAccess,
    ))));
    let (status, _) = status_and_error(&app, req("POST", "/api/v1/users", "{}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
