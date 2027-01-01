use super::*;
use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use http_body_util::BodyExt;
use tower::ServiceExt;

// ── Admin key env semantics ───────────────────────────────────
fn configured_admin_key(raw: Result<String, std::env::VarError>) -> Option<String> {
    raw.ok().filter(|key| !key.is_empty())
}

#[test]
fn configured_admin_key_missing_is_none() {
    assert_eq!(
        configured_admin_key(Err(std::env::VarError::NotPresent)),
        None
    );
}

#[test]
fn configured_admin_key_empty_is_none() {
    assert_eq!(configured_admin_key(Ok(String::default())), None);
}

#[test]
fn configured_admin_key_non_empty_is_some() {
    assert_eq!(
        configured_admin_key(Ok("super-secret".to_string())),
        Some("super-secret".to_string())
    );
}

// ── OZ_WORKER_THREADS semantics ────────────────────────────────────

#[test]
fn worker_threads_unset_defaults_to_two() {
    assert_eq!(parse_worker_threads(Err(std::env::VarError::NotPresent)), 2);
}

#[test]
fn worker_threads_valid_value_is_used() {
    assert_eq!(parse_worker_threads(Ok("4".into())), 4);
    assert_eq!(parse_worker_threads(Ok("16".into())), 16);
}

#[test]
fn worker_threads_zero_maps_to_cpu_count() {
    // 0 = auto: logical CPU count (available_parallelism), never 0.
    let n = parse_worker_threads(Ok("0".into()));
    assert!(n >= 1, "0 must map to a real CPU count, got {n}");
}

#[test]
fn worker_threads_garbage_falls_back_to_two() {
    assert_eq!(parse_worker_threads(Ok("banana".into())), 2);
    assert_eq!(parse_worker_threads(Ok("-3".into())), 2);
}

#[test]
fn worker_threads_trims_whitespace() {
    assert_eq!(parse_worker_threads(Ok(" 8 ".into())), 8);
}

#[test]
fn worker_threads_absurd_value_is_capped_not_obeyed() {
    // A typo with extra zeros must not make the boot try to spawn a
    // million Tokio workers (thread-stack exhaustion before any log
    // line explains it). The intent -- "many" -- is honoured up to a
    // ceiling past any real deployment of this server, then clamped.
    assert_eq!(parse_worker_threads(Ok("256".into())), 256);
    assert_eq!(parse_worker_threads(Ok("257".into())), 256);
    assert_eq!(parse_worker_threads(Ok("1000000".into())), 256);
}

/// Helper: create a default config for tests.
fn test_config() -> config::CloudServerConfig {
    config::CloudServerConfig {
        db_path: ":memory:".into(),
        database_url: None,
        require_tls: false,
        db_pool_size: 20,
        apply_schema: true,
        port: 3099,
        admin_key: None,
        // ADR-83: this fixture boots without an admin key, which config
        // loading only permits with the waiver active. Every /health test
        // then sees a REAL booted shape rather than an impossible one.
        allow_open_mint: true,
        allow_rls_unenforced: false,
        // No at-rest master key in a fixture: the documented absence, which
        // is non-fatal. A test that needs another state sets the field.
        master_key_posture: config::MasterKeyPosture::Absent,
        enforce_plans: false,
        sync_min_app_version: None,
        production: false,
        log_format: config::LogFormat::Plain,
        redirect_only: false,
        sync_redirect_url: None,
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
        api_secret: None,
        redis_url: None,
        admin_email: "test-admin@kasir.mu".into(),
        smtp_host: None,
        smtp_port: 587,
        smtp_user: None,
        smtp_password: None,
        smtp_from: "no-reply@kasir.mu".into(),
    }
}

/// Helper: build an in-memory database with migrations applied.
fn fresh_db() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

/// Helper: create a test router backed by an in-memory database.
fn test_app() -> Router {
    test_app_with(test_config())
}

/// Helper: the same router over an explicit config, so a test can vary the
/// resolved security posture (ADR-83) without touching the environment.
fn test_app_with(config: config::CloudServerConfig) -> Router {
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    build_router(
        state,
        crate::rate_limit::RateLimiterState::new(),
        &config,
        None,
    )
}

// ── M4: /metrics requires the admin credential ─────────────────────

/// The admin credential the metrics-gate tests present.
const METRICS_ADMIN_KEY: &str = "metrics-test-admin-key";

/// A config that carries an admin key — the posture `/metrics` requires.
///
/// `test_config()` deliberately boots WITHOUT one (the open-mint waiver, so
/// `/health` reports a real waived posture). That is exactly the shape that
/// must NOT serve metrics, and one of the tests below pins it.
fn metrics_config() -> config::CloudServerConfig {
    let mut config = test_config();
    config.admin_key = Some(METRICS_ADMIN_KEY.to_string());
    config.allow_open_mint = false;
    config
}

/// `GET /metrics`, optionally presenting an admin key.
fn metrics_request(admin_key: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().uri("/metrics");
    if let Some(key) = admin_key {
        builder = builder.header("x-admin-key", key);
    }
    builder.body(Body::empty()).unwrap()
}

/// Create a test JWT token; ordinary cloud requests are scoped to `default`.
fn test_token(tenant_id: Option<&str>) -> String {
    kasirmu_api::auth::create_token("test", Some(24), tenant_id.or(Some("default")), None)
        .unwrap()
        .token
}

/// Add an Authorization header to a request builder.
fn with_auth(uri: &str, tenant_id: Option<&str>) -> Request<Body> {
    let token = test_token(tenant_id);
    Request::builder()
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap()
}

fn authed_post(uri: &str, body: &str, tenant_id: Option<&str>) -> Request<Body> {
    let token = test_token(tenant_id);
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn metrics_with_correct_admin_key_returns_prometheus_text() {
    let app = test_app_with(metrics_config());
    let resp = app
        .oneshot(metrics_request(Some(METRICS_ADMIN_KEY)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("sync_pushes_total"));
    assert!(text.contains("sync_push_duration_ms"));
    assert!(text.contains("sync_pull_duration_ms"));
    assert!(text.contains("sync_anchor_expired_total"));
}

/// M4: anyone who can reach the port must not be able to read metrics.
#[tokio::test]
async fn metrics_without_admin_key_is_refused() {
    let app = test_app_with(metrics_config());
    let resp = app.oneshot(metrics_request(None)).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::UNAUTHORIZED,
        "an unauthenticated /metrics scrape must be refused"
    );
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(
        body.is_empty(),
        "a refused /metrics must carry no body detail: {:?}",
        String::from_utf8_lossy(&body)
    );
}

/// M4: a wrong key is refused exactly like a missing one — no oracle.
#[tokio::test]
async fn metrics_with_wrong_admin_key_is_refused() {
    let app = test_app_with(metrics_config());
    let resp = app
        .oneshot(metrics_request(Some("not-the-admin-key")))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    assert!(body.is_empty(), "a wrong key must not even explain itself");
}

/// M4: the `OZ_ALLOW_OPEN_MINT` waiver is about the mint, not about
/// publishing metrics. With no admin key configured there is no credential to
/// match, so the endpoint fails closed — presenting any header cannot open it.
#[tokio::test]
async fn metrics_stays_closed_when_the_admin_key_is_waived() {
    // test_config(): admin_key None + allow_open_mint true (the waiver).
    let app = test_app();
    for presented in [None, Some("anything")] {
        let resp = app
            .clone()
            .oneshot(metrics_request(presented))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "a waived admin key must not publish metrics (presented: {presented:?})"
        );
    }
}

/// M4: `/health` stays public by design — unchanged, and still public when
/// an admin key IS configured (dashboard probes carry no credentials).
#[tokio::test]
async fn health_stays_public_when_the_admin_key_is_configured() {
    let app = test_app_with(metrics_config());
    for uri in ["/health", "/api/health"] {
        let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{uri} must stay public");
    }
}

