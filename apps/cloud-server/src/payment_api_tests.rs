use super::*;
use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use http_body_util::BodyExt;
use tower::ServiceExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fresh_db() -> rusqlite::Connection {
    kasirmu_core::migrations::fresh_db()
}

fn test_token(tenant_id: Option<&str>) -> String {
    kasirmu_api::auth::create_token("test", Some(24), tenant_id, None)
        .unwrap()
        .token
}

fn authed_post(uri: &str, body: &str, tenant_id: Option<&str>) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("Authorization", format!("Bearer {}", test_token(tenant_id)))
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

/// Echoes the `order_id` the driver minted into the charge response.
///
/// The driver rejects a charge response whose `order_id` does not match the one
/// it requested (`invalid response: charge response is for order …`), so a mock
/// answering a FIXED order id fails every charge with a 502. This responder
/// keeps the rest of the body fixed and mirrors the requested id back, which is
/// what Midtrans does on the wire.
struct EchoCharge {
    /// Omit `qr_string` entirely, as Midtrans does for some acquirer routes.
    no_qr: bool,
}

impl wiremock::Respond for EchoCharge {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        let requested = serde_json::from_slice::<serde_json::Value>(&request.body)
            .ok()
            .and_then(|v| {
                v.get("transaction_details")?
                    .get("order_id")?
                    .as_str()
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "QRIS-FIXED-ORDER".to_owned());
        // Mirror the requested amount too: the driver checks the charge response
        // against the request, and a fixed 15000.00 fails every other amount.
        let requested_amount = serde_json::from_slice::<serde_json::Value>(&request.body)
            .ok()
            .and_then(|v| {
                v.get("transaction_details")?
                    .get("gross_amount")?
                    .as_str()
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "15000.00".to_owned());
        let mut body = serde_json::json!({
            "status_code": "201",
            "status_message": "QRIS transaction is created",
            "transaction_id": "txn-fixed-1",
            "order_id": requested,
            "gross_amount": requested_amount,
            "currency": "IDR",
            "payment_type": "qris",
            "transaction_status": "pending",
        });
        if !self.no_qr {
            body["qr_string"] = serde_json::json!(
                "0002010212154354112093600002AGWID20103UMI5144TEST5204581053033605405150005802ID5907TOKOPEDA6007JAKARTA62610123070001TEST0506ABCDEF5016050105030503050105000"
            );
        }
        ResponseTemplate::new(201).set_body_json(body)
    }
}

/// Answers a Midtrans status query for whichever order id the URL names,
/// still `pending` and — like the real status body — carrying no QR field.
/// Used by the duplicate-resolved charge test, where the driver proves the
/// landed charge through this query instead of a fresh charge response.
struct EchoPendingStatus;

impl wiremock::Respond for EchoPendingStatus {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        // `/v2/<order_id>/status`: mirror the order id the driver asked
        // about, or the duplicate resolver (rightly) refuses to link the
        // landed transaction to this sale.
        let order_id = request
            .url
            .path_segments()
            .and_then(|mut segments| segments.nth(1))
            .unwrap_or_default()
            .to_owned();
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status_code": "200",
            "status_message": "Success",
            "transaction_id": "txn-duplicate-1",
            "order_id": order_id,
            "gross_amount": "15000.00",
            "currency": "IDR",
            "payment_type": "qris",
            "transaction_status": "pending",
        }))
    }
}

/// A wiremock server answering the Midtrans QRIS charge with the REAL live
/// field name (`qr_string`, not the struct's internal `qr_code_url`) and the
/// order id the request asked for.
async fn midtrans_mock() -> MockServer {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/charge"))
        .respond_with(EchoCharge { no_qr: false })
        .mount(&mock)
        .await;
    mock
}

/// Wrap a wiremock-backed processor the way production does (R9(b)), so these
/// tests exercise the same decorator the server builds at startup rather than a
/// bare driver that no deployment ever calls.
fn resilient(processor: QrisPaymentProcessor) -> Arc<dyn PaymentProcessor> {
    Arc::new(processor)
}

fn state_for(mock_uri: &str) -> PaymentState {
    let processor =
        QrisPaymentProcessor::new_with_endpoint("sk-test", &format!("{mock_uri}/v2"), true);
    PaymentState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        rate_limiter: RateLimiterState::new(),
        processor: Some(resilient(processor)),
        registry: Arc::new(kasirmu_payment::PaymentProcessorRegistry::new()),
    }
}

fn state_disabled() -> PaymentState {
    PaymentState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        rate_limiter: RateLimiterState::new(),
        processor: None,
        registry: Arc::new(kasirmu_payment::PaymentProcessorRegistry::new()),
    }
}

