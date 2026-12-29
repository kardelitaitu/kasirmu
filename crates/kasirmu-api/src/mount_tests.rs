//! ADR-88 D1/D4/D5 slice 2: the mount surface is declared once and
//! every mount-dependent behaviour matches on it — credential set,
//! route subtraction, `SCOPE_LOCAL` registration, legacy write
//! rights, spec stamping and the Host allowlist. The LAN surface is
//! constructible here in tests only; no listener exists yet (slice 4).

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use super::*;
use crate::api_key_auth::{ApiKeyAuth, ApiKeyOutcome, ApiKeyVerifier, VerifiedApiKey};
use crate::{AppState, RouterOptions, router_with_options};

const KEY: &str = "kasir_0000000000000000000000000000000000000000000000000000000000000001";
const SECRET: &str = "mount-surface-test-secret";

struct FakeVerifier;

impl ApiKeyVerifier for FakeVerifier {
    fn verify(&self, presented: &str, _served: Option<&str>) -> ApiKeyOutcome {
        if presented == KEY {
            ApiKeyOutcome::Valid(VerifiedApiKey {
                key_id: "key-1".into(),
                name: "accounting".into(),
                permissions: vec![
                    "products:read".into(),
                    "reports:view".into(),
                    "inventory:adjust".into(),
                ],
            })
        } else {
            ApiKeyOutcome::Unknown
        }
    }
    fn touch(&self, _key_id: &str) {}
}

fn surface_app(surface: MountSurface) -> axum::Router {
    app_with_host(surface, None)
}

fn app_with_host(surface: MountSurface, host_allowlist: Option<Vec<String>>) -> axum::Router {
    let mut state = AppState::test(kasirmu_core::migrations::fresh_db());
    state.surface = surface;
    state.admin_key = None; // the dev-open trap configuration, on purpose
    state.api_secret = SECRET.to_string();
    state.cors_origins = Vec::new();
    let openapi_json = match surface {
        MountSurface::Loopback => Some(crate::spec::local_spec(3099)),
        MountSurface::Lan => Some(crate::spec::lan_spec("192.168.1.50".parse().unwrap(), 3100)),
        MountSurface::Cloud => Some(crate::spec::base_spec()),
    };
    router_with_options(
        state,
        RouterOptions {
            openapi_json,
            audit: None,
            api_keys: Some(ApiKeyAuth {
                verifier: Arc::new(FakeVerifier),
                served_store_id: Some("store-a".into()),
            }),
            host_allowlist,
            // The mount fixture is a paid (Pro+) shop: tier refusal
            // is lan_tier_tests' subject, not the surface census.
            lan_tier: Some(Arc::new(crate::lan_tier::FixedLanTierProvider(
                crate::lan_tier::LanTierAccess::ReadWrite,
            ))),
            lan_rate_limiter: None,
        },
    )
}

fn lan_app() -> axum::Router {
    app_with_host(
        MountSurface::Lan,
        Some(lan_host_allowlist("192.168.1.50".parse().unwrap())),
    )
}

fn req(method: &str, uri: &str, bearer: Option<&str>) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "192.168.1.50:3100");
    if let Some(token) = bearer {
        b = b.header("authorization", format!("Bearer {token}"));
    }
    b.body(Body::empty()).unwrap()
}