/// M4: dropping the tenant label must not leak the tenant any other way —
/// neither as a label value nor as a labelled series, while the family keeps
/// its name and its one process-wide value.
#[tokio::test]
async fn metrics_body_carries_no_tenant_identifier() {
    // 4096 is the value the old series would have rendered as
    // `oz_image_bytes_used{tenant="<a real tenant id>"} 4096`.
    crate::metrics::set_image_bytes_gauge(4096);

    let app = test_app_with(metrics_config());
    let resp = app
        .oneshot(metrics_request(Some(METRICS_ADMIN_KEY)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&body);

    assert!(
        !text.contains("tenant=\""),
        "no metric label may name a tenant:\n{text}"
    );
    assert!(
        !text.contains("oz_image_bytes_used{"),
        "the image-bytes family must carry no label set:\n{text}"
    );
    assert!(
        text.contains("oz_image_bytes_used"),
        "the family NAME must stay stable for existing dashboards:\n{text}"
    );

    // Rendered directly (not through the 10s cache) so the value just set is
    // the value read back: one unlabelled, process-wide gauge.
    let direct = crate::metrics::render_metrics();
    assert!(
        direct.contains("\noz_image_bytes_used 4096"),
        "the aggregate must render as a single unlabelled value:\n{direct}"
    );
}

/// Smoke test for the observability counters added with the operations
/// runbook (docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md §11.5 item 9): drive a REAL 429 from
/// the token-mint rate limiter and a REAL 5xx from an unconfigured
/// webhook secret, then assert the /metrics endpoint renders both
/// counters at their expected values.
#[tokio::test]
async fn metrics_render_rate_limit_and_webhook_counters() {
    let app = test_app_with(metrics_config());

    // ── 429: exhaust the token-mint limiter (30/min/IP) ──────
    // The limiter runs BEFORE auth, so no credentials are needed; all
    // requests share the "unknown" IP bucket (no proxy headers).
    let mut last_status = StatusCode::OK;
    for _ in 0..31 {
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/tokens")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"label":"smoke","expiry_hours":1}"#))
            .unwrap();
        last_status = app.clone().oneshot(req).await.unwrap().status();
    }
    assert_eq!(
        last_status,
        StatusCode::TOO_MANY_REQUESTS,
        "the 31st token mint must be rate-limited"
    );

    // ── 5xx: webhook with no STRIPE_WEBHOOK_SECRET configured ──
    // The handler returns 500 before signature verification when the
    // secret is missing; the response-status middleware counts it.
    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("stripe-signature", "t=1,v1=irrelevant")
        .header("Content-Type", "application/json")
        .body(Body::from(
            r#"{"id":"evt_smoke","type":"payment_intent.succeeded","data":{"object":{}}}"#,
        ))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "webhook without a configured secret must 500"
    );

    // ── Both counters render on /metrics at the expected values ──
    let resp = app
        .oneshot(metrics_request(Some(METRICS_ADMIN_KEY)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&body);
    // The counters are process-global, so other tests may have
    // incremented them too; asserting the rendered label lines (the
    // status-code asserts above already prove the events occurred) is
    // the robust smoke check.
    assert!(
        text.contains("rate_limit_429_total{limiter=\"token\"}"),
        "expected the token 429 counter, got:\n{text}"
    );
    assert!(
        text.contains("webhook_5xx_total"),
        "expected the webhook 5xx counter, got:\n{text}"
    );
}

#[tokio::test]
async fn health_returns_ok() {
    let app = test_app();
    // kasirmu-api health endpoint
    let req = Request::builder()
        .uri("/api/v1/health")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn cloud_health_api_alias_returns_ok() {
    let app = test_app();
    let req = Request::builder()
        .uri("/api/health")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "ok");
    assert!(json["db_connected"].as_bool().unwrap());
}

#[tokio::test]
async fn cloud_health_returns_ok_with_db_ping() {
    let app = test_app();
    let req = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "ok");
    assert!(json["version"].is_string());
    assert_eq!(json["db"], "sqlite");
    assert!(json["uptime_seconds"].as_u64().is_some());
    assert!(json["db_connected"].as_bool() == Some(true));
    assert!(json["db_latency_us"].as_u64().unwrap() > 0);
    assert_eq!(json["sync_queue_depth"], 0);
    assert!(json["last_sync_at"].is_null());
}

/// The derivation-selection field: present, a plain bool, and equal to what
/// the crypto crate itself says this process chose. The third assertion is
/// what keeps the payload honest - the endpoint may not report an answer the
/// derivation does not actually live by.
#[tokio::test]
async fn cloud_health_reports_the_portable_derivation_selection() {
    let app = test_app();
    let req = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    let field = &json["portable_derivation_uses_master_key"];
    assert!(field.is_boolean(), "must be a plain bool, got {field}");
    assert_eq!(
        field.as_bool().unwrap(),
        kasirmu_core::crypto::master_key_derivation_active(),
        "the payload must carry the derivation own answer"
    );
    // Nothing key-shaped may ride along with it.
    let obj = json.as_object().unwrap();
    let leaking: Vec<&String> = obj
        .keys()
        .filter(|k| {
            let k = k.to_lowercase();
            k.contains("master_key_value") || k.contains("key_hash") || k.contains("key_len")
        })
        .collect();
    assert!(
        leaking.is_empty(),
        "health payload exposed key material: {leaking:?}"
    );
}

/// Measured, not assumed: the OpenAPI drift walk in `openapi_tests.rs`
/// compares documented fields against the serde wire shape for
/// `PushOutcome`/`PushResponse` ONLY - it never reaches `HealthResponse`, so
/// a field could be live-but-undocumented (or documented-but-gone) without
/// anything going red. This closes that gap for this one payload.
#[tokio::test]
async fn health_payload_matches_its_published_schema() {
    let app = test_app();
    let req = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    let emitted: std::collections::BTreeSet<String> =
        json.as_object().unwrap().keys().cloned().collect();
    let spec = openapi::openapi_spec();
    let props = spec["components"]["schemas"]["HealthResponse"]["properties"]
        .as_object()
        .expect("HealthResponse properties must be documented");
    let documented: std::collections::BTreeSet<String> = props.keys().cloned().collect();

    assert_eq!(
        documented, emitted,
        "the published HealthResponse schema and the real payload have drifted apart"
    );
}