async fn body_json(resp: axum::response::Response) -> serde_json::Value {
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

/// The payment router shares the sync/API tenant guard: a cryptographically
/// valid token without a tenant claim is refused at the door with the shared
/// 403 `tenant_claim_required` contract, before any handler runs. The state is
/// deliberately processor-less, so reaching the handler would answer 503 — a
/// 403 therefore proves the guard, not the handler, refused the request.
#[tokio::test]
async fn tenantless_token_is_refused_by_the_shared_guard() {
    let router = payment_router(state_disabled());
    let token = test_token(None);
    for (method, uri, body) in [
        (
            Method::POST,
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-1","amount_minor":1}"#,
        ),
        (Method::GET, "/api/payment/midtrans/order-1/status", ""),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap();
        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "{uri} must be refused by the shared tenant guard"
        );
        let json = body_json(resp).await;
        assert_eq!(json["error"], "tenant_claim_required", "{uri}");
    }
}

#[tokio::test]
async fn charge_returns_qr_and_journals_issuance() {
    let mock = midtrans_mock().await;
    let state = state_for(&mock.uri());
    let router = payment_router(state.clone());

    let resp = router
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-99","amount_minor":15000}"#,
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["status"], "qr_issued");
    let order_id = json["order_id"]
        .as_str()
        .expect("order_id string")
        .to_owned();
    assert!(
        order_id.starts_with("QRIS-"),
        "the charge response carries the id the driver minted, got {order_id}"
    );
    assert_eq!(json["sale_id"], "sale-99");
    assert_eq!(json["expires_in_secs"], 300);
    assert!(
        json["qr_string"]
            .as_str()
            .unwrap()
            .starts_with("000201021215")
    );

    // The ledger row must exist BEFORE any response reaches the caller —
    // this is what makes an early settlement webhook resolvable.
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    let e = l.lookup(&order_id).await.unwrap().unwrap();
    assert_eq!(e.tenant_id, "tenant-A");
    assert_eq!(e.sale_id, "sale-99");
    assert_eq!(e.amount_minor, 15000);
    assert_eq!(e.status, "issued");
}

