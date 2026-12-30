//! ADR-87 slice 5A/5E: handler gate replacement + compat pins.
//!
//! Unit pins for `authorize_grantable_write`'s three credential
//! shapes, real-router pins for the five grantable master-data
//! handlers (scope replaces the admin factor; legacy and terminal
//! behaviour unchanged), and the call-site census that keeps a new
//! admin-factor handler from shipping unclassified.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Request, StatusCode};
use axum::response::Response;
use tower::ServiceExt;

use super::authorize_grantable_write;
use crate::auth::{ApiTokenClaims, TokenResponse};
use crate::{AppState, router};

// ── Unit pins: authorize_grantable_write ────────────────────────────

fn claims(terminal_id: Option<&str>, permissions: Option<&[&str]>) -> ApiTokenClaims {
    ApiTokenClaims {
        sub: "write-auth-test".into(),
        jti: "write-auth-test-jti".into(),
        exp: 4_102_444_800,
        iat: 1_700_000_000,
        tenant_id: Some("default".into()),
        terminal_id: terminal_id.map(str::to_string),
        permissions: permissions.map(|keys| keys.iter().map(|k| k.to_string()).collect()),
    }
}

fn headers(admin_key: Option<&str>) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Some(key) = admin_key {
        headers.insert("x-admin-key", HeaderValue::from_str(key).unwrap());
    }
    headers
}

async fn body_json(resp: Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 8192).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
}

fn required_of(json: &serde_json::Value) -> Vec<String> {
    json["required"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|v| v.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// The slice-5 point: a scoped credential holding the route's key
/// writes WITHOUT the install-secret admin key, even though one is
/// configured. A stray wrong admin header is not consulted either —
/// scope replaced the factor, it did not stack on it.
#[test]
fn scoped_with_required_key_passes_without_admin_key() {
    let scoped = claims(None, Some(&["inventory:adjust"]));
    assert!(
        authorize_grantable_write(
            crate::mount::MountSurface::Loopback,
            &headers(None),
            &scoped,
            Some("operator-key"),
            &["inventory:adjust"]
        )
        .is_ok()
    );
    assert!(
        authorize_grantable_write(
            crate::mount::MountSurface::Loopback,
            &headers(Some("wrong-key")),
            &scoped,
            Some("operator-key"),
            &["inventory:adjust"],
        )
        .is_ok(),
        "the admin header must not be consulted on the scoped arm"
    );
}

/// A scoped credential missing a key is a 403 naming exactly the
/// missing keys — and the admin key does not rescue it.
#[tokio::test]
async fn scoped_missing_key_403_names_missing_and_admin_key_does_not_rescue() {
    let scoped = claims(None, Some(&["products:create"]));
    for admin in [None, Some("operator-key")] {
        let resp = authorize_grantable_write(
            crate::mount::MountSurface::Loopback,
            &headers(admin),
            &scoped,
            Some("operator-key"),
            &["products:create", "inventory:adjust"],
        )
        .unwrap_err();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "admin={admin:?}");
        let json = body_json(resp).await;
        assert_eq!(json["error"], "insufficient_scope");
        assert_eq!(required_of(&json), vec!["inventory:adjust".to_string()]);
    }

    // Empty scope names every required key, in required order.
    let empty = claims(None, Some(&[]));
    let resp = authorize_grantable_write(
        crate::mount::MountSurface::Loopback,
        &headers(None),
        &empty,
        Some("operator-key"),
        &["products:create", "inventory:adjust"],
    )
    .unwrap_err();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        required_of(&body_json(resp).await),
        vec![
            "products:create".to_string(),
            "inventory:adjust".to_string()
        ]
    );
}