/// GET /health against a given router, parsed. Used by the posture tests.
async fn health_json(app: Router) -> serde_json::Value {
    let req = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

/// ADR-83: /health reports the posture EXPLICITLY — the two waiver flags and
/// an overall `posture_ok` — so an operator can verify a deployment change
/// after setting the variable. Additive only: the schema walk above still
/// pins every pre-existing key, so this cannot have renamed one.
#[tokio::test]
async fn cloud_health_reports_the_security_posture_and_its_waivers() {
    // Full posture: an admin key, no waiver.
    let mut full = test_config();
    full.admin_key = Some("test-admin-key".into());
    full.allow_open_mint = false;
    let json = health_json(test_app_with(full)).await;
    assert!(json["posture_ok"].as_bool() == Some(true));
    assert!(json["open_mint_waived"].as_bool() == Some(false));
    assert!(json["rls_unenforced_waived"].as_bool() == Some(false));

    // Both waivers active (test_config boots without an admin key, so the
    // open-mint waiver is the realistic dev shape).
    let mut waived = test_config();
    waived.allow_rls_unenforced = true;
    let json = health_json(test_app_with(waived)).await;
    assert!(json["posture_ok"].as_bool() == Some(false));
    assert!(json["open_mint_waived"].as_bool() == Some(true));
    assert!(json["rls_unenforced_waived"].as_bool() == Some(true));
    // The database verdict is a separate question and stays independent.
    assert_eq!(json["rls_posture"], "not_applicable");
}

/// ADR-83 / H1 follow-up: `/health` must DISTINGUISH a malformed master key
/// from an absent one. `portable_derivation_uses_master_key` cannot — it is
/// `false` for both — which is exactly the half-visibility H1 left behind, so
/// the payload carries the boot-resolved `master_key_posture` alongside it.
///
/// Config loading now refuses a malformed key, so no booted process can reach
/// that state through `from_env`. The posture is therefore built directly, the
/// same way the waiver tests below vary the config: this pins the REPORTING
/// contract that the boot gate and this endpoint share.
#[tokio::test]
async fn cloud_health_distinguishes_a_malformed_master_key_from_an_absent_one() {
    // Absent: the documented dev default, and still the full posture.
    let mut absent = test_config();
    absent.admin_key = Some("test-admin-key".into());
    absent.allow_open_mint = false;
    absent.master_key_posture = config::MasterKeyPosture::Absent;
    let json = health_json(test_app_with(absent)).await;
    assert_eq!(json["master_key_posture"], "absent");
    assert!(json["posture_ok"].as_bool() == Some(true));

    // Malformed: present but unusable. Never the full posture.
    let mut malformed = test_config();
    malformed.admin_key = Some("test-admin-key".into());
    malformed.allow_open_mint = false;
    malformed.master_key_posture = config::MasterKeyPosture::Malformed;
    let json = health_json(test_app_with(malformed)).await;
    assert_eq!(
        json["master_key_posture"], "malformed",
        "the two states must not read the same"
    );
    assert!(
        json["posture_ok"].as_bool() == Some(false),
        "a malformed master key is a posture failure"
    );

    // And every waiver is off in both: the difference above is the master key
    // alone, not a second weakened control.
    assert!(json["open_mint_waived"].as_bool() == Some(false));
    assert!(json["rls_unenforced_waived"].as_bool() == Some(false));
}

#[tokio::test]
async fn cloud_health_reports_queue_depth() {
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let app = build_router(
        state.clone(),
        crate::rate_limit::RateLimiterState::new(),
        &test_config(),
        None,
    );

    // Seed some pending queue items
    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, synced_at, tenant_id) VALUES
             ('h-1', 'act', '{}', 'pending', '2026-06-01T00:00:00Z', NULL, 't1'),
             ('h-2', 'act', '{}', 'pending', '2026-06-02T00:00:00Z', NULL, 't1'),
             ('h-3', 'act', '{}', 'synced', '2026-06-03T00:00:00Z', '2026-06-03T12:00:00Z', 't1')"
        )
        .unwrap();
    }

    let req = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["sync_queue_depth"], 2);
    assert!(!json["last_sync_at"].is_null());
}

/// An unreadable queue depth must not borrow the answer of an IDLE queue.
///
/// **0 is the value an operator is watching for a stalled sync.** They look at
/// `/health`, see `sync_queue_depth: 0`, and conclude the queue is draining. The
/// SQLite arm read the depth with `.unwrap_or(0)`, so a dropped `offline_queue`
/// table, a corrupt page or a locked database produced exactly that value: the
/// health signal for "sync has stopped" is identical to the health signal for
/// "sync has nothing to do". `rls_posture` already models this third state as
/// `"unknown"`; the depth now uses `-1` for the same reason.
#[tokio::test]
async fn an_unreadable_queue_depth_reports_unknown_not_zero() {
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let app = build_router(
        state.clone(),
        crate::rate_limit::RateLimiterState::new(),
        &test_config(),
        None,
    );

    // An idle but healthy queue really does report 0. That is the value the
    // broken read must NOT be allowed to reuse.
    let req = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        json["sync_queue_depth"], 0,
        "precondition: a readable queue with no pending items really is 0"
    );

    // Now make the depth unreadable. A SECOND state is built rather than cloning
    // the first, because `health_depth_cache` lives in the state and the probe
    // above legitimately cached 0 for 10s. Cloning would serve that cached 0 and
    // the case would pass without ever reaching the query.
    let broken = CloudServerState {
        db: state.db.clone(),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    {
        let conn = broken.db.lock().await;
        conn.execute("DROP TABLE offline_queue", [])
            .expect("drop offline_queue");
    }
    let app2 = build_router(
        broken,
        crate::rate_limit::RateLimiterState::new(),
        &test_config(),
        None,
    );
    let req2 = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let resp2 = app2.oneshot(req2).await.unwrap();
    let body2 = resp2.into_body().collect().await.unwrap().to_bytes();
    let json2: serde_json::Value = serde_json::from_slice(&body2).unwrap();
    assert_eq!(
        json2["sync_queue_depth"], -1,
        "a depth that could not be read must report unknown. Reporting 0 here
        tells an operator watching a stalled sync that the queue is simply empty"
    );
}

#[tokio::test]
async fn cloud_health_reports_last_sync_at() {
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let app = build_router(
        state.clone(),
        crate::rate_limit::RateLimiterState::new(),
        &test_config(),
        None,
    );

    // Seed some items with various synced_at times
    {
        let conn = state.db.lock().await;
        conn.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, synced_at, tenant_id) VALUES
             ('h-a', 'act', '{}', 'synced', '2026-06-01T00:00:00Z', '2026-06-02T12:00:00Z', 't1'),
             ('h-b', 'act', '{}', 'synced', '2026-06-03T00:00:00Z', '2026-06-04T08:30:00Z', 't1')"
        )
        .unwrap();
    }

    let req = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["last_sync_at"], "2026-06-04T08:30:00Z");
}

// ── Console smoke test (tokio-console) ───────────────────────────

#[cfg(all(feature = "console", tokio_unstable))]
#[tokio::test]
async fn console_subscriber_inits_without_panic() {
    // This test verifies that the console subscriber can be
    // initialised without panicking. In CI it's a no-op since the
    // `console` feature is not enabled; run locally with:
    //   RUSTFLAGS="--cfg tokio_unstable" cargo test --features console -p kasirmu-cloud
    console_subscriber::init();
    // If we get here, init succeeded (no double-init panic).
    tracing::info!("tokio-console smoke test passed");
}