async fn status_of(app: &axum::Router, request: Request<Body>) -> StatusCode {
    app.clone().oneshot(request).await.unwrap().status()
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

fn jwt(permissions: Option<&[&str]>, terminal_id: Option<&str>) -> String {
    let perms: Option<Vec<String>> = permissions.map(|p| p.iter().map(|s| s.to_string()).collect());
    crate::auth::create_token_full(
        "mount-test",
        Some(1),
        None,
        terminal_id,
        perms.as_deref(),
        Some(SECRET),
    )
    .unwrap()
    .token
}

#[test]
fn surface_policy_table_matches_adr88_d4() {
    // (single_tenant, legacy_writes, accepts_jwt, accepts_keys,
    //  admin_router, public_mint_and_health, scope_local)
    let table = [
        (
            MountSurface::Loopback,
            (true, true, true, true, true, true, true),
        ),
        (
            MountSurface::Lan,
            (true, false, false, true, false, false, true),
        ),
        (
            MountSurface::Cloud,
            (false, false, true, false, true, true, false),
        ),
    ];
    for (surface, expected) in table {
        assert_eq!(
            (
                surface.is_single_tenant(),
                surface.legacy_writes_allowed(),
                surface.accepts_jwt(),
                surface.accepts_api_keys(),
                surface.registers_admin_router(),
                surface.registers_public_surface(),
                surface.registers_scope_local(),
            ),
            expected,
            "{surface:?} policy drifted from ADR-88 D4"
        );
    }
}

#[tokio::test]
async fn lan_refuses_every_jwt_class_before_validation() {
    let app = lan_app();
    for (label, token) in [
        ("legacy", jwt(None, None)),
        ("scoped", jwt(Some(&["products:read"]), None)),
        ("terminal", jwt(Some(&["products:read"]), Some("term-1"))),
        ("garbage", "not-a-token".to_string()),
    ] {
        let (status, body) =
            status_and_error(&app, req("GET", "/api/v1/products", Some(&token))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{label} JWT on LAN");
        assert_eq!(body["error"], "invalid_token", "{label} JWT on LAN");
    }
    // No credential at all is the same refusal: no oracle.
    let (status, body) = status_and_error(&app, req("GET", "/api/v1/products", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "invalid_token");
}

#[tokio::test]
async fn lan_accepts_a_scoped_key_and_registers_scope_local() {
    let app = lan_app();
    assert_eq!(
        status_of(&app, req("GET", "/api/v1/products", Some(KEY))).await,
        StatusCode::OK
    );
    // Daily summary (SCOPE_LOCAL) registers on LAN: single-tenant.
    let daily = "/api/v1/reports/daily?from=2026-12-01&to=2026-12-01";
    assert_eq!(
        status_of(&app, req("GET", daily, Some(KEY))).await,
        StatusCode::OK,
        "daily summary must register on the LAN surface"
    );
    // Key-gated spec: valid key reads it, no key does not.
    assert_eq!(
        status_of(&app, req("GET", "/api/openapi.json", Some(KEY))).await,
        StatusCode::OK
    );
    assert_eq!(
        status_of(&app, req("GET", "/api/openapi.json", None)).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn lan_admin_mint_and_health_are_absent_by_construction() {
    let app = lan_app();
    // Even with a valid key AND the admin factor presented, these
    // paths do not exist on LAN (404, not 401/403) — with admin_key
    // configured as None, the dev-open trap configuration.
    for (method, uri) in [
        ("GET", "/api/v1/health"),
        ("POST", "/api/v1/tokens"),
        ("POST", "/api/v1/terminals"),
        ("POST", "/api/v1/terminals/t1/revoke"),
        ("POST", "/api/v1/tokens/revoke"),
        ("POST", "/api/v1/tokens/revoke-all"),
        ("PUT", "/api/v1/tenants/t1/plan"),
        ("GET", "/api/v1/settings"),
        ("PUT", "/api/v1/settings"),
    ] {
        let mut request = req(method, uri, Some(KEY));
        request
            .headers_mut()
            .insert("x-admin-key", "anything".parse().unwrap());
        assert_eq!(
            status_of(&app, request).await,
            StatusCode::NOT_FOUND,
            "{method} {uri} must not exist on LAN"
        );
    }
}

/// A path NO surface registers keeps the pre-existing behaviour:
/// 401 without a credential, and the gate's fail-closed 403 for a
/// scoped mutating request — only subtracted operations 404.
#[tokio::test]
async fn unknown_paths_keep_existing_auth_and_gate_behaviour() {
    let app = surface_app(MountSurface::Loopback);
    assert_eq!(
        status_of(&app, req("GET", "/api/v1/nope", None)).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status_of(&app, req("POST", "/api/v1/nope", Some(KEY))).await,
        StatusCode::FORBIDDEN,
        "unmapped mutating route fails closed at the gate"
    );
}

#[tokio::test]
async fn cloud_refuses_keys_and_daily_but_keeps_jwt_and_admin() {
    let app = surface_app(MountSurface::Cloud);
    // A verifier is configured in this fixture on purpose: the
    // surface, not the embedder's options, decides keys are refused.
    let (status, body) = status_and_error(&app, req("GET", "/api/v1/products", Some(KEY))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "invalid_token");
    let daily = "/api/v1/reports/daily?from=2026-12-01&to=2026-12-01";
    // A tenant-carrying scoped token, so the tenant guard is not
    // the refusal being measured: the route itself is absent.
    let tenant_token = crate::auth::create_token_full(
        "mount-test",
        Some(1),
        Some("tenant-a"),
        None,
        Some(&["reports:view".to_string()]),
        Some(SECRET),
    )
    .unwrap()
    .token;
    assert_eq!(
        status_of(&app, req("GET", daily, Some(&tenant_token))).await,
        StatusCode::NOT_FOUND,
        "SCOPE_LOCAL stays absent on cloud"
    );
    assert_eq!(
        status_of(&app, req("GET", "/api/v1/health", None)).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn loopback_keeps_both_credential_classes_and_public_surface() {
    let app = surface_app(MountSurface::Loopback);
    assert_eq!(
        status_of(&app, req("GET", "/api/v1/health", None)).await,
        StatusCode::OK
    );
    assert_eq!(
        status_of(&app, req("GET", "/api/v1/products", Some(KEY))).await,
        StatusCode::OK
    );
    assert_eq!(
        status_of(&app, req("GET", "/api/v1/products", Some(&jwt(None, None)))).await,
        StatusCode::OK
    );
    let daily = "/api/v1/reports/daily?from=2026-12-01&to=2026-12-01";
    assert_eq!(
        status_of(&app, req("GET", daily, Some(KEY))).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn lan_host_allowlist_is_parameterised_and_fail_closed() {
    let app = lan_app();
    // Bind IP and kasirmu.local pass; a rebound name does not.
    for (host, expected) in [
        ("192.168.1.50:3100", StatusCode::OK),
        ("kasirmu.local:3100", StatusCode::OK),
        ("kasirmu.local", StatusCode::OK),
        ("attacker.example:3100", StatusCode::BAD_REQUEST),
        ("127.0.0.1:3100", StatusCode::BAD_REQUEST),
        ("localhost:3100", StatusCode::BAD_REQUEST),
    ] {
        let request = Request::builder()
            .uri("/api/v1/products")
            .header("host", host)
            .header("authorization", format!("Bearer {KEY}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(status_of(&app, request).await, expected, "Host {host}");
    }
    // No allowlist parameterised on LAN: fail closed, every host refused.
    let unparameterised = surface_app(MountSurface::Lan);
    assert_eq!(
        status_of(&unparameterised, req("GET", "/api/v1/products", Some(KEY))).await,
        StatusCode::BAD_REQUEST,
        "LAN without a Host allowlist must refuse, not guess"
    );
}

#[test]
fn host_allowlist_shapes() {
    assert_eq!(
        loopback_host_allowlist(),
        vec!["127.0.0.1", "localhost", "[::1]"]
    );
    let v4: IpAddr = "192.168.1.50".parse().unwrap();
    assert_eq!(
        lan_host_allowlist(v4),
        vec!["192.168.1.50", "kasirmu.local"]
    );
    let v6: IpAddr = "fd00::50".parse().unwrap();
    assert_eq!(lan_host_allowlist(v6), vec!["[fd00::50]", "kasirmu.local"]);
    let allow = lan_host_allowlist(v4);
    assert!(host_allowed(&allow, "192.168.1.50:3100"));
    assert!(host_allowed(&allow, "KASIRMU.LOCAL.:3100"));
    assert!(!host_allowed(&allow, "kasirmu.local.evil.example"));
    assert!(!host_allowed(&allow, "192.168.1.50:bad"));
    assert!(!host_allowed(&allow, ""));
}

fn spec_operations(spec: &serde_json::Value) -> BTreeSet<(String, String)> {
    let mut ops = BTreeSet::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        for verb in item.as_object().unwrap().keys() {
            if crate::spec::is_operation_key(verb) {
                ops.insert((verb.to_uppercase(), path.clone()));
            }
        }
    }
    ops
}

#[test]
fn per_surface_route_census_matches_spec_documents() {
    let cases = [
        (MountSurface::Cloud, crate::spec::base_spec()),
        (MountSurface::Loopback, crate::spec::local_spec(3099)),
        (
            MountSurface::Lan,
            crate::spec::lan_spec("192.168.1.50".parse().unwrap(), 3100),
        ),
    ];
    for (surface, spec) in cases {
        assert_eq!(
            spec_operations(&spec),
            expected_operations(surface),
            "{surface:?} spec operation set drifted from the route census"
        );
    }
    // The subtraction is real, not a relabel: LAN documents strictly
    // fewer operations than loopback, and daily is in both.
    let lan = expected_operations(MountSurface::Lan);
    let loopback = expected_operations(MountSurface::Loopback);
    assert!(lan.len() < loopback.len());
    assert!(lan.contains(&("GET".into(), "/api/v1/reports/daily".into())));
    assert!(
        !expected_operations(MountSurface::Cloud)
            .contains(&("GET".into(), "/api/v1/reports/daily".into()))
    );
}

#[test]
fn lan_spec_stamps_are_truthful() {
    let spec = crate::spec::lan_spec("192.168.1.50".parse().unwrap(), 3100);
    assert_eq!(spec["servers"][0]["url"], "https://192.168.1.50:3100");
    let schemes = spec["components"]["securitySchemes"].as_object().unwrap();
    assert!(schemes.contains_key("apiKeyAuth"));
    assert!(!schemes.contains_key("bearerAuth"), "no JWT scheme on LAN");
    assert!(
        !schemes.contains_key("adminKeyAuth"),
        "no admin factor on LAN"
    );
    for (path, item) in spec["paths"].as_object().unwrap() {
        for (verb, op) in item.as_object().unwrap() {
            if !crate::spec::is_operation_key(verb) {
                continue;
            }
            assert_eq!(op["x-legacy-full-access"], false, "{verb} {path}");
            assert_eq!(op["x-admin-key"], false, "{verb} {path}");
            assert_eq!(
                op["security"],
                serde_json::json!([{ "apiKeyAuth": [] }]),
                "{verb} {path} must advertise key auth only"
            );
        }
    }
}