/// Exact membership only: wildcards that satisfy in-app
/// `has_permission` never satisfy a write, handler arm included.
#[tokio::test]
async fn scoped_wildcard_does_not_satisfy() {
    for held in [&["inventory:*"][..], &["*"][..]] {
        let scoped = claims(None, Some(held));
        let resp = authorize_grantable_write(
            crate::mount::MountSurface::Loopback,
            &headers(None),
            &scoped,
            Some("operator-key"),
            &["inventory:adjust"],
        )
        .unwrap_err();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "held={held:?}");
        assert_eq!(
            required_of(&body_json(resp).await),
            vec!["inventory:adjust".to_string()]
        );
    }
}

/// Terminal identity is denied master-data writes unconditionally:
/// smuggled write keys, a valid admin key, legacy shape, and even a
/// dev-open mount (no configured admin key) all refuse 403.
#[tokio::test]
async fn terminal_identity_always_403() {
    let cases = [
        // Scoped terminal carrying the exact required key + admin key.
        (
            claims(Some("term-1"), Some(&["inventory:adjust"])),
            Some("operator-key"),
            Some("operator-key"),
        ),
        // Legacy-shaped terminal + admin key (pre-slice behaviour).
        (
            claims(Some("term-1"), None),
            Some("operator-key"),
            Some("operator-key"),
        ),
        // Terminal with no admin header at all: 403, not 401 — the
        // denial is about identity, not the missing factor.
        (
            claims(Some("term-1"), Some(&["inventory:adjust"])),
            None,
            Some("operator-key"),
        ),
        // Dev-open mount: still denied.
        (
            claims(Some("term-1"), Some(&["inventory:adjust"])),
            None,
            None,
        ),
    ];
    for (claims, admin_header, configured) in cases {
        let resp = authorize_grantable_write(
            crate::mount::MountSurface::Loopback,
            &headers(admin_header),
            &claims,
            configured,
            &["inventory:adjust"],
        )
        .unwrap_err();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        let json = body_json(resp).await;
        assert_eq!(json["error"], "insufficient_scope");
        assert!(
            json["message"]
                .as_str()
                .unwrap_or_default()
                .contains("registered terminal"),
            "terminal refusal keeps naming the reason: {json}"
        );
    }
}

/// Legacy (`permissions: None`) keeps the operator factor exactly:
/// missing/wrong admin key is 401 `invalid_admin_key`, the right key
/// passes, and a mount with no configured key stays dev-open.
#[tokio::test]
async fn legacy_keeps_admin_factor_and_dev_open() {
    let legacy = claims(None, None);
    for admin in [None, Some("wrong-key")] {
        let resp = authorize_grantable_write(
            crate::mount::MountSurface::Loopback,
            &headers(admin),
            &legacy,
            Some("operator-key"),
            &["inventory:adjust"],
        )
        .unwrap_err();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "admin={admin:?}");
        assert_eq!(body_json(resp).await["error"], "invalid_admin_key");
    }
    assert!(
        authorize_grantable_write(
            crate::mount::MountSurface::Loopback,
            &headers(Some("operator-key")),
            &legacy,
            Some("operator-key"),
            &["inventory:adjust"],
        )
        .is_ok()
    );
    assert!(
        authorize_grantable_write(
            crate::mount::MountSurface::Loopback,
            &headers(None),
            &legacy,
            None,
            &["inventory:adjust"]
        )
        .is_ok(),
        "dev-open (no configured admin key) is preserved for legacy"
    );
}