#[tokio::test]
async fn sync_status_returns_ok_with_auth() {
    let app = test_app();
    let req = with_auth("/api/sync/status", None);
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn token_mint_is_rate_limited_per_ip() {
    let app = test_app();
    let mint = |ip: &str| {
        Request::builder()
            .method("POST")
            .uri("/api/v1/tokens")
            .header("content-type", "application/json")
            .header("x-forwarded-for", ip)
            .body(Body::from(r#"{"label":"rate-limit-test"}"#))
            .unwrap()
    };

    // Open dev mint (no admin key): 30 mints allowed per IP.
    for i in 0..30 {
        let resp = app.clone().oneshot(mint("203.0.113.10")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "mint {i} should succeed");
    }
    // The 31st mint from the same IP is throttled.
    let resp = app.clone().oneshot(mint("203.0.113.10")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    // A different IP still has its own bucket.
    let resp = app.oneshot(mint("203.0.113.11")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn sync_push_and_pull_roundtrip() {
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let rate_limiter = crate::rate_limit::RateLimiterState::new();
    let app = build_router(state.clone(), rate_limiter, &test_config(), None);

    // Seed an item directly with tenant_id
    {
        let conn = state.db.lock().await;
        conn.execute(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) 
             VALUES (?1, ?2, ?3, 'pending', datetime('now'), 'default')",
            rusqlite::params!["test-id", "complete_sale", r#"{"total":100}"#],
        )
        .unwrap();
    }

    // Pull should return the seeded item (for default tenant)
    let req = authed_post("/api/sync/pull", r#"{"since": null}"#, None);
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let items = json["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], "test-id");
    assert_eq!(items[0]["action"], "complete_sale");
}

#[tokio::test]
async fn cors_allowed_origin_echoed() {
    let app = test_app();
    let req = Request::builder()
        .uri("/api/sync/status")
        .header(
            "Authorization",
            format!("Bearer {}", test_token(Some("default"))),
        )
        .header("Origin", "tauri://localhost")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let allow_origin = resp
        .headers()
        .get("access-control-allow-origin")
        .map(|v| v.to_str().unwrap());
    assert_eq!(allow_origin, Some("tauri://localhost"));
}

#[tokio::test]
async fn cors_disallowed_origin_gets_no_header() {
    let app = test_app();
    let req = Request::builder()
        .uri("/api/sync/status")
        .header(
            "Authorization",
            format!("Bearer {}", test_token(Some("default"))),
        )
        .header("Origin", "http://evil.example")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert!(
        resp.headers().get("access-control-allow-origin").is_none(),
        "disallowed origin must not receive CORS headers"
    );
}

/// The combined cloud router must reject a cryptographically valid JWT that has
/// no tenant claim on every sync route. `sync_api_tests` covers the sync router
/// in isolation; this pins the wiring `build_router` actually serves, so a
/// future layer reshuffle cannot silently skip the tenant guard.
#[tokio::test]
async fn sync_routes_reject_tenantless_tokens_through_the_cloud_router() {
    let app = test_app();
    let token = kasirmu_api::auth::create_token("test", Some(24), None, None)
        .unwrap()
        .token;
    let routes = [
        (
            Method::POST,
            "/api/sync/push",
            "[]",
            "tenant_claim_required",
        ),
        (
            Method::POST,
            "/api/sync/pull",
            r#"{"since":null}"#,
            "tenant_claim_required",
        ),
        (Method::GET, "/api/sync/status", "", "tenant_claim_required"),
        (
            Method::GET,
            "/api/sync/snapshot",
            "",
            "tenant_claim_required",
        ),
        (
            Method::GET,
            "/api/sync/conflicts",
            "",
            "tenant_claim_required",
        ),
        (
            Method::POST,
            "/api/sync/conflicts/conflict-a/resolve",
            r#"{"resolution":"keep_local"}"#,
            "tenant_claim_required",
        ),
    ];

    for (method, uri, body, code) in routes {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "{uri} must reject a tenantless JWT through the combined router"
        );
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], code, "{uri}");
    }
}

/// The payment router is merged into the combined cloud router and must apply
/// the same tenant guard as the sync routes, so a layer reshuffle or a dropped
/// `.layer(...)` fails here rather than in production.
#[tokio::test]
async fn payment_routes_reject_tenantless_tokens_through_the_cloud_router() {
    let app = test_app();
    let token = kasirmu_api::auth::create_token("test", Some(24), None, None)
        .unwrap()
        .token;
    let routes = [
        (
            Method::POST,
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-1","amount_minor":1}"#,
        ),
        (Method::GET, "/api/payment/midtrans/order-1/status", ""),
    ];

    for (method, uri, body) in routes {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "{uri} must reject a tenantless JWT through the combined router"
        );
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], "tenant_claim_required", "{uri}");
    }
}

#[tokio::test]
async fn unknown_route_returns_401_or_404() {
    let app = test_app();
    let req = Request::builder()
        .uri("/api/unknown")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    // Auth middleware on sync router catches unknown routes before
    // the 404 handler; both 401 and 404 are acceptable.
    assert!(
        resp.status() == StatusCode::UNAUTHORIZED || resp.status() == StatusCode::NOT_FOUND,
        "expected 401 or 404, got: {}",
        resp.status()
    );
}

// ── Multi-tenant isolation integration tests ─────────────────────

#[tokio::test]
async fn multi_tenant_tenant_a_push_invisible_to_tenant_b() {
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let rate_limiter = crate::rate_limit::RateLimiterState::new();
    let app = build_router(state.clone(), rate_limiter, &test_config(), None);

    // Tenant A pushes two items (real UUID ids — push_handler rejects
    // non-UUID ids; see round 121)
    let a_id_1 = uuid::Uuid::now_v7().to_string();
    let a_id_2 = uuid::Uuid::now_v7().to_string();
    let push_body = format!(
        r#"[
            {{"id":"{a_id_1}","action":"sale.create","payload":"{{\"total\":100}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-06-01T00:00:00Z","synced_at":null}},
            {{"id":"{a_id_2}","action":"sale.void","payload":"{{\"reason\":\"test\"}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-06-02T00:00:00Z","synced_at":null}}
        ]"#
    );
    let push_req = authed_post("/api/sync/push", &push_body, Some("tenant-a"));
    let push_resp = app.clone().oneshot(push_req).await.unwrap();
    assert_eq!(push_resp.status(), StatusCode::OK);

    // Tenant B pulls — should see ZERO items (isolation)
    let pull_req = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("tenant-b"));
    let pull_resp = app.clone().oneshot(pull_req).await.unwrap();
    assert_eq!(pull_resp.status(), StatusCode::OK);
    let body = pull_resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        json["items"].as_array().unwrap().len(),
        0,
        "Tenant B should see zero items from Tenant A's push"
    );

    // Tenant A pulls — should see its 2 items
    let pull_a = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("tenant-a"));
    let resp_a = app.clone().oneshot(pull_a).await.unwrap();
    let body_a = resp_a.into_body().collect().await.unwrap().to_bytes();
    let json_a: serde_json::Value = serde_json::from_slice(&body_a).unwrap();
    assert_eq!(json_a["items"].as_array().unwrap().len(), 2);
    assert_eq!(json_a["items"][0]["id"], a_id_1);
    assert_eq!(json_a["items"][1]["id"], a_id_2);
}

#[tokio::test]
async fn multi_tenant_bidirectional_isolation() {
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let rate_limiter = crate::rate_limit::RateLimiterState::new();
    let app = build_router(state.clone(), rate_limiter, &test_config(), None);

    // Tenant A pushes one item (real UUID id)
    let id_a = uuid::Uuid::now_v7().to_string();
    let push_a = authed_post(
        "/api/sync/push",
        &format!(
            r#"[{{"id":"{id_a}","action":"act","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-06-01T00:00:00Z","synced_at":null}}]"#
        ),
        Some("tenant-a"),
    );
    let r = app.clone().oneshot(push_a).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);

    // Tenant B pushes one item (real UUID id)
    let id_b = uuid::Uuid::now_v7().to_string();
    let push_b = authed_post(
        "/api/sync/push",
        &format!(
            r#"[{{"id":"{id_b}","action":"act","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-06-01T00:00:00Z","synced_at":null}}]"#
        ),
        Some("tenant-b"),
    );
    let r = app.clone().oneshot(push_b).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);

    // Tenant A should see ONLY its own item
    let pull_a = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("tenant-a"));
    let r_a = app.clone().oneshot(pull_a).await.unwrap();
    let b_a = r_a.into_body().collect().await.unwrap().to_bytes();
    let j_a: serde_json::Value = serde_json::from_slice(&b_a).unwrap();
    let items_a = j_a["items"].as_array().unwrap();
    assert_eq!(items_a.len(), 1, "Tenant A sees only its own items");
    assert_eq!(items_a[0]["id"], id_a);

    // Tenant B should see ONLY its own item
    let pull_b = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("tenant-b"));
    let r_b = app.oneshot(pull_b).await.unwrap();
    let b_b = r_b.into_body().collect().await.unwrap().to_bytes();
    let j_b: serde_json::Value = serde_json::from_slice(&b_b).unwrap();
    let items_b = j_b["items"].as_array().unwrap();
    assert_eq!(items_b.len(), 1, "Tenant B sees only its own items");
    assert_eq!(items_b[0]["id"], id_b);
}