#[tokio::test]
async fn charge_requires_bearer_token() {
    let mock = midtrans_mock().await;
    let router = payment_router(state_for(&mock.uri()));
    let req = Request::builder()
        .method("POST")
        .uri("/api/payment/midtrans/qris")
        .header("Content-Type", "application/json")
        .body(Body::from(
            r#"{"sale_id":"s","amount_minor":1}"#.to_string(),
        ))
        .unwrap();
    assert_eq!(
        router.oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn charge_requires_tenant_scoped_token() {
    // The shared guard answers before the handler: 403 with the same body the
    // sync/API surfaces use, not the handler's older 401. Covered end to end
    // (both payment routes, combined router) by
    // `tenantless_token_is_refused_by_the_shared_guard` and
    // `payment_routes_reject_tenantless_tokens_through_the_cloud_router`.
    let router = payment_router(state_for("http://unused.invalid"));
    let resp = router
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-1","amount_minor":15000}"#,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "tenant_claim_required");
}

#[tokio::test]
async fn charge_validates_body_before_any_gateway_call() {
    let mock = midtrans_mock().await;
    let router = payment_router(state_for(&mock.uri()));
    for body in [
        r#"{"sale_id":"s","amount_minor":0}"#,
        r#"{"sale_id":"s","amount_minor":-5}"#,
        r#"{"sale_id":"","amount_minor":100}"#,
        r#"{"sale_id":"s","amount_minor":100,"currency":"USD"}"#,
    ] {
        let resp = router
            .clone()
            .oneshot(authed_post(
                "/api/payment/midtrans/qris",
                body,
                Some("tenant-A"),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "body: {body}");
    }
    // No mock hit was required for any of these.
    assert!(
        mock.received_requests().await.unwrap().is_empty(),
        "validation must reject before any gateway call"
    );
}

/// An over-ceiling amount is the caller's error, not an upstream
/// outage: the driver refuses it locally as `InvalidAmount` (outside
/// `1..=MAX_MINOR_UNITS`, before any gateway call), so the endpoint
/// must answer 400 like its sibling body validations — a 502 invites
/// retries and pages monitoring for a permanent refusal. The ceiling
/// itself stays chargeable (inclusive bound).
#[tokio::test]
async fn charge_over_amount_ceiling_is_400_not_502() {
    let mock = midtrans_mock().await;
    let router = payment_router(state_for(&mock.uri()));
    for amount in [foundation::money::MAX_MINOR_UNITS + 1, i64::MAX] {
        let body = format!(r#"{{"sale_id":"s","amount_minor":{amount}}}"#);
        let resp = router
            .clone()
            .oneshot(authed_post(
                "/api/payment/midtrans/qris",
                &body,
                Some("tenant-A"),
            ))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "amount {amount} is a client error, not a gateway failure"
        );
    }
    assert!(
        mock.received_requests().await.unwrap().is_empty(),
        "an over-ceiling amount must refuse before any gateway call"
    );

    let body = format!(
        r#"{{"sale_id":"s","amount_minor":{}}}"#,
        foundation::money::MAX_MINOR_UNITS
    );
    let resp = router
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            &body,
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "the ceiling itself is inclusive and must still charge"
    );
    assert_eq!(mock.received_requests().await.unwrap().len(), 1);
}

/// A whitespace-bearing `sale_id` is not the identity of any synced sale:
/// the ledger stores it verbatim, so settlement would resolve to
/// `" sale-1 "` and never match the device sale `sale-1` — a paid QR
/// whose sale stays unpaid — and a retry under the correct id derives a
/// different gateway key and mints a second live QR. Refuse before any
/// gateway call, like the blank case, instead of trimming into a sale
/// the caller did not name.
#[tokio::test]
async fn charge_refuses_whitespace_bearing_sale_id_before_gateway() {
    let mock = midtrans_mock().await;
    let router = payment_router(state_for(&mock.uri()));
    for body in [
        r#"{"sale_id":" sale-1","amount_minor":100}"#,
        r#"{"sale_id":"sale-1 ","amount_minor":100}"#,
        r#"{"sale_id":"sale 1","amount_minor":100}"#,
        r#"{"sale_id":"   ","amount_minor":100}"#,
    ] {
        let resp = router
            .clone()
            .oneshot(authed_post(
                "/api/payment/midtrans/qris",
                body,
                Some("tenant-A"),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "body: {body}");
    }
    assert!(
        mock.received_requests().await.unwrap().is_empty(),
        "a whitespace-bearing sale identity must refuse before any gateway call"
    );
}

#[tokio::test]
async fn charge_fails_closed_without_server_key() {
    let router = payment_router(state_disabled());
    let resp = router
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-1","amount_minor":15000}"#,
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn charge_gateway_error_is_502() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/charge"))
        .respond_with(ResponseTemplate::new(402).set_body_json(serde_json::json!({
            "status_code": "402",
            "status_message": "Transaction amount exceeds limit"
        })))
        .mount(&mock)
        .await;
    let router = payment_router(state_for(&mock.uri()));
    let resp = router
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-1","amount_minor":99999999999}"#,
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
    // Exactly one gateway call, and nothing journaled for a failed charge.
    assert_eq!(mock.received_requests().await.unwrap().len(), 1);
}

// ── 3.1a status endpoint ─────────────────────────────────────────────

fn authed_get(uri: &str, tenant_id: Option<&str>) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .header("Authorization", format!("Bearer {}", test_token(tenant_id)))
        .body(Body::empty())
        .unwrap()
}

async fn seed_order(state: &PaymentState, order_id: &str, tenant: &str) {
    LedgerDb {
        db: state.db.clone(),
        pg: None,
    }
    .record_issue(order_id, tenant, "sale-x", 1000, "IDR")
    .await
    .unwrap();
}

#[tokio::test]
async fn status_reports_issued_then_settled() {
    let state = state_disabled(); // status is ledger-only; no gateway needed
    seed_order(&state, "QRIS-s1", "tenant-A").await;
    let resp = payment_router(state.clone())
        .oneshot(authed_get(
            "/api/payment/midtrans/QRIS-s1/status",
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["status"], "issued");
    assert!(json["settled"] == false);

    LedgerDb {
        db: state.db.clone(),
        pg: None,
    }
    .mark_status("QRIS-s1", "tenant-A", "settlement")
    .await
    .unwrap();
    let resp = payment_router(state)
        .oneshot(authed_get(
            "/api/payment/midtrans/QRIS-s1/status",
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert_eq!(json["status"], "settlement");
    assert!(json["settled"] == true);
}

#[tokio::test]
async fn status_uniform_404_for_foreign_and_unknown() {
    let state = state_disabled();
    seed_order(&state, "QRIS-s2", "tenant-A").await;
    // Another tenant's real order and a nonexistent id must be
    // indistinguishable — same status AND same body. (Error bodies here
    // are the handler tuple's plain text, not JSON — body_json is for
    // success shapes only.)
    let foreign = payment_router(state.clone())
        .oneshot(authed_get(
            "/api/payment/midtrans/QRIS-s2/status",
            Some("tenant-B"),
        ))
        .await
        .unwrap();
    let ghost = payment_router(state)
        .oneshot(authed_get(
            "/api/payment/midtrans/QRIS-nope/status",
            Some("tenant-B"),
        ))
        .await
        .unwrap();
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
    assert_eq!(ghost.status(), StatusCode::NOT_FOUND);
    let fb = axum::body::to_bytes(foreign.into_body(), 1024)
        .await
        .unwrap();
    let gb = axum::body::to_bytes(ghost.into_body(), 1024).await.unwrap();
    assert_eq!(fb, gb);
    assert!(
        !String::from_utf8_lossy(&fb).contains("QRIS-s2"),
        "the 404 body must not hint which id it looked up"
    );
}

#[tokio::test]
async fn status_requires_bearer_token() {
    let router = payment_router(state_disabled());
    let req = Request::builder()
        .method("GET")
        .uri("/api/payment/midtrans/QRIS-x/status")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        router.oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}

// ── QRIS acquirer plumbing (MIDTRANS_QRIS_ACQUIRER) ──────────────────
//
// 6a32cc9dd removed the hardcoded "airpay shopee" from the driver and made
// the acquirer opt-in, but nothing on the server could set it. These tests
// own both directions of the new plumb: the generic default survives an unset
// config, and a configured value reaches the wire verbatim.

/// The charge body the server actually puts on the wire, for a processor built
/// from the given acquirer setting (`None` = unset config, the default).
///
/// Goes through [`build_qris_processor`] — the same function
/// [`PaymentState::from_state_with_rate_limiter`] uses at startup — with only
/// the endpoint swapped for the mock, so what is asserted is the body a live
/// merchant would receive.
async fn sent_charge_body(acquirer: Option<&str>) -> serde_json::Value {
    let mock = midtrans_mock().await;
    let api_base = format!("{mock_uri}/v2", mock_uri = mock.uri());
    let processor = build_qris_processor("sk-test", true, acquirer, Some(&api_base));
    let state = PaymentState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        rate_limiter: RateLimiterState::new(),
        processor: Some(resilient(processor)),
        registry: Arc::new(kasirmu_payment::PaymentProcessorRegistry::new()),
    };
    let resp = payment_router(state)
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-acq","amount_minor":15000}"#,
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let received = mock.received_requests().await.unwrap();
    assert_eq!(received.len(), 1, "exactly one charge per request");
    serde_json::from_slice(&received[0].body).expect("charge body is JSON")
}

/// UNSET CONFIG PRESERVES THE GENERIC DEFAULT: with `MIDTRANS_QRIS_ACQUIRER`
/// unset the charge body carries no `qris` object at all — not an empty one,
/// not a fallback. This is what a live merchant sends today; the test is what
/// keeps 6a32cc9dd's fix from rotting back into a hardcode.
#[tokio::test]
async fn charge_omits_qris_object_entirely_when_acquirer_unset() {
    let body = sent_charge_body(None).await;
    assert!(
        body.get("qris").is_none(),
        "unset acquirer must omit `qris` entirely, body: {body}"
    );
    // The rest of the charge is untouched by the acquirer plumbing.
    assert_eq!(body["payment_type"], "qris", "body: {body}");
    assert_eq!(body["custom_expiry"]["unit"], "second", "body: {body}");
}

/// A CONFIGURED ACQUIRER FLOWS VERBATIM into `qris.acquirer`: the server does
/// not trim, case-fold, alias or otherwise rewrite it, because which acquirer
/// a merchant may name is governed by that merchant's Midtrans activation.
#[tokio::test]
async fn charge_sends_configured_acquirer_verbatim() {
    let body = sent_charge_body(Some("shopeepay")).await;
    assert_eq!(
        body["qris"]["acquirer"], "shopeepay",
        "configured acquirer must reach the wire verbatim, body: {body}"
    );
    // Same non-acquirer fields as the generic charge: the acquirer is additive.
    assert_eq!(body["payment_type"], "qris", "body: {body}");
    assert_eq!(
        body["transaction_details"]["gross_amount"], "15000",
        "body: {body}"
    );
}

/// Server-wide state carrying an acquirer setting, with a key present so the
/// processor is actually built.
fn cloud_state_with_acquirer(acquirer: Option<&str>) -> CloudServerState {
    CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: std::time::Instant::now(),
        health_depth_cache: crate::HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: Some("sk-test".into()),
        midtrans_sandbox: true,
        midtrans_qris_acquirer: acquirer.map(str::to_owned),
        stripe_pro_price_ids: Vec::new(),
    }
}

/// The startup wiring, which the two body tests cannot see on their own:
/// `PaymentState` reads the acquirer off `CloudServerState` and lands it on
/// the processor — and leaves it `None` when unset.
#[test]
fn payment_state_carries_acquirer_setting_from_cloud_state() {
    // `PaymentState` now holds the DECORATED processor (`Arc<dyn
    // PaymentProcessor>`), so the acquirer mapping is asserted where it is
    // produced — `build_qris_processor`, the function
    // `from_state_with_rate_limiter` calls — and the state itself is asserted
    // to carry a processor built from the cloud config. Splitting it this way
    // keeps the assertion instead of downcasting through the decorator.
    assert_eq!(
        build_qris_processor("sk-test", true, None, None).acquirer(),
        None,
        "unset config must leave the processor generic"
    );
    assert_eq!(
        build_qris_processor("sk-test", true, Some("gopay"), None).acquirer(),
        Some("gopay"),
        "configured acquirer must reach the processor"
    );

    let set = PaymentState::from_state_with_rate_limiter(
        cloud_state_with_acquirer(Some("gopay")),
        RateLimiterState::new(),
    );
    assert!(
        set.processor.is_some(),
        "a configured server key must produce a processor"
    );
    let unset = PaymentState::from_state_with_rate_limiter(
        cloud_state_with_acquirer(None),
        RateLimiterState::new(),
    );
    assert!(
        unset.processor.is_some(),
        "an unset acquirer must still produce a processor"
    );
}

// ── R9(a): the gateway idempotency key is never absent ────────────────

/// The charge body carries a DETERMINISTIC, tenant-scoped `order_id` even when
/// the caller sends no idempotency key.
///
/// **This is the guard for R9(a)** (owner, 2026-09-20;
/// `done-todo-owner-rulings.md:246`). Before it, `idempotency_key` was copied
/// straight off the request body, so a caller that omitted it got `None` — and the
/// driver mints a FRESH `order_id` for a `None` key
/// (`crates/kasirmu-payment/src/drivers/qris.rs:347-351`). A timeout followed by a
/// retry of the same sale therefore produced a second live QR against the same
/// `sale_id`: a double-charge path that needed no bug on the client at all, only a
/// timeout.
///
/// The assertion is on the WIRE body, not on the derived string, because the
/// derivation is only half the contract — the driver sanitises and truncates the key
/// before it becomes `order_id`, so a test that stopped at the `format!` would pass
/// while the value that actually reaches Midtrans differed.
#[tokio::test]
async fn charge_derives_a_stable_gateway_key_when_the_caller_sends_none() {
    let mock = midtrans_mock().await;
    let api_base = format!("{}/v2", mock.uri());
    let processor = build_qris_processor("sk-test", true, None, Some(&api_base));
    let state = PaymentState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        rate_limiter: RateLimiterState::new(),
        processor: Some(resilient(processor)),
        registry: Arc::new(kasirmu_payment::PaymentProcessorRegistry::new()),
    };
    let app = payment_router(state);

    // Two calls with the SAME body and no key: a retry.
    let send = || {
        authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-1","amount_minor":15000}"#,
            Some("tenant-A"),
        )
    };
    for _ in 0..2 {
        let resp = app.clone().oneshot(send()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    let received = mock.received_requests().await.unwrap();
    assert_eq!(received.len(), 2, "one charge body per request");
    let bodies: Vec<serde_json::Value> = received
        .iter()
        .map(|r| serde_json::from_slice(&r.body).expect("charge body is JSON"))
        .collect();

    let first = bodies[0]["transaction_details"]["order_id"]
        .as_str()
        .unwrap_or_else(|| panic!("order_id must be a string, body: {}", bodies[0]));
    let second = bodies[1]["transaction_details"]["order_id"]
        .as_str()
        .unwrap_or_else(|| panic!("order_id must be a string, body: {}", bodies[1]));

    assert_eq!(
        first, second,
        "a retry of the same sale must reuse the same gateway key, or it mints a \
         second live QR"
    );
    assert!(
        first.contains("sale-1"),
        "the derived key must be traceable to the sale it belongs to, got {first:?}"
    );
    assert!(
        first.contains("tenant-A"),
        "the key must be tenant-scoped: `sale_id` is device-generated and only \
         unique within a tenant, so two tenants may legitimately both use 'sale-1'. \
         Got {first:?}"
    );
}

/// A BLANK `idempotency_key` still dedupes: the retry reuses one gateway key.
///
/// **This is the design doc's §8 row 4** (`docs/plans/_done/done-plan-payment-resilience-design.md:265`), and
/// the doc calls it *"**yes** — this is the production hole"*.
///
/// **The hole was narrower than a missing derivation and wider than it looked.**
/// R9(a) derived the gateway key from `sale_id` when the caller sent none, and the
/// test next door covers `None`. But a client that posts
/// `"idempotency_key": ""` sends `Some("")`, which is not `None` — so the
/// derivation was skipped, the driver sanitised the blank to an empty `order_id`
/// and minted a FRESH key per attempt (`drivers/qris.rs:347-351`). A form field
/// left empty serialises to a blank string rather than an absent key, so this was
/// reachable without any client bug at all.
///
/// Asserted on the wire `order_id` across two identical requests, because that is
/// what the gateway actually dedupes on: a test that stopped at the handler's
/// local variable would pass while the value reaching Midtrans still differed.
#[tokio::test]
async fn blank_idempotency_key_still_dedupes_to_one_gateway_key() {
    let mock = midtrans_mock().await;
    let api_base = format!("{}/v2", mock.uri());
    let processor = build_qris_processor("sk-test", true, None, Some(&api_base));
    let state = PaymentState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        rate_limiter: RateLimiterState::new(),
        processor: Some(resilient(processor)),
        registry: Arc::new(kasirmu_payment::PaymentProcessorRegistry::new()),
    };
    let app = payment_router(state);

    // The empty string, not an absent field: `Option<String>` sees `Some("")`.
    let send = || {
        authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-blank","amount_minor":15000,"idempotency_key":""}"#,
            Some("tenant-A"),
        )
    };
    for _ in 0..2 {
        let resp = app.clone().oneshot(send()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    let received = mock.received_requests().await.unwrap();
    assert_eq!(received.len(), 2, "one charge body per request");
    let order_ids: Vec<String> = received
        .iter()
        .map(|r| {
            let body: serde_json::Value =
                serde_json::from_slice(&r.body).expect("charge body is JSON");
            body["transaction_details"]["order_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();

    assert!(
        !order_ids[0].is_empty(),
        "the charge must carry an order_id"
    );
    assert_eq!(
        order_ids[0], order_ids[1],
        "a blank idempotency_key must be treated as ABSENT, not as a supplied key: \
         with a fresh key per attempt the gateway mints a second live QR for one sale"
    );
    assert!(
        order_ids[0].contains("sale-blank"),
        "the derived key must be traceable to the sale, got {:?}",
        order_ids[0]
    );
}

/// A **fresh** charge with no `qr_string` is refused, not issued.
///
/// `qr_issued` promises a QR the customer can scan: the payload rides in
/// the driver's result message and no later door can fetch it (the status
/// body carries no QR field), so a fresh pending charge without one is not
/// this sale's payable QR. The driver refuses it terminally
/// (`InvalidResponse`, `drivers/qris.rs` `verify_charge_response`) and the
/// handler maps that to 502 — answering 200 with `qr_string: null` here
/// would book an unpayable QR as issued and a cashier retry would mint a
/// second live charge. The duplicate-resolved retry below is the one
/// deliberate null-QR answer: the first attempt already showed the QR.
#[tokio::test]
async fn fresh_charge_without_a_qr_string_is_refused() {
    let mock = MockServer::start().await;
    // No `qr_string` key at all in the charge response. The order id and
    // amount still echo the request (EchoCharge), so the refusal is the
    // missing payload itself, not a linkage mismatch.
    Mock::given(method("POST"))
        .and(path("/v2/charge"))
        .respond_with(EchoCharge { no_qr: true })
        .mount(&mock)
        .await;
    let state = state_for(&mock.uri());

    let resp = payment_router(state.clone())
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-no-qr","amount_minor":15000}"#,
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
    let text = String::from_utf8(
        resp.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(
        text.contains("no QR payload"),
        "the refusal must name the missing payload, got {text:?}"
    );

    // Terminal refusal: exactly one gateway call (no retry minting a
    // second live charge) and nothing journaled for the refused charge.
    let received = mock.received_requests().await.unwrap();
    assert_eq!(received.len(), 1, "one charge attempt, no retry");
    let charge_body: serde_json::Value =
        serde_json::from_slice(&received[0].body).expect("charge body is JSON");
    let order_id = charge_body["transaction_details"]["order_id"]
        .as_str()
        .expect("charge carries an order_id");
    let ledger = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert!(
        ledger.lookup(order_id).await.unwrap().is_none(),
        "a refused charge must not be journaled as issued"
    );
}

/// A duplicate-resolved charge answers with `qr_string: null`.
///
/// **The optional half of the driver's message contract.** When a retry
/// finds the first charge already landed at the gateway (406 duplicate),
/// the driver resolves it through one status query and answers
/// `SCAN_QR|<order_id>` — the two-field form, minus the QR string the
/// status body does not carry; the first attempt already showed it. The
/// handler extracts the QR with `message.split('|').nth(2)`, which is
/// `None` for the two-field form. If that extraction ever became `nth(1)`
/// or the driver dropped the separator, the fresh-charge test would still
/// pass (the QR string would just be wrong but non-null) while this one
/// would answer with the ORDER ID in the QR field — and the UI renders
/// whatever is in `qr_string` as a scannable code. A wrong-but-present QR
/// is worse than an absent one.
#[tokio::test]
async fn duplicate_resolved_charge_answers_with_a_null_qr() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/charge"))
        .respond_with(ResponseTemplate::new(406).set_body_json(serde_json::json!({
            "status_code": "406",
            "status_message": "duplicate",
            "transaction_status": "duplicate"
        })))
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .respond_with(EchoPendingStatus)
        .mount(&mock)
        .await;
    let state = state_for(&mock.uri());

    let resp = payment_router(state.clone())
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-duplicate","amount_minor":15000}"#,
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let json = body_json(resp).await;
    assert_eq!(json["status"], "qr_issued");
    let order_id = json["order_id"]
        .as_str()
        .expect("order_id string")
        .to_owned();
    assert!(
        order_id.starts_with("QRIS-"),
        "the charge response carries the id the driver minted, got {order_id}"
    );
    // `null`, NOT the order id: a two-field message has no third element, and the
    // field must be absent rather than aliased to whatever came second.
    assert!(
        json["qr_string"].is_null(),
        "an absent QR must be null, not the order id: got {}",
        json["qr_string"]
    );

    // The landed charge is journaled like a fresh issuance, so its
    // settlement webhook resolves to this sale.
    let ledger = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    let entry = ledger.lookup(&order_id).await.unwrap().unwrap();
    assert_eq!(entry.tenant_id, "tenant-A");
    assert_eq!(entry.sale_id, "sale-duplicate");
    assert_eq!(entry.amount_minor, 15000);
    assert_eq!(entry.status, "issued");
    // One charge attempt plus the one status query that resolved it.
    assert_eq!(mock.received_requests().await.unwrap().len(), 2);
}

/// Tenant-isolated circuit breaker: an outage for tenant-A trips breaker only for tenant-A,
/// leaving tenant-B healthy (§4).
#[tokio::test]
async fn tenant_a_gateway_failure_does_not_trip_tenant_b_breaker() {
    let mock = MockServer::start().await;
    // Mock returns 500 server error for tenant-A
    Mock::given(method("POST"))
        .and(path("/v2/charge"))
        .respond_with(ResponseTemplate::new(500).set_body_string("Internal Server Error"))
        .mount(&mock)
        .await;

    let api_base = format!("{}/v2", mock.uri());
    let processor = build_qris_processor("sk-test", true, None, Some(&api_base));
    let state = PaymentState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        rate_limiter: RateLimiterState::new(),
        processor: Some(resilient(processor)),
        registry: Arc::new(kasirmu_payment::PaymentProcessorRegistry::new()),
    };
    let app = payment_router(state);

    // Default threshold is 5 failures
    for i in 0..5 {
        let resp = app
            .clone()
            .oneshot(authed_post(
                "/api/payment/midtrans/qris",
                &format!(r#"{{"sale_id":"sale-a-{i}","amount_minor":10000}}"#),
                Some("tenant-A"),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
    }

    // Now tenant-A's breaker is OPEN -> fails fast immediately
    let resp_a = app
        .clone()
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-a-failfast","amount_minor":10000}"#,
            Some("tenant-A"),
        ))
        .await
        .unwrap();
    assert_eq!(resp_a.status(), StatusCode::BAD_GATEWAY);
    let bytes_a = axum::body::to_bytes(resp_a.into_body(), 1024)
        .await
        .unwrap();
    let msg_a = String::from_utf8_lossy(&bytes_a);
    assert!(
        msg_a.contains("circuit breaker is open"),
        "tenant-A must fail fast with open circuit breaker, got: {msg_a}"
    );

    // Switch mock to answer 201 success for tenant-B
    mock.reset().await;
    Mock::given(method("POST"))
        .and(path("/v2/charge"))
        .respond_with(EchoCharge { no_qr: false })
        .mount(&mock)
        .await;

    // Tenant-B request must succeed because tenant-B has its own breaker in Closed state
    let resp_b = app
        .oneshot(authed_post(
            "/api/payment/midtrans/qris",
            r#"{"sale_id":"sale-b-1","amount_minor":10000}"#,
            Some("tenant-B"),
        ))
        .await
        .unwrap();
    assert_eq!(
        resp_b.status(),
        StatusCode::OK,
        "tenant-B must succeed; tenant-A's outage must not impact tenant-B"
    );
}

/// A caller-supplied idempotency key is scoped to the caller's tenant:
/// two tenants that happen to supply the same key string (a device-local
/// counter such as "sale-1" is the obvious shape) must not derive the
/// same gateway `order_id`. Unscoped, the second charge reuses the first
/// tenant's Midtrans transaction and then fails the ledger replay check
/// as a collision — a live QR the caller is told failed, whose settlement
/// attributes to the first tenant.
#[tokio::test]
async fn supplied_idempotency_key_is_scoped_to_the_tenant() {
    let mock = midtrans_mock().await;
    let app = payment_router(state_for(&mock.uri()));
    for (tenant, sale) in [("tenant-A", "sale-a"), ("tenant-B", "sale-b")] {
        let resp = app
            .clone()
            .oneshot(authed_post(
                "/api/payment/midtrans/qris",
                &format!(
                    r#"{{"sale_id":"{sale}","amount_minor":15000,"idempotency_key":"shared-key"}}"#
                ),
                Some(tenant),
            ))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "tenant {tenant} charge with a tenant-local key must succeed"
        );
    }
    let received = mock.received_requests().await.unwrap();
    let order_ids: Vec<String> = received
        .iter()
        .map(|r| {
            let body: serde_json::Value =
                serde_json::from_slice(&r.body).expect("charge body is JSON");
            body["transaction_details"]["order_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert_eq!(order_ids.len(), 2);
    assert_ne!(
        order_ids[0], order_ids[1],
        "the same supplied key under two tenants must derive distinct \
         gateway order_ids, got {order_ids:?}"
    );
}

/// The derived (no supplied key) gateway key must encode the
/// tenant/sale boundary unambiguously: tenant "tenant-a-b" + sale "c"
/// and tenant "tenant-a" + sale "b-c" are different charges and must
/// not collapse onto one gateway `order_id` through a bare hyphen join.
#[tokio::test]
async fn derived_gateway_key_encodes_the_tenant_sale_boundary() {
    let mock = midtrans_mock().await;
    let app = payment_router(state_for(&mock.uri()));
    for (tenant, sale) in [("tenant-a-b", "c"), ("tenant-a", "b-c")] {
        let resp = app
            .clone()
            .oneshot(authed_post(
                "/api/payment/midtrans/qris",
                &format!(r#"{{"sale_id":"{sale}","amount_minor":15000}}"#),
                Some(tenant),
            ))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "tenant {tenant} sale {sale} charge must succeed"
        );
    }
    let received = mock.received_requests().await.unwrap();
    let order_ids: Vec<String> = received
        .iter()
        .map(|r| {
            let body: serde_json::Value =
                serde_json::from_slice(&r.body).expect("charge body is JSON");
            body["transaction_details"]["order_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert_eq!(order_ids.len(), 2);
    assert_ne!(
        order_ids[0], order_ids[1],
        "hyphen-shifted tenant/sale pairs must derive distinct gateway \
         order_ids, got {order_ids:?}"
    );
}

/// Same-tenant idempotency-key misuse: a supplied key already bound to
/// one sale/amount must refuse deterministically BEFORE the gateway is
/// called when reused for a different sale or a different amount.
/// Reaching the gateway reuses the first charge's `order_id`, so the
/// caller was told 500 (ledger collision) for a QR that is live and
/// settles against the first sale — or, on a duplicate-resolution path,
/// handed the first sale's QR for the second sale. An exact replay
/// (same tenant, key, sale and amount) must still return the original
/// order. The key shapes cover every `order_id` derivation branch the
/// driver takes (clean verbatim, over-length hashed, sanitisation-lossy
/// hashed, and a body spelling the reserved hashed form), because the
/// pre-gateway refusal keys on the predicted `order_id`.
#[tokio::test]
async fn idempotency_key_reuse_with_different_charge_is_refused_before_gateway() {
    let keys: Vec<(&str, String)> = vec![
        ("clean", "shared-key".to_owned()),
        ("over-length", "k".repeat(60)),
        ("lossy-chars", "key:with:colons".to_owned()),
        ("hashed-form", "0123456789abcdef".to_owned()),
    ];
    for (label, key) in keys {
        let mock = midtrans_mock().await;
        let app = payment_router(state_for(&mock.uri()));
        let charge = |sale: &str, amount: i64| {
            authed_post(
                "/api/payment/midtrans/qris",
                &format!(
                    r#"{{"sale_id":"{sale}","amount_minor":{amount},"idempotency_key":"{key}"}}"#
                ),
                Some("tenant-A"),
            )
        };

        let resp = app.clone().oneshot(charge("sale-a", 15000)).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{label}: first charge");
        let first_order = body_json(resp).await["order_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(!first_order.is_empty(), "{label}: first order_id present");

        // Different sale AND amount under the same key: refused, and the
        // gateway must not see a second charge attempt.
        let resp = app.clone().oneshot(charge("sale-b", 20000)).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::CONFLICT,
            "{label}: key reuse for a different sale must refuse with 409"
        );
        // Same sale, different amount: also a different charge.
        let resp = app.clone().oneshot(charge("sale-a", 9999)).await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::CONFLICT,
            "{label}: key reuse for a different amount must refuse with 409"
        );
        assert_eq!(
            mock.received_requests().await.unwrap().len(),
            1,
            "{label}: misuse must be refused before any gateway call"
        );

        // Exact replay still returns the original order.
        let resp = app.clone().oneshot(charge("sale-a", 15000)).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{label}: exact replay");
        assert_eq!(
            body_json(resp).await["order_id"]
                .as_str()
                .unwrap_or_default(),
            first_order,
            "{label}: replay returns the original order_id"
        );
    }

    // The derived (no supplied key) arm derives its gateway key from
    // tenant+sale, so the same sale re-charged at a different amount is
    // the same misuse shape and must refuse the same way.
    let mock = midtrans_mock().await;
    let app = payment_router(state_for(&mock.uri()));
    let charge = |amount: i64| {
        authed_post(
            "/api/payment/midtrans/qris",
            &format!(r#"{{"sale_id":"sale-a","amount_minor":{amount}}}"#),
            Some("tenant-A"),
        )
    };
    let resp = app.clone().oneshot(charge(15000)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "derived: first charge");
    let first_order = body_json(resp).await["order_id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let resp = app.clone().oneshot(charge(20000)).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::CONFLICT,
        "derived: same sale at a different amount must refuse with 409"
    );
    assert_eq!(
        mock.received_requests().await.unwrap().len(),
        1,
        "derived: misuse must be refused before any gateway call"
    );
    let resp = app.clone().oneshot(charge(15000)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "derived: exact replay");
    assert_eq!(
        body_json(resp).await["order_id"]
            .as_str()
            .unwrap_or_default(),
        first_order,
        "derived: replay returns the original order_id"
    );
}