/// ADR-88 D5: on LAN the admin factor authorises nothing — a
/// legacy claim (which cannot exist there; keys-only auth) is
/// refused even with the correct admin key presented, and even
/// in the dev-open configuration (`None`) that authorises it on
/// loopback. A scoped key with the route's permission still
/// passes: scope is the only factor on LAN.
#[tokio::test]
async fn lan_admin_factor_never_authorises_a_legacy_write() {
    let legacy = claims(None, None);
    for configured in [Some("operator-key"), None] {
        let resp = authorize_grantable_write(
            crate::mount::MountSurface::Lan,
            &headers(Some("operator-key")),
            &legacy,
            configured,
            &["inventory:adjust"],
        )
        .expect_err("legacy write on LAN must refuse whatever the admin factor says");
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    let scoped = claims(None, Some(&["inventory:adjust"]));
    assert!(
        authorize_grantable_write(
            crate::mount::MountSurface::Lan,
            &headers(None),
            &scoped,
            None,
            &["inventory:adjust"],
        )
        .is_ok(),
        "scoped key writes on LAN with no admin factor at all"
    );
}

// ── Real-router pins (5E) ───────────────────────────────────────────

static SECRET_SEQ: AtomicU64 = AtomicU64::new(0);

/// The real router on a loopback-shaped mount with an operator admin
/// key configured — the mount where the old factor bit. Unique
/// signing secret per app so the process-global revocation registry
/// cannot leak between tests.
fn app() -> (Router, String) {
    let secret = format!(
        "write-auth-test-secret-{}",
        SECRET_SEQ.fetch_add(1, Ordering::SeqCst)
    );
    let mut state = AppState::test(kasirmu_core::migrations::fresh_db());
    state.admin_key = Some("operator-key".into());
    state.api_secret = secret.clone();
    (router(state), secret)
}

fn mint(secret: &str, terminal_id: Option<&str>, permissions: Option<&[&str]>) -> TokenResponse {
    let owned: Option<Vec<String>> =
        permissions.map(|keys| keys.iter().map(|k| k.to_string()).collect());
    crate::auth::create_token_full(
        "write-auth-router-test",
        Some(1),
        Some("default"),
        terminal_id,
        owned.as_deref(),
        Some(secret),
    )
    .unwrap()
}

fn request(
    method: &str,
    uri: &str,
    token: &str,
    admin_key: Option<&str>,
    body: Option<&str>,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"));
    if let Some(key) = admin_key {
        builder = builder.header("x-admin-key", key);
    }
    match body {
        Some(body) => builder
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

const CREATE_WA1: &str = r#"{"sku":"WA-1","name":"Widget","price":{"minor_units":100,"currency":"USD"},"initial_stock":10}"#;

/// Seed WA-1 with stock 10 through the legacy+admin path, which also
/// pins that legacy+admin may create with `initial_stock > 0`.
async fn seed_wa1(app: &Router, secret: &str) {
    let legacy = mint(secret, None, None);
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/products",
            &legacy.token,
            Some("operator-key"),
            Some(CREATE_WA1),
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::CREATED,
        "legacy+admin seed create"
    );
}

/// Scoped `inventory:adjust` adjusts stock with NO admin key — the
/// behaviour the Slice-4 interim pin asserted was still refused.
#[tokio::test]
async fn router_scoped_stock_patch_succeeds_without_admin_key() {
    let (app, secret) = app();
    seed_wa1(&app, &secret).await;
    let scoped = mint(&secret, None, Some(&["inventory:adjust"]));
    let resp = app
        .oneshot(request(
            "PATCH",
            "/api/v1/products/WA-1/stock",
            &scoped.token,
            None,
            Some(r#"{"delta":5}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["previous_qty"], 10);
    assert_eq!(json["new_qty"], 15);
}

/// Legacy stock patch: 401 without the admin key, 200 with it —
/// unchanged by the slice.
#[tokio::test]
async fn router_legacy_stock_patch_needs_admin_key() {
    let (app, secret) = app();
    seed_wa1(&app, &secret).await;
    let legacy = mint(&secret, None, None);

    let resp = app
        .clone()
        .oneshot(request(
            "PATCH",
            "/api/v1/products/WA-1/stock",
            &legacy.token,
            None,
            Some(r#"{"delta":1}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(resp).await["error"], "invalid_admin_key");

    let resp = app
        .oneshot(request(
            "PATCH",
            "/api/v1/products/WA-1/stock",
            &legacy.token,
            Some("operator-key"),
            Some(r#"{"delta":1}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// A terminal token smuggling `inventory:adjust` passes the scope
/// gate (exact key present) and must still be refused by the
/// handler, admin key or not.
#[tokio::test]
async fn router_terminal_with_smuggled_key_and_admin_key_403_on_stock() {
    let (app, secret) = app();
    seed_wa1(&app, &secret).await;
    let terminal = mint(&secret, Some("term-1"), Some(&["inventory:adjust"]));
    let resp = app
        .oneshot(request(
            "PATCH",
            "/api/v1/products/WA-1/stock",
            &terminal.token,
            Some("operator-key"),
            Some(r#"{"delta":1}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(resp).await["error"], "insufficient_scope");
}

/// Scoped credential without the route key: 403 naming it (the gate
/// refuses first; the handler arm is unit-pinned above).
#[tokio::test]
async fn router_scoped_missing_key_403_names_it() {
    let (app, secret) = app();
    seed_wa1(&app, &secret).await;
    let scoped = mint(&secret, None, Some(&["products:read"]));
    let resp = app
        .oneshot(request(
            "PATCH",
            "/api/v1/products/WA-1/stock",
            &scoped.token,
            None,
            Some(r#"{"delta":1}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "insufficient_scope");
    assert_eq!(required_of(&json), vec!["inventory:adjust".to_string()]);
}

/// `initial_stock > 0` is a stock write hiding in a create body the
/// gate cannot see: `products:create` alone is refused naming
/// `inventory:adjust`; both keys create; `products:create` alone
/// with no initial stock still creates.
#[tokio::test]
async fn router_product_create_initial_stock_needs_inventory_adjust() {
    let (app, secret) = app();
    let create_only = mint(&secret, None, Some(&["products:create"]));
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/products",
            &create_only.token,
            None,
            Some(CREATE_WA1),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "insufficient_scope");
    assert_eq!(required_of(&json), vec!["inventory:adjust".to_string()]);

    // No initial stock: products:create alone suffices, no admin key.
    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/products",
            &create_only.token,
            None,
            Some(r#"{"sku":"WA-2","name":"Plain","price":{"minor_units":100,"currency":"USD"}}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Both keys: the stocked create succeeds with no admin key.
    let both = mint(
        &secret,
        None,
        Some(&["products:create", "inventory:adjust"]),
    );
    let resp = app
        .oneshot(request(
            "POST",
            "/api/v1/products",
            &both.token,
            None,
            Some(CREATE_WA1),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
}

/// Scoped `reference:write` creates/deletes tax and exchange rates
/// with no admin key; legacy tax create still needs the factor.
#[tokio::test]
async fn router_scoped_reference_write_tax_and_exchange_without_admin_key() {
    let (app, secret) = app();
    let scoped = mint(&secret, None, Some(&["reference:write"]));

    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/tax-rates",
            &scoped.token,
            None,
            Some(r#"{"name":"WA VAT","rate_bps":1000,"is_default":false,"is_inclusive":false}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED, "scoped tax create");

    let resp = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/v1/exchange-rates",
            &scoped.token,
            None,
            Some(r#"{"from_currency":"USD","to_currency":"IDR","rate_millionths":16000000}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED, "scoped exchange create");
    let rate_id = body_json(resp).await["id"]
        .as_str()
        .expect("created exchange rate carries an id")
        .to_string();

    let resp = app
        .clone()
        .oneshot(request(
            "DELETE",
            &format!("/api/v1/exchange-rates/{rate_id}"),
            &scoped.token,
            None,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::NO_CONTENT,
        "scoped exchange delete"
    );

    // Legacy without the admin key is still refused on the same door.
    let legacy = mint(&secret, None, None);
    let resp = app
        .oneshot(request(
            "POST",
            "/api/v1/tax-rates",
            &legacy.token,
            None,
            Some(r#"{"name":"Legacy VAT","rate_bps":500,"is_default":false,"is_inclusive":false}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(resp).await["error"], "invalid_admin_key");
}

/// Revocation lands on the next write: a scoped token that just
/// adjusted stock is refused after its jti is revoked, with no
/// cache window.
#[tokio::test]
async fn router_revoked_scoped_token_write_refused() {
    let (app, secret) = app();
    seed_wa1(&app, &secret).await;
    let scoped = mint(&secret, None, Some(&["inventory:adjust"]));

    let resp = app
        .clone()
        .oneshot(request(
            "PATCH",
            "/api/v1/products/WA-1/stock",
            &scoped.token,
            None,
            Some(r#"{"delta":1}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "scoped write before revoke");

    let revoke_body = format!(r#"{{"jti":"{}"}}"#, scoped.token_id);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/tokens/revoke")
                .header("x-admin-key", "operator-key")
                .header("Content-Type", "application/json")
                .body(Body::from(revoke_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "revoke door");

    let resp = app
        .oneshot(request(
            "PATCH",
            "/api/v1/products/WA-1/stock",
            &scoped.token,
            None,
            Some(r#"{"delta":1}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(resp).await["error"], "token_revoked");
}

// ── Call-site census ────────────────────────────────────────────────

/// One `helper(` call site, attributed to its enclosing function.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CallSite {
    file: String,
    function: String,
    helper: String,
}

/// Parse one route source file for call sites of the two handler
/// gates. Comment lines and the helpers' own definitions do not
/// count; attribution is the most recent `fn name(` at column 0,
/// which is how every route handler in this module is written.
fn call_sites_in(file: &str, source: &str) -> Vec<CallSite> {
    let mut sites = Vec::new();
    let mut current_fn = String::from("<top-level>");
    for line in source.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") || trimmed.starts_with('*') {
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            for prefix in ["pub async fn ", "pub fn ", "async fn ", "fn "] {
                if let Some(rest) = line.strip_prefix(prefix)
                    && let Some(name) = rest.split('(').next()
                {
                    current_fn = name.trim().to_string();
                }
            }
        }
        for helper in ["authorize_grantable_write", "require_admin_write"] {
            // Definitions (`pub fn require_admin_write(`) are not
            // call sites; imports carry no `(` after the name.
            let is_definition = trimmed.starts_with("pub fn ") || trimmed.starts_with("fn ");
            if !is_definition && line.contains(&format!("{helper}(")) {
                sites.push(CallSite {
                    file: file.to_string(),
                    function: current_fn.clone(),
                    helper: helper.to_string(),
                });
            }
        }
    }
    sites
}

fn route_sources() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/routes");
    let mut sources = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("routes dir must exist at test runtime") {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with(".rs") && !name.ends_with("_tests.rs") {
            let source = std::fs::read_to_string(&path).unwrap();
            sources.push((name, source));
        }
    }
    sources.sort();
    sources
}

/// The census: exactly the five routed grantable master-data
/// handlers authorise through `authorize_grantable_write`, and
/// `require_admin_write` survives at exactly one call site. A new
/// handler stacking the admin factor on a grantable route — or a
/// grantable handler losing its scope arm — changes this set and
/// fails here, with the allowed list and its reasons below.
#[test]
fn census_grantable_handlers_and_admin_factor_allowlist() {
    let sources = route_sources();
    assert!(
        sources.iter().any(|(name, _)| name == "products.rs"),
        "census must actually read the route sources, got {:?}",
        sources.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );

    let sites: BTreeSet<CallSite> = sources
        .iter()
        .flat_map(|(name, source)| call_sites_in(name, source))
        .collect();

    let grantable: BTreeSet<CallSite> = [
        ("products.rs", "create_product"),
        ("products.rs", "patch_stock"),
        ("tax_rates.rs", "create_tax_rate"),
        ("exchange_rates.rs", "create_rate"),
        ("exchange_rates.rs", "delete_rate"),
    ]
    .into_iter()
    .map(|(file, function)| CallSite {
        file: file.into(),
        function: function.into(),
        helper: "authorize_grantable_write".into(),
    })
    .collect();

    // Allowed `require_admin_write` call sites, with reasons:
    // - tax_rates.rs::update_tax_rate — NOT routed (the router
    //   registers only POST /api/v1/tax-rates), so it is not a
    //   grantable operation in WRITE_KEY_MAP; it keeps the operator
    //   factor until/unless a route + classification land together.
    // (users.rs::create_user is admin-only/never-grantable per
    // ADR-87 D7 and gates on `admin_key_authorised` directly; it is
    // pinned separately below rather than through this helper.)
    let admin_factor: BTreeSet<CallSite> = [CallSite {
        file: "tax_rates.rs".into(),
        function: "update_tax_rate".into(),
        helper: "require_admin_write".into(),
    }]
    .into_iter()
    .collect();

    let expected: BTreeSet<CallSite> = grantable.union(&admin_factor).cloned().collect();
    assert_eq!(
        sites, expected,
        "handler-gate call sites drifted: a grantable route must use \
         authorize_grantable_write (scope replaces the admin factor, \
         ADR-87 D6) and require_admin_write may only remain at the \
         reasoned allowlist above"
    );

    // Each grantable handler names its D7 key(s) at the call site,
    // so swapping a key in a handler cannot hide behind the gate.
    for (file, function, keys) in [
        (
            "products.rs",
            "create_product",
            &["products:create", "inventory:adjust"][..],
        ),
        ("products.rs", "patch_stock", &["inventory:adjust"][..]),
        ("tax_rates.rs", "create_tax_rate", &["reference:write"][..]),
        ("exchange_rates.rs", "create_rate", &["reference:write"][..]),
        ("exchange_rates.rs", "delete_rate", &["reference:write"][..]),
    ] {
        let source = &sources.iter().find(|(n, _)| n == file).unwrap().1;
        let segment = function_segment(source, function);
        for key in keys {
            assert!(
                segment.contains(&format!("\"{key}\"")),
                "{file}::{function} must name required key {key} at its call site"
            );
        }
    }

    // users create stays admin-only: direct surface-aware
    // admin-key gate (ADR-88 D5: never true on LAN), no
    // grantable-scope arm a scoped credential could satisfy.
    let users = &sources.iter().find(|(n, _)| n == "users.rs").unwrap().1;
    let segment = function_segment(users, "create_user");
    assert!(
        segment.contains("admin_key_authorised_on("),
        "create_user must keep its direct admin-key gate (ADR-87 D7: never grantable)"
    );
    assert!(
        !segment.contains("authorize_grantable_write("),
        "create_user must never gain a grantable-scope arm"
    );
}

/// Source text of one top-level function: from its `fn` line to the
/// next top-level `fn` (or end of file).
fn function_segment<'a>(source: &'a str, function: &str) -> &'a str {
    let mut start = None;
    let mut offset = 0;
    for line in source.lines() {
        let is_fn = ["pub async fn ", "pub fn ", "async fn ", "fn "]
            .iter()
            .any(|prefix| line.starts_with(prefix));
        if is_fn {
            if let Some(start) = start {
                return &source[start..offset];
            }
            let name = line
                .split("fn ")
                .nth(1)
                .and_then(|rest| rest.split('(').next())
                .unwrap_or_default()
                .trim();
            if name == function {
                start = Some(offset);
            }
        }
        offset += line.len() + 1;
    }
    let start = start.unwrap_or_else(|| panic!("function {function} not found in source"));
    &source[start..]
}

/// Parser self-pin: a synthetic new admin-factor handler IS seen by
/// the census parser, attributed to its function — so the exact-set
/// assertion above cannot pass by the parser going blind.
#[test]
fn census_parser_sees_a_new_admin_factor_handler() {
    let synthetic = "\
pub async fn shiny_new_handler() -> Response {
    if let Err(resp) = require_admin_write(&headers, &claims, None) {
        return resp;
    }
    // require_admin_write( in a comment does not count
    ok()
}
";
    let sites = call_sites_in("synthetic.rs", synthetic);
    assert_eq!(
        sites,
        vec![CallSite {
            file: "synthetic.rs".into(),
            function: "shiny_new_handler".into(),
            helper: "require_admin_write".into(),
        }]
    );
}