#[tokio::test]
async fn multi_tenant_status_scoped_per_tenant() {
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let rate_limiter = crate::rate_limit::RateLimiterState::new();
    let app = build_router(state.clone(), rate_limiter, &test_config(), None);

    // Tenant A pushes 3 items (real UUID ids)
    let a_ids: Vec<String> = (0..3).map(|_| uuid::Uuid::now_v7().to_string()).collect();
    let push_a_body = format!(
        r#"[
            {{"id":"{0}","action":"act","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-06-01T00:00:00Z","synced_at":null}},
            {{"id":"{1}","action":"act","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-06-01T00:00:00Z","synced_at":null}},
            {{"id":"{2}","action":"act","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-06-01T00:00:00Z","synced_at":null}}
        ]"#,
        a_ids[0], a_ids[1], a_ids[2]
    );
    let push_a = authed_post("/api/sync/push", &push_a_body, Some("tenant-a"));
    let r = app.clone().oneshot(push_a).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);

    // Tenant B pushes 1 item (real UUID id)
    let b_id = uuid::Uuid::now_v7().to_string();
    let push_b = authed_post(
        "/api/sync/push",
        &format!(
            r#"[{{"id":"{b_id}","action":"act","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-06-01T00:00:00Z","synced_at":null}}]"#
        ),
        Some("tenant-b"),
    );
    let r = app.clone().oneshot(push_b).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);

    // Tenant A status: 3 pending
    let s_a = with_auth("/api/sync/status", Some("tenant-a"));
    let r_a = app.clone().oneshot(s_a).await.unwrap();
    let b_a = r_a.into_body().collect().await.unwrap().to_bytes();
    let j_a: serde_json::Value = serde_json::from_slice(&b_a).unwrap();
    assert_eq!(j_a["pending_count"], 3);

    // Tenant B status: 1 pending
    let s_b = with_auth("/api/sync/status", Some("tenant-b"));
    let r_b = app.oneshot(s_b).await.unwrap();
    let b_b = r_b.into_body().collect().await.unwrap().to_bytes();
    let j_b: serde_json::Value = serde_json::from_slice(&b_b).unwrap();
    assert_eq!(j_b["pending_count"], 1);
}

#[tokio::test]
async fn multi_tenant_default_tenant_isolation() {
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let rate_limiter = crate::rate_limit::RateLimiterState::new();
    let app = build_router(state.clone(), rate_limiter, &test_config(), None);

    // Push items as default tenant (real UUID id)
    let def_id = uuid::Uuid::now_v7().to_string();
    let push_d = authed_post(
        "/api/sync/push",
        &format!(
            r#"[{{"id":"{def_id}","action":"act","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-06-01T00:00:00Z","synced_at":null}}]"#
        ),
        None,
    );
    let r = app.clone().oneshot(push_d).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);

    // Explicit tenant-c should NOT see default tenant's items
    let pull_c = authed_post("/api/sync/pull", r#"{"since":null}"#, Some("tenant-c"));
    let r_c = app.clone().oneshot(pull_c).await.unwrap();
    let b_c = r_c.into_body().collect().await.unwrap().to_bytes();
    let j_c: serde_json::Value = serde_json::from_slice(&b_c).unwrap();
    assert_eq!(
        j_c["items"].as_array().unwrap().len(),
        0,
        "tenant-c should not see default tenant items"
    );

    // Default tenant should see its own item
    let pull_d = authed_post("/api/sync/pull", r#"{"since":null}"#, None);
    let r_d = app.oneshot(pull_d).await.unwrap();
    let b_d = r_d.into_body().collect().await.unwrap().to_bytes();
    let j_d: serde_json::Value = serde_json::from_slice(&b_d).unwrap();
    assert_eq!(j_d["items"].as_array().unwrap().len(), 1);
    assert_eq!(j_d["items"][0]["id"], def_id);
}

/// The Stripe price id the lifecycle fixture allowlists and its event carries.
const LIFECYCLE_PRO_PRICE: &str = "price_lifecycle_pro";

/// Full lifecycle: free tenant push → rejected → Stripe webhook
/// upgrades plan → same push now accepted.
#[tokio::test]
async fn lifecycle_free_tenant_upgraded_via_webhook_can_sync() {
    let secret = "whsec_lifecycle_test";
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: Some(secret.to_string()),
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        // A Pro grant is bound to an allowlisted paid price (4b3db6681), so the
        // fixture names the price its subscription event carries; leaving this
        // empty is fail-closed and the webhook would answer "unchanged".
        stripe_pro_price_ids: vec![LIFECYCLE_PRO_PRICE.to_string()],
    };
    let mut config = test_config();
    config.enforce_plans = true;
    config.stripe_webhook_secret = Some(secret.to_string());
    config.stripe_pro_price_ids = vec![LIFECYCLE_PRO_PRICE.to_string()];
    let rate_limiter = crate::rate_limit::RateLimiterState::new();
    // O-H09: the plan gate caches a tenant's plan for PLAN_CACHE_TTL. This test
    // upgrades the tenant AFTER the router is built and then expects the very
    // next push to be admitted, so it runs with a zero-TTL cache: the gate must
    // still read the plan through the cache (that is the wiring under test),
    // but never serve a stale "free" to a tenant the webhook just upgraded.
    // The production TTL is asserted in `plan_cache_tests.rs`.
    let plan_cache = std::sync::Arc::new(crate::sync_store::PlanCache::new(
        std::time::Duration::ZERO,
        crate::sync_store::MAX_CACHED_TENANTS,
    ));
    let app =
        build_router_with_plan_cache(state.clone(), rate_limiter, &config, None, Some(plan_cache));

    let tenant = "lifecycle-tenant";
    let sale_id = uuid::Uuid::now_v7().to_string();
    let body = format!(
        r#"[{{"id":"{sale_id}","action":"complete_sale","payload":"{{}}","status":"pending","retry_count":0,"last_error":null,"created_at":"2026-01-01T00:00:00Z","synced_at":null}}]"#
    );

    // Step 1: Push as free tenant → rejected
    let req = authed_post("/api/sync/push", &body, Some(tenant));
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::FORBIDDEN,
        "free tenant must be rejected when plan enforcement is on"
    );
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["error"], "plan_required");

    // Step 2: Fire Stripe webhook to upgrade tenant to pro
    let webhook_payload = serde_json::json!({
        "id": "evt_lifecycle_test",
        "type": "customer.subscription.created",
        // Stripe stamps every real event, and subscription events must
        // carry a plausible creation stamp: it is the lifecycle ordering
        // key, and an unstamped event is refused rather than applied
        // out of order.
        "created": chrono::Utc::now().timestamp(),
        "data": { "object": {
            "id": "sub_lifecycle",
            "customer": "cus_lifecycle",
            "status": "active",
            "items": { "data": [ { "price": { "id": LIFECYCLE_PRO_PRICE } } ] },
            "metadata": { "tenant_id": tenant },
        }},
    });
    let webhook_bytes = serde_json::to_vec(&webhook_payload).unwrap();
    let sig = lifecycle_stripe_signature(&webhook_bytes, secret);

    let webhook_req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .header("Stripe-Signature", &sig)
        .body(Body::from(webhook_bytes))
        .unwrap();
    let webhook_resp = app.clone().oneshot(webhook_req).await.unwrap();
    assert_eq!(
        webhook_resp.status(),
        StatusCode::OK,
        "webhook must upgrade tenant successfully"
    );
    let wb = webhook_resp.into_body().collect().await.unwrap().to_bytes();
    let wj: serde_json::Value = serde_json::from_slice(&wb).unwrap();
    assert_eq!(wj["plan"], "pro", "tenant must be upgraded to pro");

    // Step 3: Push same sale again → now accepted
    let req2 = authed_post("/api/sync/push", &body, Some(tenant));
    let resp2 = app.oneshot(req2).await.unwrap();
    assert_eq!(
        resp2.status(),
        StatusCode::OK,
        "upgraded tenant must be able to sync"
    );
    let b2 = resp2.into_body().collect().await.unwrap().to_bytes();
    let j2: serde_json::Value = serde_json::from_slice(&b2).unwrap();
    let results = j2["results"]
        .as_array()
        .expect("push response must have results array");
    assert_eq!(results.len(), 1, "one push item → one outcome");
    assert_eq!(
        results[0]["outcome"], "accepted",
        "the sale must be accepted after plan upgrade"
    );
}

/// HMAC-SHA256 Stripe signature helper for the lifecycle test.
///
/// Uses the CURRENT unix timestamp: the verifier enforces a ±5 minute
/// freshness window (CS-2 fix), so a fixed historical timestamp would be
/// rejected as stale.
fn lifecycle_stripe_signature(payload: &[u8], secret: &str) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .to_string();
    let mut signed_bytes = Vec::with_capacity(timestamp.len() + 1 + payload.len());
    signed_bytes.extend_from_slice(timestamp.as_bytes());
    signed_bytes.push(b'.');
    signed_bytes.extend_from_slice(payload);
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(&signed_bytes);
    let expected = hex::encode(mac.finalize().into_bytes());
    format!("t={timestamp},v1={expected}")
}

/// Health must fail fast under pool saturation (Bug 3). The Docker
/// healthcheck has its own --timeout=5s; if the health handler waited
/// the full 5s builder wait_timeout while the pool is exhausted, the
/// container would be marked unhealthy and restarted during a burst.
/// The health path bounds its wait to 2s and returns a degraded
/// (db_connected: false) response instead.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_health_fails_fast_when_pool_exhausted() {
    const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 1, false).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG health-under-saturation integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: Some(pool.clone()),
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let app = build_router(
        state,
        crate::rate_limit::RateLimiterState::new(),
        &test_config(),
        None,
    );

    // Exhaust the max_size(1) pool.
    let _held = pool.get().await.expect("first get should succeed");

    // The health request must complete within ~2s (not the 5s builder
    // wait_timeout) with a degraded response.
    let start = std::time::Instant::now();
    let req = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    let resp = tokio::time::timeout(std::time::Duration::from_secs(4), app.oneshot(req))
        .await
        .expect("health must complete within 4s — it should fail fast, not wait the full 5s pool timeout")
        .expect("tower oneshot error is infallible");
    let elapsed = start.elapsed();

    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "health always returns 200 with a degraded payload"
    );
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        json["db_connected"].as_bool(),
        Some(false),
        "exhausted pool must be reported as db_connected: false"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(3),
        "health must fail fast (~2s), took {elapsed:?}"
    );
}

/// The health endpoint's `SELECT MAX(synced_at) FROM offline_queue`
/// runs on every Docker healthcheck (every 15s). Without an index on
/// synced_at it is a full table scan over the 90-day retention queue —
/// constant O(n) cost on the free-tier CPU budget, exactly the class of
/// waste the SOTA pass eliminated elsewhere. The index must exist in
/// PG_INIT so the query is an index scan.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_health_last_sync_query_is_indexed() {
    const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG health-index integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    // The index must exist in the applied PG_INIT schema.
    let client = pool.get().await.unwrap();
    let index: Option<String> = client
        .query_opt(
            "SELECT indexname FROM pg_indexes
             WHERE tablename = 'offline_queue' AND indexname = 'idx_offline_queue_synced_at'",
            &[],
        )
        .await
        .unwrap()
        .map(|r| r.get(0));
    assert!(
        index.is_some(),
        "idx_offline_queue_synced_at must exist — the health MAX(synced_at) query \
         (every 15s) full-scans without it"
    );

    // Prove the plan uses the index, not a Seq Scan, on a non-trivial
    // table. Unique ids per run (uuid prefix) so re-runs never collide
    // with leftover rows; clean leftovers first.
    let seed_tenant = format!("health-index-seed-{}", uuid::Uuid::now_v7());
    client
        .execute(
            "DELETE FROM offline_queue WHERE tenant_id LIKE 'health-index-seed-%'",
            &[],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
             SELECT 'seed-' || g || '-' || $1, 'act', '{}', 'synced',
                    '2026-01-01T00:00:00Z', $2
             FROM generate_series(1, 2000) g",
            &[&uuid::Uuid::now_v7().simple().to_string(), &seed_tenant],
        )
        .await
        .unwrap();
    // EXPLAIN returns one row PER PLAN LINE; join them all.
    let rows = client
        .query(
            "EXPLAIN SELECT MAX(synced_at) FROM offline_queue WHERE synced_at IS NOT NULL",
            &[],
        )
        .await
        .unwrap();
    let plan: String = rows
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        !plan.contains("Seq Scan"),
        "health MAX(synced_at) must use the index, got plan: {plan}"
    );
    assert!(
        plan.contains("Index Scan")
            || plan.contains("Index Only Scan")
            || plan.contains("Bitmap Index"),
        "health MAX(synced_at) must use an index scan, got plan: {plan}"
    );

    client
        .execute(
            "DELETE FROM offline_queue WHERE tenant_id = $1",
            &[&seed_tenant],
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn request_id_middleware_generates_id_when_missing() {
    let app = test_app();
    let req = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let req_id = resp
        .headers()
        .get("x-request-id")
        .expect("response must include x-request-id header")
        .to_str()
        .unwrap();
    assert_ne!(req_id, "");
}

#[tokio::test]
async fn request_id_middleware_preserves_incoming_id() {
    let app = test_app();
    let custom_id = "custom-client-req-12345";
    let req = Request::builder()
        .uri("/health")
        .header("x-request-id", custom_id)
        .body(Body::empty())
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let req_id = resp
        .headers()
        .get("x-request-id")
        .expect("response must include x-request-id header")
        .to_str()
        .unwrap();
    assert_eq!(req_id, custom_id);
}

#[tokio::test]
async fn request_id_middleware_replaces_an_empty_incoming_id() {
    // An empty correlation id is no id: propagating it would stamp every
    // log line and downstream call for this request with a blank key
    // that collides with every other blank-keyed request.
    let app = test_app();
    let req = Request::builder()
        .uri("/health")
        .header("x-request-id", "")
        .body(Body::empty())
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let req_id = resp
        .headers()
        .get("x-request-id")
        .expect("response must include x-request-id header")
        .to_str()
        .unwrap();
    assert!(
        !req_id.trim().is_empty(),
        "empty incoming id must be replaced"
    );
}

#[tokio::test]
async fn request_id_middleware_replaces_an_oversize_incoming_id() {
    // The id is echoed into the response and stamped on log lines; an
    // unbounded client-supplied value is a log-amplification knob.
    // Anything past a generous correlation-id length is replaced with a
    // generated id rather than propagated.
    let app = test_app();
    let oversize = "a".repeat(129);
    let req = Request::builder()
        .uri("/health")
        .header("x-request-id", oversize.as_str())
        .body(Body::empty())
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let req_id = resp
        .headers()
        .get("x-request-id")
        .expect("response must include x-request-id header")
        .to_str()
        .unwrap();
    assert_ne!(req_id, oversize);
    assert!(!req_id.is_empty() && req_id.len() <= 128);
}

#[tokio::test]
async fn serve_refuses_a_port_that_is_already_bound() {
    // RUST-07: a bind failure is a recoverable operational error that
    // propagates naming the port -- never a panic, and never a silent
    // exit that looks like a clean shutdown to the supervisor.
    // Hold a loopback port and ask serve_on to bind that same loopback
    // address: the refusal path is identical to production's, but the
    // test never binds every interface. (Holding only 127.0.0.1 while
    // serve() bound the wildcard would NOT refuse under SO_REUSEADDR —
    // hence the explicit bind address seam.)
    let held = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    let mut config = test_config();
    config.port = port;

    let err = serve_on(
        Router::new(),
        config,
        std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port)),
        std::future::pending(),
    )
    .await
    .expect_err("binding a held port must refuse");
    assert!(
        err.to_string()
            .contains(&format!("failed to bind port {port}")),
        "bind refusal must name the port, got: {err}"
    );
}

/// Once the shutdown signal fires and the door has drained in-flight
/// connections, serve must return promptly. The door already waits out its
/// drain deadline for live connections; an extra fixed sleep after it only
/// delays process exit on every deploy -- under a supervisor grace period
/// (30s by default in Kubernetes) that turns a clean shutdown into a
/// SIGKILL.
#[tokio::test]
async fn serve_returns_promptly_once_shutdown_drains() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Reserve-then-release a free port for serve() to bind.
    let port = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut config = test_config();
    config.port = port;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(serve_with_shutdown(Router::new(), config, async move {
        let _ = shutdown_rx.await;
    }));

    // Prove the server is actually accepting before signalling shutdown.
    let mut stream = None;
    for _ in 0..100 {
        match tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
        }
    }
    let mut stream = stream.expect("server never started accepting");
    stream
        .write_all(b"GET / HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    assert!(
        response.starts_with(b"HTTP/1.1 404"),
        "empty router must answer 404, got: {}",
        String::from_utf8_lossy(&response)
    );

    shutdown_tx.send(()).unwrap();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(5), server)
        .await
        .expect("serve did not return within 5s of shutdown draining");
    outcome
        .unwrap()
        .expect("serve must exit cleanly after graceful shutdown");
}

// ── RLS boot gate policy (report_rls_posture's decision, pure) ──────
//
// ADR-83 D2: the PostgreSQL tenant-isolation posture is mandatory in EVERY
// environment, not only under OZ_PRODUCTION=1. Missing evidence and any
// non-enforced posture are fatal unless OZ_ALLOW_RLS_UNENFORCED=1 (legacy
// alias OZ_ALLOW_INERT_RLS=1) was resolved once by config loading.

use crate::db::RlsPosture;

/// Every posture that does not prove tenant isolation is enforced.
const NON_ENFORCED: [RlsPosture; 6] = [
    RlsPosture::NoProtectedTables,
    RlsPosture::BypassedBySuperuser { tables: 29 },
    RlsPosture::BypassedByRoleAttribute { tables: 29 },
    RlsPosture::IncompletePolicySet {
        present: 28,
        actual: 29,
        expected: 29,
    },
    RlsPosture::BypassedByOwnerRole { total: 29 },
    RlsPosture::PartiallyEnforced {
        forced: 22,
        total: 29,
    },
];

/// Without the waiver, every non-enforced posture refuses the boot — this is
/// the ADR-83 change: it used to take OZ_PRODUCTION=1 to gate at all, and the
/// shipped service never set that variable.
#[test]
fn every_non_enforced_posture_refuses_the_boot() {
    for posture in NON_ENFORCED {
        assert!(
            rls_verdict_is_fatal(posture, false),
            "{posture:?} must refuse the boot"
        );
    }
}

#[test]
fn the_rls_waiver_softens_any_non_enforced_posture() {
    for posture in NON_ENFORCED {
        assert!(
            !rls_verdict_is_fatal(posture, true),
            "OZ_ALLOW_RLS_UNENFORCED=1 must let {posture:?} start"
        );
    }
}

#[test]
fn enforced_is_never_fatal() {
    assert!(!rls_verdict_is_fatal(
        RlsPosture::Enforced { tables: 29 },
        false
    ));
    assert!(!rls_verdict_is_fatal(
        RlsPosture::Enforced { tables: 29 },
        true
    ));
}

#[test]
fn missing_catalog_evidence_is_fatal_unless_waived() {
    assert!(rls_evidence_is_fatal(false, false));
    assert!(!rls_evidence_is_fatal(false, true));
    assert!(!rls_evidence_is_fatal(true, false));
    assert!(!rls_evidence_is_fatal(true, true));
}

#[test]
fn empty_expected_policy_set_is_not_accepted() {
    assert!(rls_verdict_is_fatal(RlsPosture::NoProtectedTables, false));
    assert!(!rls_verdict_is_fatal(RlsPosture::NoProtectedTables, true));
}

#[test]
fn the_deployed_posture_would_be_refused() {
    // The value production actually answered on 2026-10-06
    // (GET https://license.kasir.mu/health -> "bypassed_by_owner_role").
    // This is the regression: without the gate, that state starts and serves.
    assert!(rls_verdict_is_fatal(
        RlsPosture::BypassedByOwnerRole { total: 29 },
        false
    ));
}

/// The waiver is a single boolean argument resolved once by config loading.
///
/// This guards a real defect shipped and caught on review 2026-10-06: the gate
/// read the environment twice (`allow_inert_rls()` inside the predicate AND on
/// its own error path), so the second read sat behind an early return and the
/// "starting anyway" ERROR was unreachable — the operator got silence where the
/// whole purpose is a record. ADR-83 removed the second read: the flag is
/// resolved in config loading and passed in.
///
/// The pure predicate cannot see control flow, so what it CAN pin is the
/// property the double read violated: the decision is a TOTAL function of its
/// two arguments, stable under repetition, and the waiver may only ever
/// soften.
#[test]
fn the_decision_matrix_is_total_and_self_consistent() {
    let postures = [
        RlsPosture::Enforced { tables: 29 },
        RlsPosture::NoProtectedTables,
        RlsPosture::BypassedBySuperuser { tables: 29 },
        RlsPosture::BypassedByRoleAttribute { tables: 29 },
        RlsPosture::IncompletePolicySet {
            present: 28,
            actual: 29,
            expected: 29,
        },
        RlsPosture::BypassedByOwnerRole { total: 29 },
        RlsPosture::PartiallyEnforced {
            forced: 22,
            total: 29,
        },
    ];
    for posture in postures {
        for waived in [false, true] {
            // Calling it repeatedly must never disagree with itself — the
            // property a second env read on a later branch would break if the
            // environment could change mid-call.
            let first = rls_verdict_is_fatal(posture, waived);
            let again = rls_verdict_is_fatal(posture, waived);
            assert_eq!(first, again, "{posture:?} waived={waived} must be stable");

            // And the waiver may only ever SOFTEN: turning it on can never
            // make a non-fatal verdict fatal.
            if first {
                assert!(
                    !rls_verdict_is_fatal(posture, true),
                    "{posture:?} waived={waived}: the waiver must only soften, never harden"
                );
            }
        }
    }
}

/// Only `Enforced` is acceptable; every non-enforced posture is gateable.
#[test]
fn only_enforced_postures_are_accepted() {
    assert!(!rls_verdict_is_fatal(
        RlsPosture::Enforced { tables: 29 },
        false
    ));
    for posture in NON_ENFORCED {
        assert!(rls_verdict_is_fatal(posture, false), "{posture:?}");
    }
}

// ── Wave5 network doors ────────────────────────────────────────────

#[tokio::test]
async fn outbound_registry_rejects_before_body_extraction() {
    // The create handler's Json extractor used to run before its
    // in-handler admin check: a malformed body answered 400, proving
    // the credential was consulted only after buffering + parsing.
    let app = test_app_with(metrics_config());
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/webhooks")
                .header("Content-Type", "application/json")
                .body(Body::from("{not json"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn webhook_oversize_body_is_refused_with_413() {
    // Webhook receivers buffer the body before signature verification
    // (unavoidable — the signature covers the bytes), so the explicit
    // whole-router cap is what bounds that buffering.
    let app = test_app();
    let big = "x".repeat(kasirmu_api::door::MAX_REQUEST_BODY_BYTES + 1);
    let resp = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/webhooks/stripe")
                .header("Content-Type", "application/json")
                .body(Body::from(big))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

// ── Boot gates executed, not just decided (connect_redis /
//    report_rls_posture / PG /health) ────────────────────────────────
//
// The pure policy tables above pin WHAT the boot gate decides; nothing
// executed the gate itself, so a wiring slip (waiver read backwards,
// error swallowed into Ok) would boot a server whose tenant isolation
// was never verified while every policy test stayed green. These run
// the real functions against an unreachable pool, a live Postgres, and
// the real /health handler on both PG shapes.

/// A pool whose every checkout fails fast: nothing listens on port 1.
fn unreachable_pg_pool() -> deadpool_postgres::Pool {
    use std::str::FromStr;
    let config =
        tokio_postgres::Config::from_str("postgres://postgres:postgres@127.0.0.1:1/postgres")
            .expect("valid unreachable URL");
    let manager = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .wait_timeout(Some(std::time::Duration::from_secs(2)))
        .create_timeout(Some(std::time::Duration::from_secs(2)))
        .build()
        .expect("unreachable pool build")
}

/// Live PG pool from `OZ_TEST_PG_URL`, schema applied, following the
/// crate's pg-tests convention: unreachable is a skip locally and a
/// loud failure when the feature says a server was promised.
async fn live_pg_pool() -> Option<deadpool_postgres::Pool> {
    const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    match crate::db::DbPool::connect_postgres(&url, false, 4, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => Some(pool),
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG boot-gate test skipped: {e}");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
            #[cfg(not(feature = "pg-tests"))]
            None
        }
    }
}

/// No Redis configured, a malformed URL, and a refused connection all
/// mean the same boot shape: in-process fallback, never a boot failure
/// and never a half-connected backend.
#[tokio::test]
async fn connect_redis_falls_back_without_a_reachable_server() {
    assert!(connect_redis(None).await.is_none(), "unset means fallback");
    assert!(
        connect_redis(Some("not a url")).await.is_none(),
        "malformed URL means fallback, not a boot error"
    );
    assert!(
        connect_redis(Some("redis://127.0.0.1:1")).await.is_none(),
        "refused connection means fallback"
    );
}

/// The reachable arm: when `OZ_TEST_REDIS_URL` promises a server, the
/// boot helper must hand back a backend that actually answers PING —
/// a `Some` wrapping a dead connection would silently disable the
/// shared rate limiter the operator configured.
#[tokio::test]
async fn connect_redis_returns_a_live_backend_when_reachable() {
    const OZ_TEST_REDIS_URL_ENV: &str = "OZ_TEST_REDIS_URL";
    let Ok(url) = std::env::var(OZ_TEST_REDIS_URL_ENV) else {
        return;
    };
    let backend = connect_redis(Some(&url))
        .await
        .expect("OZ_TEST_REDIS_URL is set but connect_redis fell back");
    assert!(backend.ping().await, "returned backend must answer PING");
}

/// Missing evidence is fatal: a pool that cannot produce a connection
/// proves nothing about tenant isolation, so the boot refuses — and
/// only the explicit waiver lets it start anyway.
#[tokio::test]
async fn report_rls_posture_refuses_an_unreachable_pool_unless_waived() {
    let pool = unreachable_pg_pool();
    let err = report_rls_posture(&pool, false)
        .await
        .expect_err("unreachable pool must refuse the boot without the waiver");
    assert!(
        err.contains("no connection from the pool"),
        "refusal must name the missing evidence, got: {err}"
    );
    report_rls_posture(&pool, true)
        .await
        .expect("the explicit waiver is the one way past missing evidence");
}

/// The live verdict: whatever posture the catalog actually shows, the
/// gate's answer must match it — enforced starts clean, anything else
/// refuses without the waiver and starts only with it. (The test
/// database connects as a superuser, so the expected live shape is a
/// refusal; deriving the expectation from the facts keeps the pin
/// honest on a restricted-role database too.)
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_report_rls_posture_matches_the_live_catalog() {
    let Some(pool) = live_pg_pool().await else {
        return;
    };
    let facts = {
        let client = pool.get().await.expect("live pool checkout");
        crate::db::rls_facts(&client).await.expect("catalog read")
    };
    let posture = crate::db::RlsPosture::from_facts(&facts);
    if posture.is_enforced() {
        report_rls_posture(&pool, false)
            .await
            .expect("enforced posture must boot without a waiver");
    } else {
        let err = report_rls_posture(&pool, false)
            .await
            .expect_err("non-enforced posture must refuse the boot");
        assert!(
            err.contains("tenant isolation is not positively verified")
                && err.contains(posture.as_str()),
            "refusal must name the measured posture {}, got: {err}",
            posture.as_str()
        );
        report_rls_posture(&pool, true)
            .await
            .expect("the waiver starts a non-enforced deployment, loudly");
    }
}

/// `/health` on the PG shape reports the measured posture and its
/// counts — not "unknown", not nulls — so an operator can tell a
/// bypassed deployment from an enforced one without a second query.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_health_reports_the_measured_rls_posture() {
    let Some(pool) = live_pg_pool().await else {
        return;
    };
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: Some(pool.clone()),
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let app = build_router(
        state,
        crate::rate_limit::RateLimiterState::new(),
        &test_config(),
        Some(pool),
    );
    let resp = app
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["db"], "postgres");
    assert_eq!(json["db_connected"], serde_json::json!(true));
    assert_eq!(json["status"], "ok");
    let posture = json["rls_posture"].as_str().expect("posture is a string");
    assert_ne!(
        posture, "unknown",
        "a reachable catalog must yield a measured posture"
    );
    assert!(
        json["rls_protected_tables"].as_u64().is_some(),
        "counts behind the posture must be reported, got {}",
        json["rls_protected_tables"]
    );
    assert!(json["sync_queue_depth"].as_i64().is_some_and(|d| d >= 0));
}

/// `/health` with Postgres configured but unreachable is degraded and
/// says so in every field: not connected, posture unknown, counts
/// null, and queue depth -1 (unreadable) — never 0, which is the
/// answer an idle healthy queue gives and would hide a stalled sync
/// behind a green-looking number. The SQLite arm already honours the
/// -1 contract; the PG arm must not diverge.
#[tokio::test]
async fn health_with_unreachable_postgres_reports_unknown_not_idle() {
    let pool = unreachable_pg_pool();
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: Some(pool.clone()),
        started_at: Instant::now(),
        health_depth_cache: HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let app = build_router(
        state,
        crate::rate_limit::RateLimiterState::new(),
        &test_config(),
        Some(pool),
    );
    let resp = app
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["db"], "postgres");
    assert_eq!(json["db_connected"], serde_json::json!(false));
    assert_eq!(json["status"], "degraded");
    assert_eq!(json["rls_posture"], "unknown");
    assert!(json["rls_protected_tables"].is_null());
    assert_eq!(
        json["sync_queue_depth"], -1,
        "an unreadable queue depth is -1, never the idle-healthy 0"
    );
}

#[test]
fn metrics_admin_key_debug_never_prints_the_key() {
    let printed = format!("{:?}", MetricsAdminKey(Some("admin-do-not-print".into())));
    assert!(!printed.contains("admin-do-not-print"), "{printed}");
    assert!(printed.contains("<redacted>"), "{printed}");
    let empty = format!("{:?}", MetricsAdminKey(None));
    assert!(empty.contains("None"), "{empty}");
}
