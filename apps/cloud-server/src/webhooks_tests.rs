use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serial_test::serial;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Mutex;
use tower::ServiceExt;

/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

fn fresh_db() -> rusqlite::Connection {
    kasirmu_core::migrations::fresh_db()
}

fn test_state() -> CloudServerState {
    CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: crate::HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    }
}

fn test_state_with_stripe(secret: &str) -> CloudServerState {
    CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: crate::HealthDepthCache::default(),
        stripe_webhook_secret: Some(secret.to_owned()),
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: vec!["price_pro_test".to_owned()],
    }
}

fn test_state_with_square(secret: &str, url: &str) -> CloudServerState {
    CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
        started_at: Instant::now(),
        health_depth_cache: crate::HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: Some(secret.to_owned()),
        square_webhook_url: Some(url.to_owned()),
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    }
}

fn test_router() -> Router {
    let state = test_state();
    webhooks_router(state)
}

/// Seed a payment with a specific gateway_reference so the webhook
/// handler can look up the sale.
fn seed_payment(conn: &rusqlite::Connection, gateway_ref: &str, sale_id: &str) {
    // First seed a sale
    conn.execute(
        "INSERT OR IGNORE INTO sales (id, total_minor, currency, line_count, status, created_at)
         VALUES (?1, 1000, 'USD', 1, 'pending', '2026-07-01T00:00:00Z')",
        params![sale_id],
    )
    .ok();

    // No `INSERT OR IGNORE` here, deliberately. It used to be an OR IGNORE,
    // which turned a stale fixture into a SILENT no-op: this row wrote
    // gateway_status = 'requires_capture' — an invalid value once
    // 20261017 added the CHECK — so the insert was swallowed, the payments
    // table stayed empty, and every test built on this helper failed with a
    // misleading 404 "no sale found" rather than naming the real cause.
    // A plain INSERT fails loudly on the next such drift.
    //
    // 'authorized' is the ADR-64 D4 value for a gateway-authorised,
    // not-yet-settled tender, which is what this fixture models.
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency,
                                          gateway_reference, gateway_status, created_at)
         VALUES (?1, ?2, 'card', 1000, 'USD', ?3, 'authorized', '2026-07-01T00:00:00Z')",
        params![uuid::Uuid::now_v7().to_string(), sale_id, gateway_ref],
    )
    .unwrap();
}

/// Build a valid Stripe signature for the given payload and secret.
///
/// Uses the CURRENT unix timestamp: the verifier enforces a ±5 minute
/// freshness window (CS-2 fix), so a fixed historical timestamp would be
/// rejected as stale.
fn stripe_signature(payload: &[u8], secret: &str) -> String {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .to_string();
    let mut signed_bytes = Vec::with_capacity(timestamp.len() + 1 + payload.len());
    signed_bytes.extend_from_slice(timestamp.as_bytes());
    signed_bytes.push(b'.');
    signed_bytes.extend_from_slice(payload);

    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(&signed_bytes);
    let expected = hex::encode(mac.finalize().into_bytes());
    format!("t={timestamp},v1={expected}")
}

/// Build a Square signature the documented way: base64(HMAC-SHA256(
/// notification_url + raw_body)) — no separators, no timestamp in the
/// preimage. Hand-rolled base64: cloud-server has no base64 dependency.
fn square_signature(payload: &[u8], url: &str, secret: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(url.as_bytes());
    mac.update(payload);
    let bytes = mac.finalize().into_bytes();
    let mut out = String::default();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(ALPHABET[(b[0] >> 2) as usize] as char);
        out.push(ALPHABET[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(b[2] & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

// ── Stripe signature verification ─────────────────────────────

#[test]
fn verify_stripe_signature_valid() {
    let secret = "whsec_test_secret_key_12345";
    let payload = b"{\"type\":\"payment_intent.succeeded\"}";
    let header = stripe_signature(payload, secret);
    assert!(verify_stripe_signature(payload, &header, secret));
}

#[test]
fn verify_stripe_signature_accepts_any_v1_during_secret_rotation() {
    // Rolling the endpoint secret: Stripe keeps the old secret active
    // alongside the new one and sends one `v1` per active secret.
    // Verification must accept when ANY `v1` matches the configured
    // secret, in either order -- keeping only the last `v1` 401s every
    // genuine delivery (paid sale never finalises, plan never moves)
    // for whichever secret's signature is not last, and retries carry
    // the same shape so they never recover inside the window.
    let payload = b"{\"type\":\"payment_intent.succeeded\"}";
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let sign = |secret: &str| {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}.").as_bytes());
        mac.update(payload);
        hex::encode(mac.finalize().into_bytes())
    };
    let old_sig = sign("whsec_old_secret");
    let new_sig = sign("whsec_new_secret");
    for (header, secret) in [
        (
            format!("t={ts},v1={old_sig},v1={new_sig}"),
            "whsec_old_secret",
        ),
        (
            format!("t={ts},v1={old_sig},v1={new_sig}"),
            "whsec_new_secret",
        ),
        (
            format!("t={ts},v1={new_sig},v1={old_sig}"),
            "whsec_old_secret",
        ),
        (
            format!("t={ts},v1={new_sig},v1={old_sig}"),
            "whsec_new_secret",
        ),
        // A malformed sibling must not veto the matching signature.
        (format!("t={ts},v1=nothex,v1={old_sig}"), "whsec_old_secret"),
    ] {
        assert!(
            verify_stripe_signature(payload, &header, secret),
            "any matching v1 must verify: {header} with {secret}"
        );
    }
    // Neither signature matching the configured secret still refuses.
    let header = format!("t={ts},v1={old_sig},v1={new_sig}");
    assert!(!verify_stripe_signature(
        payload,
        &header,
        "whsec_third_secret"
    ));
}

#[test]
fn verify_stripe_signature_invalid() {
    let secret = "whsec_test_secret_key_12345";
    let payload = b"{\"type\":\"payment_intent.succeeded\"}";
    let header = "t=1719000000,v1=invalid_signature_hex";
    assert!(!verify_stripe_signature(payload, header, secret));
}

#[test]
fn verify_stripe_signature_wrong_secret() {
    let secret = "whsec_correct_secret";
    let wrong_secret = "whsec_wrong_secret";
    let payload = b"test_payload";
    let header = stripe_signature(payload, secret);
    assert!(!verify_stripe_signature(payload, &header, wrong_secret));
}

#[test]
fn verify_stripe_signature_malformed_header() {
    let secret = "whsec_test";
    assert!(!verify_stripe_signature(
        b"{}",
        "not-a-valid-header",
        secret
    ));
    assert!(!verify_stripe_signature(b"{}", "v1=abc123", secret));
    assert!(!verify_stripe_signature(b"{}", "t=123", secret));
    assert!(!verify_stripe_signature(b"{}", "", secret));
}

#[test]
fn verify_stripe_signature_refuses_duplicate_timestamp_keys() {
    // Stripe duplicates `v1` during secret rotation, never `t`: the
    // header carries exactly one timestamp, and it is both the
    // freshness input and part of the signed preimage. A second `t=`
    // makes the header ambiguous -- which timestamp did the signer
    // mean, and which one would another verifier (or a log/replay
    // check) read? Last-wins silently picks one, so a header whose
    // LAST `t` is fresh and correctly signed verifies even though it
    // also carries a stale first `t`. Refuse the ambiguity outright,
    // in either order and even when both copies agree; the genuine
    // single-`t` header (with rotation `v1` siblings) still verifies.
    let secret = "whsec_dup_t";
    let payload = b"{\"id\":\"evt_dup_t\"}";
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let sign = |ts: i64| {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}.").as_bytes());
        mac.update(payload);
        hex::encode(mac.finalize().into_bytes())
    };
    let fresh_sig = sign(now);
    // Control: the same signature under a single fresh `t` verifies.
    assert!(verify_stripe_signature(
        payload,
        &format!("t={now},v1={fresh_sig}"),
        secret
    ));
    for header in [
        // Stale first, fresh (signed) last: last-wins accepted this.
        format!("t={},t={now},v1={fresh_sig}", now - 3600),
        // Fresh (signed) first, stale last.
        format!("t={now},t={},v1={fresh_sig}", now - 3600),
        // Both copies identical and correctly signed: still ambiguous
        // as a shape Stripe never sends.
        format!("t={now},t={now},v1={fresh_sig}"),
        // A later unparseable `t` must not be ignored either.
        format!("t={now},v1={fresh_sig},t=oops"),
    ] {
        assert!(
            !verify_stripe_signature(payload, &header, secret),
            "duplicate t must refuse: {header}"
        );
    }
}

#[test]
fn verify_stripe_signature_extreme_timestamps_refuse_without_panicking() {
    // The `t=` value is attacker-controlled and parsed before the HMAC
    // check, so an extreme timestamp must be an ordinary freshness
    // refusal (401), never an arithmetic panic in the handler. The
    // workspace release profile sets overflow-checks = true, so
    // `(now - i64::MIN).abs()` panicked instead of refusing.
    let secret = "whsec_test";
    for ts in [i64::MIN, i64::MIN + 1, i64::MAX] {
        let header = format!("t={ts},v1=00");
        assert!(
            !verify_stripe_signature(b"{}", &header, secret),
            "extreme timestamp {ts} must refuse, not panic or verify"
        );
    }
}

#[test]
fn stripe_freshness_window_is_five_minutes_not_an_hour() {
    // The signed stale/future pin in the refusal matrix sits at
    // ±3600 s, so widening the window from 300 s to anything under an
    // hour would survive it (the Square twin already pins ±600). A
    // correctly signed delivery ten minutes out in either direction
    // must refuse; four minutes still verifies. Malformed timestamp
    // spellings refuse too: a digit string too large for i64 and a
    // decimal `t` are not timestamps Stripe sent, whatever `v1` says.
    let secret = "whsec_window";
    let payload = b"{\"id\":\"evt_window\"}";
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let signed_header = |ts: i64| {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}.").as_bytes());
        mac.update(payload);
        format!("t={ts},v1={}", hex::encode(mac.finalize().into_bytes()))
    };
    for offset_secs in [-600i64, 600] {
        assert!(
            !verify_stripe_signature(payload, &signed_header(now + offset_secs), secret),
            "signed offset {offset_secs}s must refuse"
        );
    }
    for offset_secs in [-240i64, 240] {
        assert!(
            verify_stripe_signature(payload, &signed_header(now + offset_secs), secret),
            "signed offset {offset_secs}s must verify"
        );
    }
    let good_v1 = signed_header(now).split("v1=").nth(1).unwrap().to_owned();
    for header in [
        format!("t={},v1={good_v1}", "9".repeat(40)),
        format!("t={now}.5,v1={good_v1}"),
        format!("t={now}e3,v1={good_v1}"),
    ] {
        assert!(
            !verify_stripe_signature(payload, &header, secret),
            "malformed timestamp must refuse: {header}"
        );
    }
}

// ── Square signature verification ─────────────────────────────

#[test]
fn verify_square_signature_valid() {
    let secret = "sq0csp-test-signature-key";
    let payload = b"{\"merchant_id\":\"m_001\",\"type\":\"payment.updated\"}";
    let url = "https://example.com/api/webhooks/square";
    // Must be fresh: Square now enforces the same ±300 s window as Stripe
    // (CLOUD-SQUARE-WEBHOOK-NO-FRESHNESS-01), so a hard-coded date would expire
    // this test the day the fix landed.
    let timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    let expected = square_signature(payload, url, secret);

    assert!(verify_square_signature(
        payload, &expected, url, secret, &timestamp
    ));
}

#[test]
fn verify_square_signature_rejects_a_stale_timestamp() {
    // CLOUD-SQUARE-WEBHOOK-NO-FRESHNESS-01. Square signs `<url>.<body>.<timestamp>`
    // and the timestamp was only ever an HMAC preimage component - never compared to
    // now. A captured delivery was therefore a forever-valid bearer request; the
    // Stripe twin has rejected |Δts| > 300 since CS-2, and the dedup row is written
    // AFTER the side effect, so a delivery that 5xx'd in between is replayable.
    let secret = "sq0csp-test-signature-key";
    let payload = b"{\"merchant_id\":\"m_001\",\"type\":\"payment.updated\"}";
    let url = "https://example.com/api/webhooks/square";
    // A signature that is CORRECT for this timestamp — only its age is wrong.
    let timestamp = "2020-01-01T00:00:00Z";
    let expected = square_signature(payload, url, secret);

    assert!(
        !verify_square_signature(payload, &expected, url, secret, timestamp),
        "a year-old Square delivery must not verify"
    );
}

#[test]
fn verify_square_signature_accepts_a_fresh_timestamp() {
    let secret = "sq0csp-test-signature-key";
    let payload = b"{}";
    let url = "https://example.com/api/webhooks/square";
    let timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let expected = square_signature(payload, url, secret);
    assert!(verify_square_signature(
        payload, &expected, url, secret, &timestamp
    ));
}

#[test]
fn verify_square_signature_invalid() {
    let secret = "sq0csp-test-key";
    assert!(!verify_square_signature(
        b"{}",
        "invalid_signature",
        "https://example.com",
        secret,
        "2026-07-01T12:00:00Z"
    ));
}

// ── Stripe payment ID extraction ──────────────────────────────

#[test]
fn extract_stripe_payment_id_from_intent() {
    let obj = serde_json::json!({
        "id": "pi_3NcdefghIJklmnOPQRSTUvwx",
        "amount": 1000,
        "status": "succeeded"
    });
    assert_eq!(
        extract_stripe_payment_id(&obj).unwrap(),
        "pi_3NcdefghIJklmnOPQRSTUvwx"
    );
}

#[test]
fn extract_stripe_payment_id_from_charge() {
    let obj = serde_json::json!({
        "id": "ch_3NcdefghIJklmnOPQRSTUvwx",
        "payment_intent": "pi_3NcdefghIJklmnOPQRSTUvwx",
        "amount": 1000,
    });
    assert_eq!(
        extract_stripe_payment_id(&obj).unwrap(),
        "pi_3NcdefghIJklmnOPQRSTUvwx"
    );
}

#[test]
fn extract_stripe_payment_id_non_stripe_id() {
    let obj = serde_json::json!({"id": "evt_001"});
    assert!(extract_stripe_payment_id(&obj).is_none());
}

#[test]
fn extract_stripe_payment_id_no_payment_intent() {
    let obj = serde_json::json!({"id": "ch_001"});
    assert!(extract_stripe_payment_id(&obj).is_none());
}

// ── Sale lookup ───────────────────────────────────────────────

#[tokio::test]
async fn lookup_sale_by_gateway_ref_found() {
    let state = test_state();
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_test_123", "sale-001");
    }
    let (sale_id, tenant_id, amount_minor, currency) =
        lookup_sale_by_gateway_reference(&state, "pi_test_123")
            .await
            .unwrap();
    assert_eq!(sale_id, "sale-001");
    assert_eq!(
        tenant_id, "default",
        "unscoped seeded sale belongs to default"
    );
    assert_eq!(amount_minor, 1000);
    assert_eq!(currency, "USD");
}

#[tokio::test]
async fn lookup_sale_by_gateway_ref_not_found() {
    let state = test_state();
    let result = lookup_sale_by_gateway_reference(&state, "pi_nonexistent").await;
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().0, StatusCode::NOT_FOUND);
}

/// A failed read is NOT a missing sale. The pair with the test above is the rule:
/// the 404 above is the honest answer to "we looked and there is nothing", and it
/// must not also cover "we could not look".
///
/// **What the caller does with the answer.** Both webhook handlers treat this
/// function's error as terminal and return it to the sender, so collapsing the two
/// told Stripe or Square that a payment it had confirmed belongs to no sale we know
/// of, when the truth was a broken table, a column mismatch or a locked database. The
/// paid-for sale is then never finalised, and nothing anywhere reports a fault. A
/// 500 is retryable by the sender; a 404 is a promise that we will never change our
/// mind.
#[tokio::test]
async fn a_failed_sale_lookup_is_a_500_not_a_404() {
    let state = test_state();
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_broken", "sale-broken");
        // The mapping exists, so "no sale found" is not available as an answer.
        conn.execute("DROP TABLE payments", [])
            .expect("drop payments");
    }

    let (status, message) = lookup_sale_by_gateway_reference(&state, "pi_broken")
        .await
        .expect_err("a failed read must not be reported as a missing sale");
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "the sender must see a retryable failure, not a permanent 404"
    );
    assert!(
        message.contains("failed to read the gateway reference mapping"),
        "the message must say the READ failed, so an operator reading the webhook
        log knows to look at the database: got {message:?}"
    );
}

// ── Webhook endpoint integration ──────────────────────────────

#[tokio::test]
async fn stripe_webhook_missing_signature_returns_400() {
    let app = test_router();
    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"type":"payment_intent.succeeded","data":{"object":{"id":"pi_test","amount":1000}}}"#))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn stripe_webhook_invalid_signature_returns_401() {
    let state = test_state_with_stripe("whsec_test_secret");
    let app = webhooks_router(state);
    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .header("Stripe-Signature", "t=1719000000,v1=invalid_sig")
        .body(Body::from(r#"{"type":"payment_intent.succeeded","data":{"object":{"id":"pi_test","amount":1000}}}"#))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn stripe_webhook_valid_signature_happy_path() {
    let secret = "whsec_test_webhook_secret_123";

    let state = test_state_with_stripe(secret);
    let sale_id = "sale-webhook-001";
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_3NcdefghIJklmnOPQRSTUvwx", sale_id);
    }

    let app = webhooks_router(state.clone());

    let payload = br#"{"id":"evt_test_happy","type":"payment_intent.succeeded","data":{"object":{"id":"pi_3NcdefghIJklmnOPQRSTUvwx","amount":1000,"amount_received":1000,"currency":"usd","status":"succeeded"}}}"#;
    let signature = stripe_signature(payload, secret);

    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .header("Stripe-Signature", &signature)
        .body(Body::from(payload.to_vec()))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["status"], "accepted");
    assert_eq!(json["sale_id"], sale_id);

    // Verify offline_queue item was created
    {
        let conn = state.db.lock().await;
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM offline_queue WHERE action = 'finalize_sale'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "should have enqueued one finalize_sale action");
    }
}

// ── Stripe payment-event allowlist (security audit Wave 1) ─────

async fn post_stripe_payment_object(
    state: &CloudServerState,
    event_id: &str,
    event_type: &str,
    object: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let secret = state.stripe_webhook_secret.clone().unwrap();
    let payload = serde_json::json!({
        "id": event_id,
        "type": event_type,
        "data": { "object": object },
    });
    let bytes = serde_json::to_vec(&payload).unwrap();
    let signature = stripe_signature(&bytes, &secret);
    let resp = webhooks_router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/stripe")
                .header("Content-Type", "application/json")
                .header("Stripe-Signature", &signature)
                .body(Body::from(bytes))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let json: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    (status, json)
}

async fn finalize_queue_count(state: &CloudServerState) -> i64 {
    let conn = state.db.lock().await;
    conn.query_row(
        "SELECT COUNT(*) FROM offline_queue WHERE action = 'finalize_sale'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn stripe_non_payment_events_never_finalize_a_sale() {
    // A signature authenticates the event; it does not mean "paid". Failure,
    // creation, cancellation and refund events carrying a pi_ id must be
    // acknowledged (200, so Stripe stops retrying) and enqueue nothing.
    let state = test_state_with_stripe("whsec_allowlist");
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_allowlist", "sale-allowlist");
    }
    for (i, event_type) in [
        "payment_intent.payment_failed",
        "payment_intent.created",
        "payment_intent.canceled",
        "charge.refunded",
        "charge.failed",
    ]
    .iter()
    .enumerate()
    {
        let (status, json) = post_stripe_payment_object(
            &state,
            &format!("evt_allowlist_{i}"),
            event_type,
            serde_json::json!({
                "id": "pi_allowlist", "amount": 1000,
                "currency": "usd", "status": "succeeded",
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{event_type} must be acknowledged");
        assert_eq!(json["status"], "ignored", "{event_type} must be ignored");
    }
    assert_eq!(
        finalize_queue_count(&state).await,
        0,
        "no non-payment event may enqueue finalize_sale"
    );
}

#[tokio::test]
async fn stripe_succeeded_event_with_unpaid_status_never_finalizes() {
    let state = test_state_with_stripe("whsec_status_gate");
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_status_gate", "sale-status-gate");
    }
    let (status, json) = post_stripe_payment_object(
        &state,
        "evt_status_gate",
        "payment_intent.succeeded",
        serde_json::json!({
            "id": "pi_status_gate", "amount": 1000,
            "currency": "usd", "status": "requires_payment_method",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ignored");
    assert_eq!(finalize_queue_count(&state).await, 0);
}

#[tokio::test]
async fn stripe_amount_or_currency_mismatch_never_finalizes() {
    let state = test_state_with_stripe("whsec_amount_gate");
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_amount_gate", "sale-amount-gate");
    }
    // Seeded payment row is 1000 USD.
    for (event_id, object) in [
        (
            "evt_amount_low",
            serde_json::json!({
                "id": "pi_amount_gate", "amount": 1, "amount_received": 1,
                "currency": "usd", "status": "succeeded",
            }),
        ),
        (
            "evt_currency_wrong",
            serde_json::json!({
                "id": "pi_amount_gate", "amount": 1000, "amount_received": 1000,
                "currency": "eur", "status": "succeeded",
            }),
        ),
    ] {
        let (status, json) =
            post_stripe_payment_object(&state, event_id, "payment_intent.succeeded", object).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json["status"], "ignored", "{event_id} must be ignored");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);
}

#[tokio::test]
async fn stripe_partial_capture_intent_never_finalizes_the_full_sale() {
    // A PaymentIntent's `amount` is the authorised total; the money
    // actually collected is `amount_received`. Kasirmu's own Stripe
    // driver creates manual-capture intents, so a partial capture
    // (operator/dashboard/API) reaches `succeeded` with
    // `amount_received` below `amount` -- the same hazard the
    // charge.captured arm already guards via `amount_captured`.
    // Reading `amount` here would finalise a sale that was only
    // part-paid; a missing `amount_received` must not default to the
    // authorised amount either.
    let state = test_state_with_stripe("whsec_pi_partial_capture");
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_partial_capture", "sale-pi-partial-capture");
    }
    // Seeded payment row is 1000 USD.
    for (event_id, object) in [
        (
            "evt_pi_partial",
            serde_json::json!({
                "id": "pi_partial_capture", "amount": 1000,
                "amount_received": 400,
                "currency": "usd", "status": "succeeded",
            }),
        ),
        (
            "evt_pi_no_received",
            serde_json::json!({
                "id": "pi_partial_capture", "amount": 1000,
                "currency": "usd", "status": "succeeded",
            }),
        ),
    ] {
        let (status, json) =
            post_stripe_payment_object(&state, event_id, "payment_intent.succeeded", object).await;
        assert_eq!(status, StatusCode::OK, "{event_id} must be acknowledged");
        assert_eq!(json["status"], "ignored", "{event_id} must not finalise");
        assert_eq!(json["reason"], "amount_currency_mismatch");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);

    let full = serde_json::json!({
        "id": "pi_partial_capture", "amount": 1000, "amount_received": 1000,
        "currency": "usd", "status": "succeeded",
    });
    let (status, json) =
        post_stripe_payment_object(&state, "evt_pi_full", "payment_intent.succeeded", full).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(json["sale_id"], "sale-pi-partial-capture");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

#[tokio::test]
async fn stripe_distinct_paid_events_for_one_sale_enqueue_one_finalize() {
    // One manual-capture payment produces TWO distinct paid events --
    // charge.captured and payment_intent.succeeded -- with different
    // event ids, so the event-id dedup gate cannot stop the second.
    // Finalize is a once-per-sale transition; a second queued row is
    // at best sync churn and, if it lands after a refund, a false
    // Conflict dead-letter on the terminal. The Midtrans ledger gate
    // already gives that provider this guarantee; Stripe (and Square
    // created+updated, sharing the enqueue) must match.
    let state = test_state_with_stripe("whsec_distinct_paid_events");
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_distinct_paid", "sale-distinct-paid");
        seed_payment(&conn, "pi_distinct_other", "sale-distinct-other");
    }
    let charge = serde_json::json!({
        "id": "ch_distinct_paid", "payment_intent": "pi_distinct_paid",
        "captured": true, "amount_captured": 1000,
        "currency": "usd", "status": "succeeded",
    });
    let (status, json) =
        post_stripe_payment_object(&state, "evt_charge_captured", "charge.captured", charge).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(finalize_queue_count(&state).await, 1);

    let intent = serde_json::json!({
        "id": "pi_distinct_paid", "amount": 1000, "amount_received": 1000,
        "currency": "usd", "status": "succeeded",
    });
    let (status, json) = post_stripe_payment_object(
        &state,
        "evt_intent_succeeded",
        "payment_intent.succeeded",
        intent,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the twin event is acknowledged");
    assert_eq!(json["status"], "accepted");
    assert_eq!(
        finalize_queue_count(&state).await,
        1,
        "a distinct paid event for the same sale must not queue a second finalize"
    );

    // The dedup is per sale, never a blanket finalize suppressor.
    let other = serde_json::json!({
        "id": "pi_distinct_other", "amount": 1000, "amount_received": 1000,
        "currency": "usd", "status": "succeeded",
    });
    let (status, json) = post_stripe_payment_object(
        &state,
        "evt_other_succeeded",
        "payment_intent.succeeded",
        other,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(finalize_queue_count(&state).await, 2);
}

// ── Subscription lifecycle → tenant plan (ADR sync-plan-gating) ──

/// Send a signed Stripe subscription event through the router, stamped
/// with a monotonically increasing `created` (Stripe stamps every real
/// event; the handler refuses undated subscription events). The counter
/// keeps successive events in one test in creation order, so the
/// watermark guard sees the sequence the test intends.
async fn post_stripe_subscription(
    state: &CloudServerState,
    event_type: &str,
    object: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    static NEXT_CREATED: std::sync::atomic::AtomicI64 =
        std::sync::atomic::AtomicI64::new(1_700_000_000);
    let created = NEXT_CREATED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    post_stripe_subscription_at(state, event_type, created, object).await
}

/// Send a signed Stripe subscription event with an explicit event
/// `created` epoch second, as Stripe stamps every real event. Ordering
/// tests use this to deliver events out of creation order.
async fn post_stripe_subscription_at(
    state: &CloudServerState,
    event_type: &str,
    created: i64,
    object: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    post_stripe_subscription_maybe_at(state, event_type, Some(created), object).await
}

/// Like [`post_stripe_subscription_at`], but `created: None` omits the
/// field from the payload entirely, as a malformed/synthetic delivery
/// would.
async fn post_stripe_subscription_maybe_at(
    state: &CloudServerState,
    event_type: &str,
    created: Option<i64>,
    object: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let app = webhooks_router(state.clone());
    let secret = state.stripe_webhook_secret.clone().unwrap();
    let mut payload = serde_json::json!({
        "id": format!("evt_test_{}", uuid::Uuid::now_v7()),
        "type": event_type,
        "data": { "object": object },
    });
    if let Some(created) = created {
        payload["created"] = serde_json::json!(created);
    }
    let bytes = serde_json::to_vec(&payload).unwrap();
    let signature = stripe_signature(&bytes, &secret);
    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .header("Stripe-Signature", &signature)
        .body(Body::from(bytes))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let status = resp.status();
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value =
        serde_json::from_slice(&body_bytes).unwrap_or_else(|_| serde_json::json!({}));
    (status, json)
}

fn tenant_plan(state: &CloudServerState, tenant_id: &str) -> Option<kasirmu_core::TenantPlan> {
    let conn = state.db.try_lock().unwrap();
    kasirmu_core::Store::new(&conn)
        .get_tenant_plan(tenant_id)
        .unwrap()
}

#[tokio::test]
async fn stale_subscription_events_never_move_the_plan_backwards() {
    // Stripe does not guarantee delivery order and retries failed
    // deliveries for days: a distinct older event (not a duplicate id,
    // so dedup cannot help) can arrive after a newer one. The older
    // event must not resurrect a cancelled tenant to Pro, nor downgrade
    // a tenant who has since resubscribed.
    let state = test_state_with_stripe("whsec_sub_test");
    {
        let conn = state.db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        store
            .set_tenant_plan("tenant-a", kasirmu_core::TenantPlan::Pro)
            .unwrap();
        store.set_stripe_customer("cus_123", "tenant-a").unwrap();
    }
    // Cancellation created at t=2000 lands first.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.deleted",
        2000,
        serde_json::json!({ "id": "sub_abc", "customer": "cus_123" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "free");
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Free)
    );

    // The earlier active update (t=1000) is redelivered late under a
    // fresh event id: it must not resurrect Pro.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.updated",
        1000,
        serde_json::json!({
            "id": "sub_abc",
            "customer": "cus_123",
            "status": "active",
            "metadata": { "tenant_id": "tenant-a" },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "stale events are acknowledged");
    assert_eq!(json["plan"], "unchanged");
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Free),
        "a stale active event must not resurrect a cancelled tenant"
    );

    // A genuine resubscribe (t=3000) still grants.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.created",
        3000,
        serde_json::json!({
            "id": "sub_xyz",
            "customer": "cus_123",
            "status": "active",
            "metadata": { "tenant_id": "tenant-a" },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "pro");

    // The old cancellation redelivered after the resubscribe (t=2500,
    // fresh event id) must not downgrade the paying tenant.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.deleted",
        2500,
        serde_json::json!({ "id": "sub_abc", "customer": "cus_123" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "unchanged");
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Pro),
        "a stale cancellation must not downgrade a resubscribed tenant"
    );
}

#[tokio::test]
async fn subscription_event_without_created_must_not_bypass_the_watermark() {
    // Stripe stamps every real event with `created`; it is the ordering
    // key the watermark guard compares. A delivery without it has no
    // provable position in the lifecycle order, so applying it would
    // let an undated grant resurrect a cancelled tenant (and an undated
    // cancellation downgrade a resubscribed one) past the guard. The
    // Square twin refuses a missing `created_at` outright; refuse here
    // too, before any plan or mapping write.
    let state = test_state_with_stripe("whsec_sub_test");
    {
        let conn = state.db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        store
            .set_tenant_plan("tenant-a", kasirmu_core::TenantPlan::Pro)
            .unwrap();
        store.set_stripe_customer("cus_123", "tenant-a").unwrap();
    }
    // Cancellation created at t=2000 lands first and sets the watermark.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.deleted",
        2000,
        serde_json::json!({ "id": "sub_abc", "customer": "cus_123" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "free");

    // An undated active grant must not resurrect Pro.
    let (status, _) = post_stripe_subscription_maybe_at(
        &state,
        "customer.subscription.updated",
        None,
        serde_json::json!({
            "id": "sub_abc",
            "customer": "cus_123",
            "status": "active",
            "metadata": { "tenant_id": "tenant-a" },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a subscription event without created must be refused"
    );
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Free),
        "an undated grant must not resurrect a cancelled tenant"
    );
}

#[tokio::test]
async fn extreme_created_must_not_poison_the_watermark() {
    // A plan-changing event stamped in the far future would advance the
    // watermark past every genuine event that follows, freezing the
    // tenant's plan forever (later grants and cancellations all read as
    // stale). A non-positive stamp is equally impossible from Stripe.
    // Both must refuse without touching the plan or the watermark.
    let state = test_state_with_stripe("whsec_sub_test");
    for created in [0, i64::MIN] {
        let (status, _) = post_stripe_subscription_at(
            &state,
            "customer.subscription.created",
            created,
            serde_json::json!({
                "id": "sub_early",
                "customer": "cus_early",
                "status": "active",
                "metadata": { "tenant_id": "tenant-early" },
                "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
            }),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "created={created} must be refused"
        );
        assert_eq!(tenant_plan(&state, "tenant-early"), None);
    }

    {
        let conn = state.db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        store
            .set_tenant_plan("tenant-a", kasirmu_core::TenantPlan::Pro)
            .unwrap();
        store.set_stripe_customer("cus_123", "tenant-a").unwrap();
    }
    let (status, _) = post_stripe_subscription_at(
        &state,
        "customer.subscription.deleted",
        i64::MAX,
        serde_json::json!({ "id": "sub_abc", "customer": "cus_123" }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a far-future created must be refused"
    );
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Pro),
        "the refused event must not move the plan"
    );

    // The genuine cancellation still lands: the watermark was not
    // poisoned to i64::MAX.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.deleted",
        2000,
        serde_json::json!({ "id": "sub_abc", "customer": "cus_123" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "free");
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Free)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_subscription_events_never_regress_plan_or_watermark() {
    // Fully concurrent deliveries of an older grant (t=1000) and a newer
    // cancellation (t=2000) for the same tenant: whichever handler runs
    // first, the settled state must be the newer event's -- plan Free
    // and watermark 2000:free. A check-then-write watermark lets both
    // handlers pass the stale check before either writes, so the older
    // grant can land last, resurrecting Pro and regressing the
    // watermark to 1000:pro (which then also admits other stale
    // events). Many tenants race at once so the interleaving is
    // exercised, but the asserted outcome is order-independent.
    let state = test_state_with_stripe("whsec_sub_test");
    let mut joins = Vec::new();
    for i in 0..32 {
        let tenant = format!("tenant-race-{i}");
        let customer = format!("cus_race_{i}");
        {
            // `lock().await`, not `try_lock`: earlier pairs are
            // already racing on this connection while later tenants
            // are seeded.
            let conn = state.db.lock().await;
            let store = kasirmu_core::Store::new(&conn);
            store
                .set_tenant_plan(&tenant, kasirmu_core::TenantPlan::Pro)
                .unwrap();
            store.set_stripe_customer(&customer, &tenant).unwrap();
        }
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        let grant_state = state.clone();
        let grant_barrier = Arc::clone(&barrier);
        let grant_tenant = tenant.clone();
        let grant_customer = customer.clone();
        joins.push(tokio::spawn(async move {
            grant_barrier.wait().await;
            post_stripe_subscription_at(
                &grant_state,
                "customer.subscription.updated",
                1000,
                serde_json::json!({
                    "id": "sub_race",
                    "customer": grant_customer,
                    "status": "active",
                    "metadata": { "tenant_id": grant_tenant },
                    "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
                }),
            )
            .await
        }));
        let cancel_state = state.clone();
        joins.push(tokio::spawn(async move {
            barrier.wait().await;
            post_stripe_subscription_at(
                &cancel_state,
                "customer.subscription.deleted",
                2000,
                serde_json::json!({
                    "id": "sub_race",
                    "customer": customer,
                    "metadata": { "tenant_id": tenant },
                }),
            )
            .await
        }));
    }
    for join in joins {
        let (status, _) = join.await.unwrap();
        assert_eq!(status, StatusCode::OK);
    }
    for i in 0..32 {
        let tenant = format!("tenant-race-{i}");
        assert_eq!(
            tenant_plan(&state, &tenant),
            Some(kasirmu_core::TenantPlan::Free),
            "{tenant}: the newer cancellation must win a concurrent delivery"
        );
        let conn = state.db.try_lock().unwrap();
        let watermark: Option<String> = conn
            .query_row(
                "SELECT event_type FROM processed_webhooks WHERE event_id = ?1",
                rusqlite::params![format!("stripe-subscription-watermark:{tenant}")],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            watermark.as_deref(),
            Some("2000:free"),
            "{tenant}: the watermark must never regress to the older grant"
        );
    }
}

#[tokio::test]
async fn subscription_watermark_claim_is_atomic_and_fail_closed() {
    // The claim matrix behind the concurrent-delivery guarantee,
    // pinned deterministically at the seam: a claim wins only over
    // an older watermark, a same-second grant it downgrades, or its
    // own identical stamp (a retry after a post-claim failure). A
    // corrupt watermark refuses with a 500, never a silent stale
    // acknowledgement and never an overwrite.
    let state = test_state_with_stripe("whsec_sub_test");
    use kasirmu_core::TenantPlan::{Free, Pro};
    assert!(
        claim_subscription_watermark(&state, "tenant-a", 2000, Free)
            .await
            .unwrap()
    );
    assert!(
        !claim_subscription_watermark(&state, "tenant-a", 1000, Pro)
            .await
            .unwrap()
    );
    assert!(
        !claim_subscription_watermark(&state, "tenant-a", 2000, Pro)
            .await
            .unwrap(),
        "a same-second grant must not override the cancellation"
    );
    assert!(
        claim_subscription_watermark(&state, "tenant-a", 2000, Free)
            .await
            .unwrap()
    );
    assert!(
        claim_subscription_watermark(&state, "tenant-a", 3000, Pro)
            .await
            .unwrap()
    );
    assert!(
        claim_subscription_watermark(&state, "tenant-a", 3000, Pro)
            .await
            .unwrap(),
        "an identical re-claim is the post-claim-failure retry path"
    );
    assert!(
        claim_subscription_watermark(&state, "tenant-a", 3000, Free)
            .await
            .unwrap()
    );
    assert_eq!(
        read_subscription_watermark(&state, "tenant-a")
            .await
            .unwrap(),
        Some((3000, Free))
    );

    for corrupt in ["banana", "2000:banana", "99999999999999999999:pro"] {
        {
            let conn = state.db.try_lock().unwrap();
            conn.execute(
                "INSERT INTO processed_webhooks (event_id, provider, event_type) \
                 VALUES ('stripe-subscription-watermark:tenant-corrupt', 'stripe', ?1) \
                 ON CONFLICT(event_id) DO UPDATE SET event_type = excluded.event_type",
                rusqlite::params![corrupt],
            )
            .unwrap();
        }
        let err = claim_subscription_watermark(&state, "tenant-corrupt", 4000, Pro)
            .await
            .unwrap_err();
        assert_eq!(err.0, StatusCode::INTERNAL_SERVER_ERROR, "{corrupt}");
    }

    // Reconcile pin: an older handler whose plan write landed after
    // a newer claim must repair the plan to the watermark's, not
    // acknowledge its own stale write.
    {
        let conn = state.db.try_lock().unwrap();
        kasirmu_core::Store::new(&conn)
            .set_tenant_plan("tenant-a", Pro)
            .unwrap();
    }
    reconcile_plan_with_watermark(&state, "tenant-a", 1000, Pro)
        .await
        .unwrap();
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(Free),
        "reconcile must settle on the watermark plan (3000:free)"
    );

    // Behavioural retry: the watermark already names this grant (a
    // first attempt claimed it, then failed before the plan landed),
    // so the redelivery must still apply the plan.
    {
        let conn = state.db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        store.set_tenant_plan("tenant-retry", Free).unwrap();
        store
            .set_stripe_customer("cus_retry", "tenant-retry")
            .unwrap();
        conn.execute(
            "INSERT INTO processed_webhooks (event_id, provider, event_type) \
             VALUES ('stripe-subscription-watermark:tenant-retry', 'stripe', '2000:pro')",
            [],
        )
        .unwrap();
    }
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.updated",
        2000,
        serde_json::json!({
            "id": "sub_retry",
            "customer": "cus_retry",
            "status": "active",
            "metadata": { "tenant_id": "tenant-retry" },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "pro");
    assert_eq!(tenant_plan(&state, "tenant-retry"), Some(Pro));
}

#[tokio::test]
async fn stale_subscription_event_must_not_rewrite_the_customer_mapping() {
    // The ordering guard refuses a stale event's PLAN change, but the
    // customer->tenant mapping is written during tenant resolution,
    // before that guard runs. A distinct older event for the previous
    // tenant, delivered after the Stripe customer was reassigned to a
    // new tenant, must not remap the customer back: every later
    // customer-only event (invoice.paid, subscription.deleted) would
    // then grant or downgrade the wrong tenant.
    let state = test_state_with_stripe("whsec_sub_test");
    {
        let conn = state.db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        store
            .set_tenant_plan("tenant-a", kasirmu_core::TenantPlan::Pro)
            .unwrap();
        store.set_stripe_customer("cus_123", "tenant-a").unwrap();
    }
    // Tenant A's subscription is deleted at t=2000.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.deleted",
        2000,
        serde_json::json!({ "id": "sub_abc", "customer": "cus_123" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "free");

    // The same Stripe customer is reassigned: tenant B subscribes at
    // t=3000, which records the mapping for tenant B and grants Pro.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.created",
        3000,
        serde_json::json!({
            "id": "sub_xyz",
            "customer": "cus_123",
            "status": "active",
            "metadata": { "tenant_id": "tenant-b" },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "pro");
    assert_eq!(
        tenant_plan(&state, "tenant-b"),
        Some(kasirmu_core::TenantPlan::Pro)
    );

    // A distinct tenant-A event created at t=1000 arrives late. Its
    // plan change is stale and refused; its mapping write must be
    // refused with it.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.updated",
        1000,
        serde_json::json!({
            "id": "sub_abc",
            "customer": "cus_123",
            "status": "active",
            "metadata": { "tenant_id": "tenant-a" },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "stale events are acknowledged");
    assert_eq!(json["plan"], "unchanged");
    {
        let conn = state.db.try_lock().unwrap();
        assert_eq!(
            kasirmu_core::Store::new(&conn)
                .get_tenant_for_stripe_customer("cus_123")
                .unwrap()
                .as_deref(),
            Some("tenant-b"),
            "a stale event must not remap the customer to the old tenant"
        );
    }

    // A later customer-only deletion therefore still lands on tenant B.
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.deleted",
        4000,
        serde_json::json!({ "id": "sub_xyz", "customer": "cus_123" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["tenant_id"], "tenant-b");
    assert_eq!(json["plan"], "free");
    assert_eq!(
        tenant_plan(&state, "tenant-b"),
        Some(kasirmu_core::TenantPlan::Free)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn customer_mapping_never_regresses_to_an_older_tenant_event() {
    // The plan watermark is per tenant, so it cannot order events for
    // DIFFERENT tenants naming the same Stripe customer: tenant B's
    // subscription (t=3000) records cus_shared -> tenant-b, then a
    // late-delivered tenant-A event created at t=1000 -- the first
    // plan event tenant A has ever had, so its own watermark admits
    // it -- must not remap the customer back to tenant A. Without a
    // per-customer ordering claim the unconditional mapping upsert
    // lands last and every later customer-only event grants or
    // downgrades the wrong tenant. The same holds when the two
    // deliveries race concurrently: the settled mapping is the
    // newest event's tenant whichever handler runs first.
    let state = test_state_with_stripe("whsec_sub_test");
    fn grant(tenant: &str) -> serde_json::Value {
        serde_json::json!({
            "id": "sub_shared",
            "customer": "cus_shared",
            "status": "active",
            "metadata": { "tenant_id": tenant },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        })
    }
    let grant_b = grant("tenant-b");
    let (status, _) =
        post_stripe_subscription_at(&state, "customer.subscription.created", 3000, grant_b).await;
    assert_eq!(status, StatusCode::OK);
    let grant_a = grant("tenant-a");
    let (status, _) =
        post_stripe_subscription_at(&state, "customer.subscription.created", 1000, grant_a).await;
    assert_eq!(status, StatusCode::OK);
    // An unchanged-plan event for tenant A newer than its own
    // watermark but older than tenant B's mapping claim must not
    // remap either.
    let (status, _) = post_stripe_subscription_at(
        &state,
        "customer.subscription.updated",
        1500,
        serde_json::json!({
            "id": "sub_shared",
            "customer": "cus_shared",
            "status": "incomplete",
            "metadata": { "tenant_id": "tenant-a" },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    {
        let conn = state.db.try_lock().unwrap();
        assert_eq!(
            kasirmu_core::Store::new(&conn)
                .get_tenant_for_stripe_customer("cus_shared")
                .unwrap()
                .as_deref(),
            Some("tenant-b"),
            "an older event for another tenant must not remap the customer"
        );
    }

    // Concurrent form: many customers, each raced by an older
    // tenant-A grant and a newer tenant-B grant released together.
    let mut joins = Vec::new();
    for i in 0..16 {
        let customer = format!("cus_shared_race_{i}");
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        for (tenant, created) in [("tenant-race-a", 1000), ("tenant-race-b", 3000)] {
            let race_state = state.clone();
            let race_barrier = Arc::clone(&barrier);
            let race_customer = customer.clone();
            joins.push(tokio::spawn(async move {
                race_barrier.wait().await;
                post_stripe_subscription_at(
                    &race_state,
                    "customer.subscription.created",
                    created,
                    serde_json::json!({
                        "id": "sub_shared_race",
                        "customer": race_customer,
                        "status": "active",
                        "metadata": { "tenant_id": tenant },
                        "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
                    }),
                )
                .await
            }));
        }
    }
    for join in joins {
        let (status, _) = join.await.unwrap();
        assert_eq!(status, StatusCode::OK);
    }
    let conn = state.db.lock().await;
    let store = kasirmu_core::Store::new(&conn);
    for i in 0..16 {
        assert_eq!(
            store
                .get_tenant_for_stripe_customer(&format!("cus_shared_race_{i}"))
                .unwrap()
                .as_deref(),
            Some("tenant-race-b"),
            "cus_shared_race_{i}: the newest event naming the customer must own the mapping"
        );
    }
}

#[tokio::test]
async fn customer_mapping_claim_is_atomic_and_fail_closed() {
    // The claim matrix behind the cross-tenant mapping guarantee,
    // pinned deterministically at the seam: a claim wins only over
    // an older stamp or its own identical stamp (the retry path); a
    // same-second claim naming a different tenant loses to the
    // first claim; a corrupt stamp refuses with a 500, never a
    // silent overwrite.
    let state = test_state_with_stripe("whsec_sub_test");
    assert!(
        claim_customer_mapping_watermark(&state, "cus_claim", "tenant-b", 3000)
            .await
            .unwrap()
    );
    assert!(
        !claim_customer_mapping_watermark(&state, "cus_claim", "tenant-a", 1000)
            .await
            .unwrap(),
        "an older event must not claim the mapping"
    );
    assert!(
        !claim_customer_mapping_watermark(&state, "cus_claim", "tenant-a", 3000)
            .await
            .unwrap(),
        "a same-second event naming another tenant loses to the first claim"
    );
    assert!(
        claim_customer_mapping_watermark(&state, "cus_claim", "tenant-b", 3000)
            .await
            .unwrap(),
        "an identical re-claim is the post-claim-failure retry path"
    );
    assert!(
        claim_customer_mapping_watermark(&state, "cus_claim", "tenant-c", 4000)
            .await
            .unwrap()
    );
    assert_eq!(
        read_customer_mapping_watermark(&state, "cus_claim")
            .await
            .unwrap(),
        Some((4000, "tenant-c".to_owned()))
    );

    for corrupt in ["banana", "3000:", ":tenant-a", "-5:tenant-a"] {
        {
            let conn = state.db.try_lock().unwrap();
            conn.execute(
                "INSERT INTO processed_webhooks (event_id, provider, event_type) \
                 VALUES (?1, 'stripe', ?2) \
                 ON CONFLICT(event_id) DO UPDATE SET event_type = excluded.event_type",
                rusqlite::params![customer_mapping_watermark_key("cus_corrupt"), corrupt],
            )
            .unwrap();
        }
        let err = claim_customer_mapping_watermark(&state, "cus_corrupt", "tenant-a", 5000)
            .await
            .unwrap_err();
        assert_eq!(err.0, StatusCode::INTERNAL_SERVER_ERROR, "{corrupt}");
    }
}

#[tokio::test]
async fn same_second_grant_does_not_override_a_cancellation() {
    // `created` is second-granular: an active update and a deletion can
    // share a timestamp, and delivery order between them is arbitrary.
    // The downgrade must win the tie; a grant needs a strictly newer
    // event.
    let state = test_state_with_stripe("whsec_sub_test");
    {
        let conn = state.db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        store
            .set_tenant_plan("tenant-a", kasirmu_core::TenantPlan::Pro)
            .unwrap();
        store.set_stripe_customer("cus_123", "tenant-a").unwrap();
    }
    let (status, _) = post_stripe_subscription_at(
        &state,
        "customer.subscription.deleted",
        2000,
        serde_json::json!({ "id": "sub_abc", "customer": "cus_123" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, json) = post_stripe_subscription_at(
        &state,
        "customer.subscription.updated",
        2000,
        serde_json::json!({
            "id": "sub_abc",
            "customer": "cus_123",
            "status": "active",
            "metadata": { "tenant_id": "tenant-a" },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "unchanged");
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Free),
        "a same-second active event must not override the cancellation"
    );
}

#[tokio::test]
async fn subscription_created_upgrades_tenant_to_pro() {
    let state = test_state_with_stripe("whsec_sub_test");
    let (status, json) = post_stripe_subscription(
        &state,
        "customer.subscription.created",
        serde_json::json!({
            "id": "sub_abc",
            "customer": "cus_123",
            "status": "active",
            "metadata": { "tenant_id": "tenant-a" },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(json["plan"], "pro");
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Pro),
        "paid subscription must upgrade the tenant's sync plan"
    );
}

#[tokio::test]
async fn subscription_created_records_customer_mapping() {
    let state = test_state_with_stripe("whsec_sub_test");
    post_stripe_subscription(
        &state,
        "customer.subscription.created",
        serde_json::json!({
            "id": "sub_abc",
            "customer": "cus_123",
            "status": "active",
            "metadata": { "tenant_id": "tenant-a" },
            "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    let conn = state.db.try_lock().unwrap();
    let tenant = kasirmu_core::Store::new(&conn)
        .get_tenant_for_stripe_customer("cus_123")
        .unwrap();
    assert_eq!(tenant, Some("tenant-a".to_string()));
}

#[tokio::test]
async fn subscription_deleted_downgrades_tenant_to_free_via_mapping() {
    let state = test_state_with_stripe("whsec_sub_test");
    // Seed: tenant-a is pro, and we know the customer mapping from the
    // original checkout (deleted events carry only the customer id).
    {
        let conn = state.db.try_lock().unwrap();
        let store = kasirmu_core::Store::new(&conn);
        store
            .set_tenant_plan("tenant-a", kasirmu_core::TenantPlan::Pro)
            .unwrap();
        store.set_stripe_customer("cus_123", "tenant-a").unwrap();
    }
    let (status, json) = post_stripe_subscription(
        &state,
        "customer.subscription.deleted",
        serde_json::json!({ "id": "sub_abc", "customer": "cus_123" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(json["plan"], "free");
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Free),
        "cancelled subscription must downgrade the tenant's sync plan"
    );
}

#[tokio::test]
async fn checkout_completed_alone_grants_nothing() {
    // Even a paid subscription checkout carries no expanded price, so it
    // cannot bind entitlement; the customer.subscription.created event
    // that follows is the grant path (covered above).
    let state = test_state_with_stripe("whsec_sub_test");
    let (status, json) = post_stripe_subscription(
        &state,
        "checkout.session.completed",
        serde_json::json!({
            "id": "cs_abc",
            "customer": "cus_456",
            "mode": "subscription",
            "payment_status": "paid",
            "subscription": "sub_abc",
            "metadata": { "tenant_id": "tenant-b" },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "unchanged");
    assert_eq!(tenant_plan(&state, "tenant-b"), None);
}

#[tokio::test]
async fn invoice_paid_renews_pro_via_customer_mapping() {
    let state = test_state_with_stripe("whsec_sub_test");
    {
        let conn = state.db.try_lock().unwrap();
        kasirmu_core::Store::new(&conn)
            .set_stripe_customer("cus_789", "tenant-c")
            .unwrap();
    }
    // invoice.paid carries only the customer id — resolve via mapping.
    let (status, json) = post_stripe_subscription(
        &state,
        "invoice.paid",
        serde_json::json!({
            "id": "in_abc", "customer": "cus_789", "subscription": "sub_abc",
            "status": "paid", "amount_paid": 9900, "currency": "usd",
            "lines": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "pro");
    assert_eq!(
        tenant_plan(&state, "tenant-c"),
        Some(kasirmu_core::TenantPlan::Pro)
    );
}

#[tokio::test]
async fn subscription_updated_canceled_downgrades_tenant() {
    let state = test_state_with_stripe("whsec_sub_test");
    {
        let conn = state.db.try_lock().unwrap();
        kasirmu_core::Store::new(&conn)
            .set_tenant_plan("tenant-a", kasirmu_core::TenantPlan::Pro)
            .unwrap();
    }
    let (status, _) = post_stripe_subscription(
        &state,
        "customer.subscription.updated",
        serde_json::json!({
            "id": "sub_abc",
            "customer": "cus_123",
            "status": "canceled",
            "metadata": { "tenant_id": "tenant-a" },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        tenant_plan(&state, "tenant-a"),
        Some(kasirmu_core::TenantPlan::Free),
        "a canceled subscription must downgrade the plan"
    );
}

#[tokio::test]
async fn subscription_event_unknown_tenant_is_ignored_with_200() {
    let state = test_state_with_stripe("whsec_sub_test");
    let (status, json) = post_stripe_subscription(
        &state,
        "customer.subscription.created",
        serde_json::json!({
            "id": "sub_abc",
            "customer": "cus_unknown",
            "status": "active",
            "metadata": {},
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "unresolvable events must 200 so Stripe stops retrying"
    );
    assert_eq!(json["status"], "ignored");
}

#[tokio::test]
async fn subscription_active_wrong_price_grants_nothing() {
    // A signed, active subscription on some other (cheaper/free) price in
    // the same Stripe account must not mint Pro: entitlement binds to the
    // configured Pro price allowlist, not to "any active subscription".
    let state = test_state_with_stripe("whsec_sub_test");
    let (status, json) = post_stripe_subscription(
        &state,
        "customer.subscription.created",
        serde_json::json!({
            "id": "sub_cheap",
            "customer": "cus_cheap",
            "status": "active",
            "metadata": { "tenant_id": "tenant-cheap" },
            "items": { "data": [{ "price": { "id": "price_not_pro" } }] },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["plan"], "unchanged");
    assert_eq!(tenant_plan(&state, "tenant-cheap"), None);
}

#[tokio::test]
async fn checkout_unpaid_or_one_off_grants_nothing() {
    // checkout.session.completed fires for unpaid/async sessions and for
    // one-off payments too; neither is a paid Pro subscription.
    let state = test_state_with_stripe("whsec_sub_test");
    for (tenant, object) in [
        (
            "tenant-unpaid",
            serde_json::json!({
                "id": "cs_unpaid", "customer": "cus_u", "mode": "subscription",
                "payment_status": "unpaid", "subscription": "sub_u",
                "metadata": { "tenant_id": "tenant-unpaid" },
            }),
        ),
        (
            "tenant-oneoff",
            serde_json::json!({
                "id": "cs_oneoff", "customer": "cus_o", "mode": "payment",
                "payment_status": "paid", "amount_total": 100,
                "metadata": { "tenant_id": "tenant-oneoff" },
            }),
        ),
    ] {
        let (status, json) =
            post_stripe_subscription(&state, "checkout.session.completed", object).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            json["plan"], "unchanged",
            "{tenant} must not be granted Pro"
        );
        assert_eq!(tenant_plan(&state, tenant), None);
    }
}

#[tokio::test]
async fn invoice_zero_or_unpaid_grants_nothing() {
    // invoice.paid on a zero-amount invoice (trial/coupon) or an invoice
    // whose status is not paid must not mint/renew Pro.
    let state = test_state_with_stripe("whsec_sub_test");
    {
        let conn = state.db.try_lock().unwrap();
        kasirmu_core::Store::new(&conn)
            .set_stripe_customer("cus_inv", "tenant-inv")
            .unwrap();
    }
    for object in [
        serde_json::json!({
            "id": "in_zero", "customer": "cus_inv", "subscription": "sub_i",
            "status": "paid", "amount_paid": 0, "currency": "usd",
            "lines": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
        serde_json::json!({
            "id": "in_open", "customer": "cus_inv", "subscription": "sub_i",
            "status": "open", "amount_paid": 9900, "currency": "usd",
            "lines": { "data": [{ "price": { "id": "price_pro_test" } }] },
        }),
    ] {
        let (status, json) = post_stripe_subscription(&state, "invoice.paid", object).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json["plan"], "unchanged");
        assert_eq!(tenant_plan(&state, "tenant-inv"), None);
    }
}

#[tokio::test]
async fn paddle_webhook_route_does_not_exist_and_grants_nothing() {
    // Paddle billing lives in the licence server, not cloud-server: there
    // is deliberately no Paddle webhook route here, so a Paddle-shaped
    // refund/cancel/activation payload cannot move a tenant plan in
    // either direction. Pin the absence so adding a route later is a
    // conscious, reviewed change (with signature verification + the
    // downgrade lifecycle), not an accidental entitlement door.
    let state = test_state_with_stripe("whsec_sub_test");
    {
        let conn = state.db.try_lock().unwrap();
        kasirmu_core::Store::new(&conn)
            .set_tenant_plan("tenant-paddle", kasirmu_core::TenantPlan::Pro)
            .unwrap();
    }
    let app = webhooks_router(state.clone());
    for event_type in [
        "subscription.activated",
        "subscription.canceled",
        "transaction.refunded",
        "adjustment.created",
    ] {
        let payload = serde_json::json!({
            "event_type": event_type,
            "data": { "id": "sub_paddle", "custom_data": { "tenant_id": "tenant-paddle" } },
        });
        let req = Request::builder()
            .method("POST")
            .uri("/api/webhooks/paddle")
            .header("Content-Type", "application/json")
            .body(Body::from(serde_json::to_vec(&payload).unwrap()))
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{event_type}");
    }
    assert_eq!(
        tenant_plan(&state, "tenant-paddle"),
        Some(kasirmu_core::TenantPlan::Pro),
        "no Paddle payload may move the plan from cloud-server"
    );
}

#[tokio::test]
async fn stripe_webhook_sale_not_found_returns_404() {
    let secret = "whsec_test_secret";

    let state = test_state_with_stripe(secret);
    let app = webhooks_router(state);

    let payload = br#"{"id":"evt_test_404","type":"payment_intent.succeeded","data":{"object":{"id":"pi_unknown","amount":1000,"currency":"usd","status":"succeeded"}}}"#;
    let signature = stripe_signature(payload, secret);

    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .header("Stripe-Signature", &signature)
        .body(Body::from(payload.to_vec()))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn square_webhook_missing_signature_returns_400() {
    let app = test_router();
    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/square")
        .header("Content-Type", "application/json")
        .body(Body::from(r#"{"merchant_id":"m_001","type":"payment.updated","event_id":"evt_001","data":{"type":"payment","id":"pmt_001"}}"#))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn square_webhook_valid_signature_happy_path() {
    let secret = "sq0csp-test-webhook-key";
    let url = "https://example.com/api/webhooks/square";

    let state = test_state_with_square(secret, url);
    let sale_id = "sale-square-001";
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_square_001", sale_id);
    }

    let app = webhooks_router(state.clone());
    let created_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    // Documented Square shape: data.object.payment carries status and
    // amount_money; there is no x-square-timestamp header.
    let payload = format!(
        r#"{{"merchant_id":"m_001","type":"payment.updated","event_id":"evt_001","created_at":"{created_at}","data":{{"type":"payment","id":"pmt_square_001","object":{{"payment":{{"id":"pmt_square_001","status":"COMPLETED","amount_money":{{"amount":1000,"currency":"USD"}}}}}}}}}}"#
    );
    let signature = square_signature(payload.as_bytes(), url, secret);

    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/square")
        .header("Content-Type", "application/json")
        .header("x-square-hmacsha256-signature", &signature)
        .body(Body::from(payload))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["status"], "accepted");
    assert_eq!(json["sale_id"], sale_id);
    assert_eq!(finalize_queue_count(&state).await, 1);
}

#[tokio::test]
async fn square_non_completed_or_mismatched_payment_never_finalizes() {
    let secret = "sq0csp-test-webhook-key";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_square_gate", "sale-square-gate");
    }
    let created_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    // Seeded payment row is 1000 USD.
    for (event_id, status, amount, currency) in [
        ("evt_sq_pending", "PENDING", 1000, "USD"),
        ("evt_sq_failed", "FAILED", 1000, "USD"),
        ("evt_sq_amount", "COMPLETED", 1, "USD"),
        ("evt_sq_currency", "COMPLETED", 1000, "EUR"),
    ] {
        let payload = format!(
            r#"{{"merchant_id":"m_001","type":"payment.updated","event_id":"{event_id}","created_at":"{created_at}","data":{{"type":"payment","id":"pmt_square_gate","object":{{"payment":{{"id":"pmt_square_gate","status":"{status}","amount_money":{{"amount":{amount},"currency":"{currency}"}}}}}}}}}}"#
        );
        let signature = square_signature(payload.as_bytes(), url, secret);
        let resp = webhooks_router(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/webhooks/square")
                    .header("Content-Type", "application/json")
                    .header("x-square-hmacsha256-signature", &signature)
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{event_id}");
        let json: serde_json::Value =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(json["status"], "ignored", "{event_id} must be ignored");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);
}

/// Integration test against a live Postgres (the same Docker service
/// `db.rs` uses, port 15432). Skips when unreachable, so the suite stays
/// green on machines without a running Postgres.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_webhooks_read_write_postgres() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG webhooks integration test skipped: {e}");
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
        health_depth_cache: crate::HealthDepthCache::default(),
        stripe_webhook_secret: Some("whsec_test".into()),
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        // The price allowlist is FAIL-CLOSED: an empty list matches nothing, so the
        // subscription event below resolved "unchanged" instead of "pro" and this test
        // had been red since the allowlist gate landed. Its own fixture price is the
        // only id it needs; leaving the list empty was never the fixture's intent.
        stripe_pro_price_ids: vec!["price_pro_test".to_owned()],
    };
    let tenant = format!("pg-webhook-{}", uuid::Uuid::now_v7());
    let sale_id = format!("sale-{}", uuid::Uuid::now_v7());
    let gateway_ref = format!("pi_pg_{}", uuid::Uuid::now_v7());
    let event_id = format!("evt_pg_{}", uuid::Uuid::now_v7());

    // ── Dedup helpers ──
    assert!(!event_already_processed(&state, &event_id).await.unwrap());
    assert!(
        !square_event_already_processed(&state, &event_id)
            .await
            .unwrap()
    );
    record_event_processed(
        &state,
        &event_id,
        "stripe",
        Some("payment_intent.succeeded"),
    )
    .await
    .expect("record_event_processed");
    assert!(event_already_processed(&state, &event_id).await.unwrap());
    assert!(
        square_event_already_processed(&state, &event_id)
            .await
            .unwrap()
    );

    // ── Payment → sale lookup + finalize_sale enqueue ──
    {
        let client = pool.get().await.unwrap();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        client
            .execute(
                "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, tenant_id)
                 VALUES ($1, 700, 'USD', 1, 'pending', $2, $2, $3)",
                &[&sale_id, &now, &tenant],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at, gateway_reference)
                 VALUES ($1, $2, 'card', 700, 'USD', $3, $4)",
                &[
                    &format!("pay-{tenant}"),
                    &sale_id,
                    &now,
                    &gateway_ref,
                ],
            )
            .await
            .unwrap();
    }
    let (found, found_tenant, ..) = lookup_sale_by_gateway_reference(&state, &gateway_ref)
        .await
        .expect("sale must resolve via gateway reference");
    assert_eq!(found, sale_id);
    assert_eq!(found_tenant, tenant, "lookup must return the sale's tenant");
    assert!(matches!(
        lookup_sale_by_gateway_reference(&state, "pi_missing").await,
        Err((StatusCode::NOT_FOUND, _))
    ));

    enqueue_finalize_sale(&state, &sale_id, &tenant)
        .await
        .expect("enqueue_finalize_sale");
    {
        let client = pool.get().await.unwrap();
        let row = client
            .query_opt(
                "SELECT tenant_id FROM offline_queue WHERE action = 'finalize_sale' AND payload LIKE $1",
                &[&format!("%{sale_id}%")],
            )
            .await
            .unwrap();
        let row = row.expect("one finalize_sale must be enqueued on Postgres");
        let queued_tenant: String = row.get(0);
        assert_eq!(
            queued_tenant, tenant,
            "finalize_sale must be enqueued under the sale's tenant"
        );
    }

    // ── Tenant resolution (metadata → mapping) ──
    let with_metadata = serde_json::json!({
        "id": "sub_pg",
        "customer": format!("cus_pg_{}", uuid::Uuid::now_v7()),
        "status": "active",
        "metadata": { "tenant_id": tenant },
    });
    let (resolved, pending) = resolve_subscription_tenant(&state, &with_metadata)
        .await
        .expect("metadata resolve");
    assert_eq!(resolved.as_deref(), Some(tenant.as_str()));
    let (customer, mapped_tenant) = pending.expect("metadata names a mapping to record");
    record_stripe_customer_mapping(&state, &customer, &mapped_tenant)
        .await
        .expect("record mapping");

    let customer_only = serde_json::json!({ "customer": with_metadata["customer"] });
    let (resolved, _) = resolve_subscription_tenant(&state, &customer_only)
        .await
        .expect("mapping resolve");
    assert_eq!(resolved.as_deref(), Some(tenant.as_str()));

    // ── Full subscription event → tenant plan upgraded ──
    let event = StripeEvent {
        id: format!("evt_upgrade_{}", uuid::Uuid::now_v7()),
        r#type: "customer.subscription.created".into(),
        created: Some(1_700_000_000),
        data: StripeEventData {
            object: serde_json::json!({
                "id": "sub_pg",
                "customer": "cus_upgrade",
                "status": "active",
                "metadata": { "tenant_id": tenant },
                "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
            }),
        },
    };
    let resp = handle_subscription_event(&state, &event)
        .await
        .expect("handle_subscription_event");
    assert_eq!(resp.0["plan"], "pro");
    assert_eq!(
        kasirmu_api::pg::get_tenant_plan(&pool, &tenant)
            .await
            .expect("get_tenant_plan"),
        Some(kasirmu_core::TenantPlan::Pro)
    );

    // ── Clean up so a shared dev DB stays tidy ──
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "DELETE FROM offline_queue WHERE payload LIKE $1",
                &[&format!("%{sale_id}%")],
            )
            .await
            .unwrap();
        client
            .execute("DELETE FROM payments WHERE sale_id = $1", &[&sale_id])
            .await
            .unwrap();
        client
            .execute("DELETE FROM sales WHERE id = $1", &[&sale_id])
            .await
            .unwrap();
        client
            .execute(
                "DELETE FROM stripe_customers WHERE tenant_id = $1",
                &[&tenant],
            )
            .await
            .unwrap();
        client
            .execute("DELETE FROM tenant_plans WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
        client
            .execute(
                "DELETE FROM processed_webhooks WHERE event_id = $1",
                &[&event_id],
            )
            .await
            .unwrap();
    }
}

/// Integration test: the Postgres watermark claim refuses to regress
/// exactly like the SQLite one — the conditional upsert is the
/// production multi-instance guard, so its conflict arm needs a live
/// pin, not just the insert arm the subscription flow above covers.
/// Skips when Postgres is unreachable (the established pattern).
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_subscription_watermark_claim_never_regresses() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG watermark claim test skipped: {e}");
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
        health_depth_cache: crate::HealthDepthCache::default(),
        stripe_webhook_secret: None,
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: Vec::new(),
    };
    let tenant = format!("pg-watermark-{}", uuid::Uuid::now_v7());
    use kasirmu_core::TenantPlan::{Free, Pro};
    assert!(
        claim_subscription_watermark(&state, &tenant, 2000, Free)
            .await
            .unwrap()
    );
    assert!(
        !claim_subscription_watermark(&state, &tenant, 1000, Pro)
            .await
            .unwrap()
    );
    assert!(
        !claim_subscription_watermark(&state, &tenant, 2000, Pro)
            .await
            .unwrap()
    );
    assert!(
        claim_subscription_watermark(&state, &tenant, 3000, Pro)
            .await
            .unwrap()
    );
    assert_eq!(
        read_subscription_watermark(&state, &tenant).await.unwrap(),
        Some((3000, Pro))
    );
    // The per-customer mapping claim arm: an older event naming a
    // different tenant must not remap the customer on Postgres
    // either (the production multi-instance path).
    let customer = format!("cus_pg_mapping_{}", uuid::Uuid::now_v7());
    record_customer_mapping_ordered(&state, &customer, "tenant-b", 3000)
        .await
        .unwrap();
    record_customer_mapping_ordered(&state, &customer, "tenant-a", 1000)
        .await
        .unwrap();
    let client = pool.get().await.unwrap();
    let mapped: String = client
        .query_one(
            "SELECT tenant_id FROM stripe_customers WHERE stripe_customer_id = $1",
            &[&customer],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapped, "tenant-b");
    client
        .execute(
            "DELETE FROM stripe_customers WHERE stripe_customer_id = $1",
            &[&customer],
        )
        .await
        .unwrap();
    client
        .execute(
            "DELETE FROM processed_webhooks WHERE event_id = $1",
            &[&customer_mapping_watermark_key(&customer)],
        )
        .await
        .unwrap();
    client
        .execute(
            "DELETE FROM processed_webhooks WHERE event_id = $1",
            &[&subscription_watermark_key(&tenant)],
        )
        .await
        .unwrap();
}

/// Integration test: the full webhook path works as the restricted
/// `oz_app` role after the RLS cutover.
///
/// Webhook handlers are signature-authenticated but NOT tenant-
/// authenticated: they must resolve the tenant from the data (the
/// `stripe_customers` mapping, or the `payments → sales` join) before
/// any tenant-scoped write. Under FORCE RLS as `oz_app` (a non-owner)
/// those resolution reads would return zero rows, so the handlers run
/// them in a transaction scoped to the dedicated BYPASSRLS role
/// (`oz_webhook_resolver`), and every write after resolution runs with
/// `SET LOCAL oz.tenant_id`.
///
/// Runs on a throwaway database (created + dropped here) so the
/// committed cutover cannot race the other PG integration tests on a
/// shared dev DB. Skips when Postgres is unreachable or the URL role
/// lacks `CREATE DATABASE` (the established pattern).
///
/// Serialized with the email RLS tests: the real cutover script creates
/// cluster-wide roles (oz_app, oz_webhook_resolver, oz_email_discovery)
/// that the email tests also create/drop — concurrent CREATE/DROP ROLE
/// on the shared cluster races.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_webhooks_restricted_role_after_cutover() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Admin connection is raw (apply_schema = false): it only sweeps
    // stale databases/roles and creates the throwaway DB, so it must not
    // re-apply PG_INIT to the shared base DB (concurrent catalog DDL
    // across parallel PG test binaries is a flake source).
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, false).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG webhook RLS test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let admin = pool.get().await.expect("admin client");

    // ── Throwaway database (isolated from the shared dev DB) ──
    // Sweep any stale throwaway DBs a crashed run left behind (only this
    // test creates `oz_wh_rls_%`), then drop a leftover resolver role
    // whose grants died with those DBs.
    // TWO filters, the same shape as `throwaway_pool` (sync_store_tests):
    //   1. no live session (`pg_stat_activity`), and
    //   2. this process's own throwaway is never a sweep candidate.
    // `datallowconn` is NOT a live-session signal — it is a catalog flag that
    // reads true for every ordinary database — so filtering on it alone would
    // drop a sibling test's database mid-init.
    let own_name = format!("oz_wh_rls_{}", std::process::id());
    let stale: Vec<String> = admin
        .query(
            "SELECT d.datname FROM pg_database d
             WHERE d.datname LIKE 'oz_wh_rls_%'
               AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a
                               WHERE a.datname = d.datname)",
            &[],
        )
        .await
        .expect("stale database query")
        .iter()
        .map(|r| r.get::<_, String>(0))
        .filter(|name| name != &own_name)
        .collect();
    for d in &stale {
        admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
            .await
            .expect("drop stale test database");
    }
    // NOTE: `oz_webhook_resolver` is deliberately NOT dropped here. It is
    // a cluster-wide role that the real cutover script (`rls-cutover.sql`,
    // executed below) creates on the shared cluster; under nextest each
    // test runs in its own process, so dropping it from this stale-cleanup
    // raced a concurrent test that was mid-flight creating/using it (the
    // observed flake: "tuple concurrently updated" / deadlock). The cutover
    // creates it idempotently (`IF NOT EXISTS`) and it owns nothing, so it
    // is safe to leave in place across test runs.
    let db_name = format!("oz_wh_rls_{}", std::process::id());
    if let Err(e) = admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
    {
        eprintln!("PG webhook RLS test skipped: cannot CREATE DATABASE ({e})");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }

    // URL for the throwaway DB (swap the path segment, keep any query).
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

    // Full schema + RLS appendix (ENABLE ROW LEVEL SECURITY + policy).
    let schema_pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(p)) => p,
        _ => unreachable!("schema pool is postgres"),
    };
    let owner = schema_pool.get().await.expect("owner client");

    // ── The real cutover script: roles + FORCE (committed; idempotent) ──
    const CUTOVER: &str = include_str!("../../../scripts/db/rls-cutover.sql");
    owner
        .batch_execute(CUTOVER)
        .await
        .expect("cutover script should execute");
    owner
        .batch_execute("ALTER ROLE oz_app LOGIN PASSWORD 'oz_app_test_pw';")
        .await
        .expect("enable oz_app login should succeed");

    // ── Seed as owner. FORCE applies to the owner too now, so scope the
    //    seeding transaction to the tenant. ──
    let ns = format!("wh-rls-{}", std::process::id());
    let tenant = format!("{ns}-ten");
    let sale_id = format!("sale-{}", uuid::Uuid::now_v7());
    let gateway_ref = format!("pi_{ns}");
    let customer = format!("cus_{ns}");
    let event_id = format!("evt_{ns}");
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    {
        let mut client = schema_pool.get().await.expect("seed client");
        let tx = client.transaction().await.expect("seed tx");
        tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
            .await
            .expect("seed GUC");
        tx.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, tenant_id)
             VALUES ($1, 700, 'USD', 1, 'pending', $2, $2, $3)",
            &[&sale_id, &now, &tenant],
        )
        .await
        .expect("seed sale");
        tx.execute(
            "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at, gateway_reference)
             VALUES ($1, $2, 'card', 700, 'USD', $3, $4)",
            &[&format!("pay-{ns}"), &sale_id, &now, &gateway_ref],
        )
        .await
        .expect("seed payment");
        tx.commit().await.expect("seed commit");
    }

    // ── Proof 1: RLS is genuinely live for oz_app (no GUC → zero rows) ──
    {
        let (raw, conn) = tokio_postgres::connect(&db_url, tokio_postgres::NoTls)
            .await
            .expect("dedicated probe connection");
        tokio::spawn(async move {
            let _ = conn.await;
        });
        raw.batch_execute("SET ROLE oz_app")
            .await
            .expect("SET ROLE oz_app should succeed");
        let visible: i64 = raw
            .query_one("SELECT COUNT(*) FROM sales", &[])
            .await
            .expect("count should succeed")
            .get(0);
        assert_eq!(
            visible, 0,
            "RLS must hide sales rows from oz_app without the GUC"
        );
    }

    // ── The app pool: connects AS the restricted role ──
    let scheme_end = url.find("://").expect("URL has a scheme") + 3;
    let at = url.find('@').expect("URL has credentials");
    let app_url = format!(
        "{}oz_app:oz_app_test_pw@{}",
        &db_url[..scheme_end],
        &db_url[at + 1..]
    );
    let app_pool = {
        use deadpool_postgres::Manager;
        use std::str::FromStr;
        let config = tokio_postgres::Config::from_str(&app_url).expect("valid app URL");
        let manager = Manager::new(config, tokio_postgres::NoTls);
        deadpool_postgres::Pool::builder(manager)
            .max_size(2)
            .build()
            .expect("app pool build")
    };

    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: Some(app_pool.clone()),
        started_at: Instant::now(),
        health_depth_cache: crate::HealthDepthCache::default(),
        stripe_webhook_secret: Some("whsec_rls_test".into()),
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        // Same allowlist defect as the read/write test above: fail-closed matching
        // turned its expected "pro" into "unchanged".
        stripe_pro_price_ids: vec!["price_pro_test".to_owned()],
    };
    let app = webhooks_router(state.clone());
    let secret = "whsec_rls_test";

    // ── Proof 2: payment webhook — resolve sale → enqueue under tenant ──
    let payload = format!(
        r#"{{"id":"{event_id}","type":"payment_intent.succeeded","data":{{"object":{{"id":"{gateway_ref}","amount":700,"amount_received":700,"currency":"usd","status":"succeeded"}}}}}}"#
    );
    let signature = stripe_signature(payload.as_bytes(), secret);
    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .header("Stripe-Signature", &signature)
        .body(Body::from(payload.clone()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["status"], "accepted");
    assert_eq!(json["sale_id"], sale_id);

    // The finalize_sale enqueue landed under the sale's tenant (the
    // write ran as oz_app with the GUC — the offline_queue row is
    // visible to the owner only with the same tenant GUC).
    {
        let mut client = schema_pool.get().await.expect("queue client");
        let tx = client.transaction().await.expect("queue tx");
        tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
            .await
            .expect("queue GUC");
        let row = tx
            .query_opt(
                "SELECT action, tenant_id FROM offline_queue WHERE payload LIKE $1",
                &[&format!("%{sale_id}%")],
            )
            .await
            .expect("queue query")
            .expect("one finalize_sale must be enqueued");
        assert_eq!(row.get::<_, String>(0), "finalize_sale");
        assert_eq!(row.get::<_, String>(1), tenant);
        tx.commit().await.expect("queue commit");
    }

    // ── Proof 3: redelivery is deduplicated (dedup runs as oz_app) ──
    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .header("Stripe-Signature", &signature)
        .body(Body::from(payload))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["status"], "already_processed");

    // ── Proof 4: subscription event — resolve tenant, update plan, and
    //    record the stripe_customers mapping (all writes as oz_app) ──
    let sub_payload = format!(
        r#"{{"id":"evt_sub_{ns}","type":"customer.subscription.created","created":1700000000,"data":{{"object":{{"id":"sub_{ns}","customer":"{customer}","status":"active","metadata":{{"tenant_id":"{tenant}"}},"items":{{"data":[{{"price":{{"id":"price_pro_test"}}}}]}}}}}}}}"#
    );
    let signature = stripe_signature(sub_payload.as_bytes(), secret);
    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .header("Stripe-Signature", &signature)
        .body(Body::from(sub_payload))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["plan"], "pro");
    assert_eq!(
        kasirmu_api::pg::get_tenant_plan(&schema_pool, &tenant)
            .await
            .expect("get_tenant_plan"),
        Some(kasirmu_core::TenantPlan::Pro)
    );
    {
        let mut client = schema_pool.get().await.expect("mapping client");
        let tx = client.transaction().await.expect("mapping tx");
        tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
            .await
            .expect("mapping GUC");
        let mapped: Option<String> = tx
            .query_opt(
                "SELECT tenant_id FROM stripe_customers WHERE stripe_customer_id = $1",
                &[&customer],
            )
            .await
            .expect("mapping query")
            .map(|r| r.get(0));
        assert_eq!(
            mapped.as_deref(),
            Some(tenant.as_str()),
            "the metadata-path mapping upsert must land"
        );
        tx.commit().await.expect("mapping commit");
    }

    // ── Cleanup: drop every handle, then the throwaway database, and
    //    restore the shared cluster's role state ──
    drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(app_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(owner); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(schema_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database should succeed");
    // The resolver role's grants died with the throwaway database and its
    // oz_app membership is auto-revoked on drop — remove it so no
    // residue lingers in the shared cluster. oz_app predates this test
    // (it is the documented deployment role); restore it to the
    // cutover's canonical NOLOGIN state.
    admin
        .batch_execute("ALTER ROLE oz_app NOLOGIN;")
        .await
        .expect("role cleanup should succeed");
    // `oz_webhook_resolver` is deliberately left in place — see the NOTE at
    // the stale-role cleanup above. Dropping it here would race concurrent
    // tests that use it; the cutover re-creates it idempotently (`IF NOT
    // EXISTS`) on the next run.
}

// ── Midtrans QRIS notifications (agents-1 Phase 1.2) ─────────────────

use sha2::{Digest, Sha512};

const MID_KEY: &str = "MID-server-test-key-SECRET";

/// Recompute a notification signature the documented Midtrans way:
/// SHA512 over the concatenated `order_id + status_code + gross_amount + key`.
fn midtrans_sig(order_id: &str, code: &str, gross: &str, key: &str) -> String {
    let mut d = Sha512::new();
    d.update(order_id.as_bytes());
    d.update(code.as_bytes());
    d.update(gross.as_bytes());
    d.update(key.as_bytes());
    hex::encode(d.finalize())
}

fn midtrans_state() -> CloudServerState {
    let mut s = test_state();
    s.midtrans_server_key = Some(MID_KEY.to_string());
    s
}

async fn issue_order(state: &CloudServerState, order_id: &str, amount_minor: i64) {
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    l.record_issue(order_id, "tenant-Q", "sale-Q", amount_minor, "IDR")
        .await
        .unwrap();
}

async fn notify(state: CloudServerState, body: serde_json::Value) -> axum::response::Response {
    webhooks_router(state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/midtrans")
                .header("Content-Type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
}

fn settlement_body(order_id: &str, gross: &str, sig: &str) -> serde_json::Value {
    serde_json::json!({
        "transaction_id": "txn-x",
        "transaction_status": "settlement",
        "status_code": "200",
        "order_id": order_id,
        "gross_amount": gross,
        "currency": "IDR",
        "payment_type": "qris",
        "signature_type": "sha512",
        "signature_key": sig,
    })
}

async fn queue_depth(state: &CloudServerState) -> i64 {
    let conn = state.db.lock().await;
    conn.query_row(
        "SELECT COUNT(*) FROM offline_queue WHERE action = 'finalize_sale'",
        [],
        |r| r.get::<_, i64>(0),
    )
    .unwrap()
}

#[tokio::test]
async fn midtrans_settlement_enqueues_finalize() {
    let state = midtrans_state();
    issue_order(&state, "QRIS-w1", 15000).await;
    let sig = midtrans_sig("QRIS-w1", "200", "15000.00", MID_KEY);
    let resp = notify(state.clone(), settlement_body("QRIS-w1", "15000.00", &sig)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(json["status"], "finalization_queued");
    assert_eq!(queue_depth(&state).await, 1);
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert_eq!(
        l.lookup("QRIS-w1").await.unwrap().unwrap().status,
        "settlement"
    );
}

#[tokio::test]
async fn midtrans_duplicate_notification_is_idempotent() {
    let state = midtrans_state();
    issue_order(&state, "QRIS-w2", 12000).await;
    let sig = midtrans_sig("QRIS-w2", "200", "12000.00", MID_KEY);
    let resp = notify(state.clone(), settlement_body("QRIS-w2", "12000.00", &sig)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let resp2 = notify(state.clone(), settlement_body("QRIS-w2", "12000.00", &sig)).await;
    let json2: serde_json::Value =
        serde_json::from_slice(&resp2.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(json2["status"], "already_processed");
    assert_eq!(
        queue_depth(&state).await,
        1,
        "duplicate must not double-enqueue"
    );
}

#[tokio::test]
async fn midtrans_bad_signature_is_401_and_records_nothing() {
    let state = midtrans_state();
    issue_order(&state, "QRIS-w3", 10000).await;
    let resp = notify(
        state.clone(),
        settlement_body(
            "QRIS-w3",
            "10000.00",
            &midtrans_sig("QRIS-w3", "200", "10000.00", "WRONG-KEY"),
        ),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(queue_depth(&state).await, 0);
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert_eq!(l.lookup("QRIS-w3").await.unwrap().unwrap().status, "issued");
}

#[tokio::test]
async fn midtrans_amount_mismatch_never_finalizes() {
    // A correctly signed settlement whose amount differs from what was
    // issued is an incident: journal it, do NOT finalize on it.
    let state = midtrans_state();
    issue_order(&state, "QRIS-w4", 15000).await;
    let sig = midtrans_sig("QRIS-w4", "200", "99999.00", MID_KEY);
    let resp = notify(state.clone(), settlement_body("QRIS-w4", "99999.00", &sig)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(json["reason"], "amount_mismatch");
    assert_eq!(queue_depth(&state).await, 0);
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert_eq!(
        l.lookup("QRIS-w4").await.unwrap().unwrap().status,
        "amount_mismatch"
    );
}

#[tokio::test]
async fn midtrans_unknown_order_is_ignored_with_200() {
    let state = midtrans_state();
    let sig = midtrans_sig("QRIS-ghost", "200", "5000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        settlement_body("QRIS-ghost", "5000.00", &sig),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(json["status"], "ignored");
    assert_eq!(queue_depth(&state).await, 0);
}

#[tokio::test]
async fn midtrans_expire_records_but_never_finalizes() {
    let state = midtrans_state();
    issue_order(&state, "QRIS-w5", 20000).await;
    let sig = midtrans_sig("QRIS-w5", "203", "20000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        serde_json::json!({
            "order_id": "QRIS-w5",
            "transaction_status": "expire",
            "status_code": "203",
            "gross_amount": "20000.00",
            "signature_type": "sha512",
            "signature_key": sig,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(queue_depth(&state).await, 0);
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert_eq!(l.lookup("QRIS-w5").await.unwrap().unwrap().status, "expire");
}

#[tokio::test]
async fn midtrans_pending_mutated_to_settlement_never_finalizes() {
    // transaction_status is NOT covered by the signature; status_code is.
    // A genuine pending notification (code 201) with its unsigned status
    // flipped to "settlement" must not settle an unpaid sale.
    let state = midtrans_state();
    issue_order(&state, "QRIS-mutated", 15000).await;
    let sig = midtrans_sig("QRIS-mutated", "201", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        serde_json::json!({
            "order_id": "QRIS-mutated",
            "transaction_status": "settlement",
            "status_code": "201",
            "gross_amount": "15000.00",
            "currency": "IDR",
            "signature_type": "sha512",
            "signature_key": sig,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        queue_depth(&state).await,
        0,
        "a mutated pending notification must not enqueue finalize_sale"
    );
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert_ne!(
        l.lookup("QRIS-mutated").await.unwrap().unwrap().status,
        "settlement"
    );
}

#[tokio::test]
async fn midtrans_fraud_challenge_never_finalizes() {
    // capture + fraud_status=challenge is held for review by Midtrans; it
    // is not money captured and must not finalize.
    let state = midtrans_state();
    issue_order(&state, "QRIS-fraud", 15000).await;
    let sig = midtrans_sig("QRIS-fraud", "200", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        serde_json::json!({
            "order_id": "QRIS-fraud",
            "transaction_status": "capture",
            "status_code": "200",
            "fraud_status": "challenge",
            "gross_amount": "15000.00",
            "currency": "IDR",
            "signature_type": "sha512",
            "signature_key": sig,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(queue_depth(&state).await, 0);
}

#[tokio::test]
async fn midtrans_unconfigured_key_fails_closed() {
    // No MIDTRANS_SERVER_KEY in state: nothing is settleable, and the
    // handler must not fall through to an unverified path.
    let state = test_state();
    let sig = midtrans_sig("QRIS-w6", "200", "1.00", MID_KEY);
    let resp = notify(state.clone(), settlement_body("QRIS-w6", "1.00", &sig)).await;
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[test]
fn midtrans_gross_parse_policy() {
    // Signed amount strings map 1:1; fractions and garbage never silently
    // become a number (the PAY-1 bug class).
    assert_eq!(midtrans_gross_to_minor("15000.00"), Some(15000));
    assert_eq!(midtrans_gross_to_minor("15000"), Some(15000));
    assert_eq!(midtrans_gross_to_minor(" 15000.00 "), Some(15000));
    assert_eq!(midtrans_gross_to_minor("15000.50"), None);
    assert_eq!(midtrans_gross_to_minor("abc"), None);
    assert_eq!(midtrans_gross_to_minor(""), None);
}

/// The amount parser's EDGES: negative, multi-dot, signed and huge inputs.
///
/// **The existing `midtrans_gross_parse_policy` covers the happy shapes and the
/// obvious rejections.** This pins the edges, because the parser's job is to feed
/// an amount COMPARISON: `gross_to_minor(signed) == entry.amount_minor` decides
/// whether a settlement is trusted (`webhooks/midtrans.rs:339-345`). A parser that
/// accepted something it should not could make a mismatched settlement look equal.
///
/// Two of these would be exploitable if they returned `Some`:
/// * `"-15000"` — `i64::from_str` ACCEPTS a leading minus, so a negative signed
///   amount parses. It cannot equal a positive `amount_minor`, so the comparison
///   still fails closed — but the parser's contract is a non-negative IDR amount and
///   this documents that the caller relies on the comparison, not on the parse.
/// * `"15000."` (trailing dot, empty fraction) — `frac` is `""`, which is not
///   `"00"`, so it rejects. Correct, and worth pinning: a future `frac.is_empty()`
///   allowance would silently widen the accepted set.
#[test]
fn midtrans_gross_parse_edges() {
    // One dot only: a second dot must not be read as a valid fraction.
    assert_eq!(midtrans_gross_to_minor("15000.00.00"), None);
    // Trailing/dangling dot: empty fraction is not `"00"`.
    assert_eq!(midtrans_gross_to_minor("15000."), None);
    assert_eq!(midtrans_gross_to_minor(".00"), None);
    // A zero-padded fraction is still a fraction, not whole Rupiah.
    assert_eq!(midtrans_gross_to_minor("15000.000"), None);
    // Spaces INSIDE the number are malformed, not trimmed away.
    assert_eq!(midtrans_gross_to_minor("15 000.00"), None);
    // Negative: `i64::from_str` accepts the sign, so this is `Some` — pinned as the
    // measured behaviour. Safety comes from the positive `amount_minor` comparison
    // in the webhook, NOT from the parser rejecting it. If a caller ever compares
    // `abs()` or a negative, this test is the evidence that the guarantee was never
    // the parser's.
    assert_eq!(midtrans_gross_to_minor("-15000"), Some(-15000));
    // Overflow past `i64` is rejected rather than wrapping.
    assert_eq!(midtrans_gross_to_minor("99999999999999999999999999"), None);
    // A plain zero is a legal parse; the webhook's own `amount_minor` guard is what
    // keeps a zero-value charge from existing in the first place.
    assert_eq!(midtrans_gross_to_minor("0"), Some(0));
}

// ── Dedup-row durability (CC2) ────────────────────────────────────

/// Deliver a Stripe event with a caller-chosen id, so the same event can be
/// "redelivered" byte for byte.
async fn post_stripe_event(
    state: &CloudServerState,
    event_id: &str,
    payment_id: &str,
) -> (StatusCode, String) {
    let app = webhooks_router(state.clone());
    let secret = state.stripe_webhook_secret.clone().unwrap();
    let payload = serde_json::json!({
        "id": event_id,
        "type": "payment_intent.succeeded",
        "data": { "object": { "id": payment_id, "amount": 1000, "amount_received": 1000, "currency": "usd", "status": "succeeded" } },
    });
    let bytes = serde_json::to_vec(&payload).unwrap();
    let signature = stripe_signature(&bytes, &secret);

    let req = Request::builder()
        .method("POST")
        .uri("/api/webhooks/stripe")
        .header("Content-Type", "application/json")
        .header("Stripe-Signature", &signature)
        .body(Body::from(bytes))
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let status = resp.status();
    let body = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, String::from_utf8_lossy(&body).into_owned())
}

/// The dedup row is written AFTER the side effect has landed, so its write is
/// the only thing that can still fail while everything else looks fine — and
/// when it does, the handler keeps answering "accepted", which tells the
/// provider to stop retrying.
///
/// This test arms exactly that: the INSERT into `processed_webhooks` is
/// refused (the shape of a full/read-only/locked table) while every read of
/// the table still succeeds, so the event id stays unknown and the next
/// delivery re-runs the side effect. A read that still works is what makes
/// this different from "the event was never seen": the difference is the
/// write, and the write is the part the code was discarding.
#[tokio::test]
async fn a_dedup_row_that_fails_to_write_is_never_answered_as_accepted() {
    let secret = "whsec_cc2_dedup_row";
    let state = test_state_with_stripe(secret);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_cc2_dedup_row", "sale_cc2_dedup_row");
        conn.execute_batch(
            "CREATE TRIGGER cc2_refuse_dedup_row BEFORE INSERT ON processed_webhooks \
             BEGIN SELECT RAISE(ABORT, 'dedup row refused'); END;",
        )
        .expect("arm the dedup write failure");
    }

    let (first_status, first_body) =
        post_stripe_event(&state, "evt_cc2_dedup_row", "pi_cc2_dedup_row").await;
    assert_eq!(
        first_status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "the side effect landed but its dedup row did not, so the handler must not \
         answer accepted: a 200 tells Stripe to stop retrying, and the next delivery \
         then re-applies the side effect with no record that it already ran"
    );
    assert!(
        first_body.contains("record the webhook event"),
        "the message must name the WRITE that failed, so an operator reading the webhook \
         log knows to look at the database: got {first_body:?}"
    );

    // Redelivered: the row never landed, so this is not `already_processed`
    // either — the provider must again hear a retryable failure rather than a
    // 200 that closes the event out.
    let (second_status, second_body) =
        post_stripe_event(&state, "evt_cc2_dedup_row", "pi_cc2_dedup_row").await;
    assert_eq!(
        second_status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "a redelivery with a still-unwritten dedup row is not `already_processed`: got {second_body:?}"
    );

    let depth = {
        let conn = state.db.lock().await;
        conn.query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE action = 'finalize_sale'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!(
        depth, 1,
        "the lost dedup row no longer duplicates the side effect: enqueue is \
         idempotent per sale, so the redelivery finds the first finalize row \
         and queues no second. The failure is still never SILENT — no delivery \
         is answered accepted — so a retrying provider and the log both see it; \
         side effects other than finalize remain the register CC2 exposure"
    );
}

/// WEBHOOK-DEDUP-OPEN-01: the dedup read used to fail OPEN on a database
/// fault (`unwrap_or(false)`), so a redelivery re-applied the side effect
/// while `record_event_processed` could not save the row either — the two
/// halves degraded together with no second line of defence. The read now
/// fails CLOSED: the handler answers 500 and applies nothing.
#[tokio::test]
async fn a_failed_dedup_read_is_not_answered_as_a_new_event() {
    let secret = "whsec_dedup_open";
    let state = test_state_with_stripe(secret);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_dedup_open", "sale_dedup_open");
        // Rename the table instead of dropping it: every read of
        // `processed_webhooks` now fails while the rest of the schema works.
        conn.execute(
            "ALTER TABLE processed_webhooks RENAME TO processed_webhooks_gone",
            [],
        )
        .expect("arm the dedup read failure");
    }

    let (status, body) = post_stripe_event(&state, "evt_dedup_open", "pi_dedup_open").await;
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "a dedup read that cannot run must not answer like a new event: got {body:?}"
    );
    assert!(
        body.contains("failed to read the webhook dedup state"),
        "the message must name the READ that failed: got {body:?}"
    );
    let depth = {
        let conn = state.db.lock().await;
        conn.query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE action = 'finalize_sale'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!(
        depth, 0,
        "the handler must not queue a finalize_sale when it cannot tell whether the event already ran"
    );
}

// ── Signature refusal matrix ────────────────────────────────────────

#[test]
fn stripe_signature_refuses_every_malformed_shape() {
    let secret = "whsec_matrix";
    let payload = b"{\"id\":\"evt_m\"}";
    let good = stripe_signature(payload, secret);
    assert!(verify_stripe_signature(payload, &good, secret));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    for header in [
        String::default(),
        "v1=abcd".into(),                    // no timestamp
        format!("t={now}"),                  // no signature
        "t=notanumber,v1=abcd".into(),       // unparseable timestamp
        format!("t={},v1=zzzz", now),        // non-hex signature
        format!("t={},v1=abcd", now - 3600), // stale (replay window)
        format!("t={},v1=abcd", now + 3600), // future beyond window
        "garbage-without-equals".into(),
    ] {
        assert!(
            !verify_stripe_signature(payload, &header, secret),
            "header {header:?} must refuse"
        );
    }
    // A VALID signature outside the freshness window still refuses:
    // replay protection must not depend on the signature being wrong.
    for ts in [now - 3600, now + 3600] {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}.").as_bytes());
        mac.update(payload);
        let header = format!("t={ts},v1={}", hex::encode(mac.finalize().into_bytes()));
        assert!(
            !verify_stripe_signature(payload, &header, secret),
            "validly signed but out-of-window ts={ts} must refuse"
        );
    }
    // Unknown extra parts are ignored; the valid pair still verifies.
    assert!(verify_stripe_signature(
        payload,
        &format!("{good},v0=ignored"),
        secret
    ));
}

#[test]
fn square_signature_and_base64_refuse_malformed_input() {
    let secret = "sq_matrix";
    let url = "https://example.com/api/webhooks/square";
    let payload = b"{\"event_id\":\"e1\"}";
    let fresh = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let good = square_signature(payload, url, secret);
    assert!(verify_square_signature(payload, &good, url, secret, &fresh));
    for (sig, ts) in [
        (good.as_str(), "not-a-timestamp"),
        ("!!!not-base64!!!", fresh.as_str()),
        ("abc", fresh.as_str()),      // length not a multiple of 4
        ("ab=c", fresh.as_str()),     // padding in a data position
        ("abcd====", fresh.as_str()), // excess padding
        ("", fresh.as_str()),
    ] {
        assert!(
            !verify_square_signature(payload, sig, url, secret, ts),
            "sig {sig:?} ts {ts:?} must refuse"
        );
    }
    // Decoder contract directly: padding counts and alphabet.
    assert_eq!(decode_base64("YQ=="), Some(b"a".to_vec()));
    assert_eq!(decode_base64("YWI="), Some(b"ab".to_vec()));
    assert_eq!(decode_base64("YWJj"), Some(b"abc".to_vec()));
    assert_eq!(decode_base64("YWJjZA=="), Some(b"abcd".to_vec()));
    assert_eq!(decode_base64("Y Q=="), None, "whitespace refused");
    assert_eq!(decode_base64(""), None);
}

#[test]
fn subscription_status_and_price_binding_matrix() {
    use kasirmu_core::TenantPlan;
    for status in ["active", "trialing", "past_due"] {
        assert_eq!(
            plan_for_subscription_status(Some(status)),
            Some(TenantPlan::Pro)
        );
    }
    for status in ["canceled", "unpaid", "incomplete_expired"] {
        assert_eq!(
            plan_for_subscription_status(Some(status)),
            Some(TenantPlan::Free)
        );
    }
    for status in [None, Some("incomplete"), Some("paused"), Some("")] {
        assert_eq!(
            plan_for_subscription_status(status),
            None,
            "{status:?} leaves plan unchanged"
        );
    }
    // Newer invoice pricing shape also binds; empty allowlist binds nothing.
    let mut state = test_state_with_stripe("whsec_price");
    let newer = serde_json::json!({
        "lines": {"data": [{"pricing": {"price_details": {"price": "price_pro_test"}}}]}
    });
    assert!(object_has_pro_price(&state, &newer));
    let other = serde_json::json!({
        "items": {"data": [{"price": {"id": "price_someone_else"}}]}
    });
    assert!(!object_has_pro_price(&state, &other));
    state.stripe_pro_price_ids.clear();
    assert!(
        !object_has_pro_price(&state, &newer),
        "empty allowlist is fail-closed"
    );
}

#[tokio::test]
async fn unconfigured_webhook_secrets_are_500_not_silent_accepts() {
    // Stripe: signature header present but no secret configured.
    let app = webhooks_router(test_state());
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/stripe")
                .header("Stripe-Signature", "t=1,v1=abcd")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    // Square: created_at present but no signature key configured.
    let created_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let body = format!(r#"{{"created_at":"{created_at}","event_id":"e1"}}"#);
    let app = webhooks_router(test_state());
    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/square")
                .header("x-square-hmacsha256-signature", "AAAA")
                .body(Body::from(body.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    // Square: key configured but webhook URL missing.
    let mut state = test_state_with_square("sq_key", "https://example.com/hook");
    state.square_webhook_url = None;
    let resp = webhooks_router(state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/square")
                .header("x-square-hmacsha256-signature", "AAAA")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn square_missing_created_at_and_signed_garbage_are_400() {
    let secret = "sq_400";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    // No created_at: freshness cannot be established, refuse before verify.
    let resp = webhooks_router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/square")
                .header("x-square-hmacsha256-signature", "AAAA")
                .body(Body::from(r#"{"event_id":"e1"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Validly signed but structurally invalid event body.
    let created_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let payload = format!(r#"{{"created_at":"{created_at}"}}"#);
    let signature = square_signature(payload.as_bytes(), url, secret);
    let resp = webhooks_router(state)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/square")
                .header("x-square-hmacsha256-signature", &signature)
                .body(Body::from(payload))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn stripe_signed_garbage_and_missing_payment_id_are_400() {
    let secret = "whsec_400";
    let state = test_state_with_stripe(secret);
    // Signed, parseable JSON, but not a StripeEvent shape.
    let payload = br#"{"hello":"world"}"#;
    let signature = stripe_signature(payload, secret);
    let resp = webhooks_router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/stripe")
                .header("Stripe-Signature", &signature)
                .body(Body::from(payload.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // Paid type+status but no pi_ id anywhere: refuse, never guess a sale.
    let payload = br#"{"id":"evt_no_pi","type":"payment_intent.succeeded","data":{"object":{"id":"ch_123","status":"succeeded","amount":1000,"currency":"usd"}}}"#;
    let signature = stripe_signature(payload, secret);
    let resp = webhooks_router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/stripe")
                .header("Stripe-Signature", &signature)
                .body(Body::from(payload.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(finalize_queue_count(&state).await, 0);
}

#[tokio::test]
async fn stripe_charge_captured_real_shape_finalizes_only_full_capture() {
    // A real Stripe Charge object never carries status "captured": its
    // status enum is succeeded/pending/failed, capture is the boolean
    // `captured`, and the money actually taken is `amount_captured`
    // (which is below `amount` on a partial capture). The gate must
    // read that shape: a full capture finalises, a partial or
    // uncaptured charge must not finalise a sale it did not pay for.
    let state = test_state_with_stripe("whsec_charge_captured");
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_charge_captured", "sale-charge-captured");
    }
    // Seeded payment row is 1000 USD.
    for (event_id, object) in [
        (
            "evt_charge_partial",
            serde_json::json!({
                "id": "ch_partial", "payment_intent": "pi_charge_captured",
                "amount": 1000, "amount_captured": 400, "captured": true,
                "currency": "usd", "status": "succeeded",
            }),
        ),
        (
            "evt_charge_uncaptured",
            serde_json::json!({
                "id": "ch_uncaptured", "payment_intent": "pi_charge_captured",
                "amount": 1000, "amount_captured": 0, "captured": false,
                "currency": "usd", "status": "succeeded",
            }),
        ),
    ] {
        let (status, json) =
            post_stripe_payment_object(&state, event_id, "charge.captured", object).await;
        assert_eq!(status, StatusCode::OK, "{event_id} must be acknowledged");
        assert_eq!(json["status"], "ignored", "{event_id} must not finalise");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);

    let full = serde_json::json!({
        "id": "ch_full", "payment_intent": "pi_charge_captured",
        "amount": 1000, "amount_captured": 1000, "captured": true,
        "currency": "usd", "status": "succeeded",
    });
    let (status, json) =
        post_stripe_payment_object(&state, "evt_charge_full", "charge.captured", full.clone())
            .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(json["sale_id"], "sale-charge-captured");
    assert_eq!(finalize_queue_count(&state).await, 1);

    // Redelivery of the same event id is deduplicated, not re-applied.
    let (status, json) =
        post_stripe_payment_object(&state, "evt_charge_full", "charge.captured", full).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "already_processed");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

async fn post_square_event(
    state: &CloudServerState,
    payload: &str,
    signature: &str,
) -> (StatusCode, serde_json::Value) {
    let resp = webhooks_router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/square")
                .header("Content-Type", "application/json")
                .header("x-square-hmacsha256-signature", signature)
                .body(Body::from(payload.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (status, json)
}

fn square_completed_payload(event_id: &str, payment_id: &str) -> String {
    let created_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    format!(
        r#"{{"merchant_id":"m_001","type":"payment.updated","event_id":"{event_id}","created_at":"{created_at}","data":{{"type":"payment","id":"{payment_id}","object":{{"payment":{{"id":"{payment_id}","status":"COMPLETED","amount_money":{{"amount":1000,"currency":"USD"}}}}}}}}}}"#
    )
}

#[tokio::test]
async fn square_invalid_signature_is_401_and_does_not_burn_the_event_id() {
    // A forged delivery must be refused AND leave no dedup row: if the
    // refusal recorded the event id, the genuine redelivery that
    // follows would be swallowed as already_processed and the paid
    // sale would never finalise.
    let secret = "sq0csp-invalid-sig-key";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_square_badsig", "sale-square-badsig");
    }
    let payload = square_completed_payload("evt_sq_badsig", "pmt_square_badsig");

    let (status, _) = post_square_event(
        &state,
        &payload,
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(finalize_queue_count(&state).await, 0);

    let signature = square_signature(payload.as_bytes(), url, secret);
    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(json["sale_id"], "sale-square-badsig");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

#[tokio::test]
async fn square_duplicate_delivery_finalizes_once() {
    // Square delivers at-least-once; the same event id twice must
    // enqueue exactly one finalize_sale.
    let secret = "sq0csp-duplicate-key";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_square_dup", "sale-square-dup");
    }
    let payload = square_completed_payload("evt_sq_dup", "pmt_square_dup");
    let signature = square_signature(payload.as_bytes(), url, secret);

    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");

    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "already_processed");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

// ── Failure-injection: Postgres and SQLite error arms ───────────────

/// A pool whose backend refuses connections immediately: every `get()`
/// fails, so each call site's `map_err` arm runs without a live database.
fn unreachable_pg_pool() -> deadpool_postgres::Pool {
    use deadpool_postgres::Manager;
    use std::str::FromStr;

    let config =
        tokio_postgres::Config::from_str("postgres://postgres:postgres@127.0.0.1:1/postgres")
            .expect("valid dead pool URL");
    let manager = Manager::new(config, tokio_postgres::NoTls);
    deadpool_postgres::Pool::builder(manager)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .max_size(1)
        .wait_timeout(Some(std::time::Duration::from_millis(200)))
        .create_timeout(Some(std::time::Duration::from_millis(200)))
        .build()
        .expect("dead pool build")
}

fn dead_pg_state() -> CloudServerState {
    let mut state = test_state();
    state.pg = Some(unreachable_pg_pool());
    state
}

#[tokio::test]
async fn subscription_mapping_write_with_dead_pg_is_500() {
    let state = dead_pg_state();
    let (status, message) =
        record_stripe_customer_mapping(&state, "cus_dead_pg_write", "t-dead-pg-write")
            .await
            .expect_err("an unreachable mapping store must not record silently");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to record stripe customer mapping"),
        "got {message:?}"
    );
}

#[tokio::test]
async fn subscription_mapping_lookup_with_dead_pg_is_500() {
    let state = dead_pg_state();
    let object = serde_json::json!({ "customer": "cus_dead_pg_lookup" });
    let (status, message) = resolve_subscription_tenant(&state, &object)
        .await
        .expect_err("an unreachable mapping store must not resolve silently");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to look up stripe customer mapping"),
        "got {message:?}"
    );
}

#[tokio::test]
async fn dedup_read_with_dead_pg_is_500() {
    let state = dead_pg_state();
    let (status, message) = event_already_processed(&state, "evt_dead_pg_dedup")
        .await
        .expect_err("a dedup read that cannot connect must not answer like a new event");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to read the webhook dedup state"),
        "got {message:?}"
    );
}

#[tokio::test]
async fn dedup_record_with_dead_pg_is_500() {
    let state = dead_pg_state();
    let (status, message) = record_event_processed(
        &state,
        "evt_dead_pg_record",
        "stripe",
        Some("payment_intent.succeeded"),
    )
    .await
    .expect_err("a dedup write that cannot connect must not answer as recorded");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to acquire database connection"),
        "got {message:?}"
    );
}

#[tokio::test]
async fn sale_lookup_with_dead_pg_is_500() {
    let state = dead_pg_state();
    let (status, message) = lookup_sale_by_gateway_reference(&state, "pi_dead_pg")
        .await
        .expect_err("a lookup that cannot connect must not answer as a missing sale");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to acquire database connection"),
        "got {message:?}"
    );
}

#[tokio::test]
async fn enqueue_with_dead_pg_is_500() {
    let state = dead_pg_state();
    let (status, message) = enqueue_finalize_sale(&state, "sale-dead-pg", "t-dead-pg")
        .await
        .expect_err("an enqueue that cannot connect must not answer as accepted");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to enqueue finalize_sale"),
        "got {message:?}"
    );
}

#[test]
fn base64_padding_in_data_positions_is_refused() {
    // Padding only belongs in the last two positions of the final quartet;
    // a '=' in a data position would silently decode as a zero sextet.
    assert_eq!(decode_base64("=AAA"), None);
    assert_eq!(decode_base64("A=AA"), None);
    assert_eq!(decode_base64("A==="), None);
    assert!(decode_base64("AAAA").is_some());
    assert!(decode_base64("AA==").is_some());
}

#[tokio::test]
async fn subscription_mapping_write_failure_sqlite_is_500() {
    let state = test_state();
    {
        let conn = state.db.lock().await;
        conn.execute("DROP TABLE stripe_customers", [])
            .expect("drop stripe_customers");
    }
    let (status, message) =
        record_stripe_customer_mapping(&state, "cus_sqlite_fail_write", "t-sqlite-fail")
            .await
            .expect_err("a broken mapping write must not record silently");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to record stripe customer mapping"),
        "got {message:?}"
    );
}

#[tokio::test]
async fn subscription_mapping_lookup_failure_sqlite_is_500() {
    let state = test_state();
    {
        let conn = state.db.lock().await;
        conn.execute("DROP TABLE stripe_customers", [])
            .expect("drop stripe_customers");
    }
    let object = serde_json::json!({ "customer": "cus_sqlite_fail_lookup" });
    let (status, message) = resolve_subscription_tenant(&state, &object)
        .await
        .expect_err("a broken mapping read must not resolve silently");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to look up stripe customer mapping"),
        "got {message:?}"
    );
}

#[tokio::test]
async fn subscription_plan_update_failure_sqlite_is_500() {
    let mut state = test_state();
    state.stripe_pro_price_ids = vec!["price_pro_test".to_owned()];
    {
        let conn = state.db.lock().await;
        conn.execute("DROP TABLE tenant_plans", [])
            .expect("drop tenant_plans");
    }
    // No `customer` field: tenant resolution from metadata succeeds without
    // touching `stripe_customers`, so the plan write is the failing step.
    let event = StripeEvent {
        id: "evt_sqlite_plan_fail".into(),
        r#type: "customer.subscription.created".into(),
        created: Some(1_700_000_000),
        data: StripeEventData {
            object: serde_json::json!({
                "id": "sub_sqlite_plan_fail",
                "status": "active",
                "metadata": { "tenant_id": "t-sqlite-plan-fail" },
                "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
            }),
        },
    };
    let (status, message) = handle_subscription_event(&state, &event)
        .await
        .expect_err("a failed plan write must not answer accepted");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to set tenant plan"),
        "got {message:?}"
    );
}

#[tokio::test]
async fn enqueue_failure_sqlite_is_500() {
    let state = test_state();
    {
        let conn = state.db.lock().await;
        conn.execute("DROP TABLE offline_queue", [])
            .expect("drop offline_queue");
    }
    let (status, message) = enqueue_finalize_sale(&state, "sale-sqlite-fail", "t-sqlite-fail")
        .await
        .expect_err("a failed enqueue must not answer accepted");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to enqueue finalize_sale"),
        "got {message:?}"
    );
}

/// Postgres error arms that need real `pool.get()` success followed by a
/// failing statement: one throwaway database with each table dropped in turn.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_webhook_pg_failures_are_500_not_silent() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let admin_pool = match crate::db::DbPool::connect_postgres(&url, false, 5, false).await {
        Ok(crate::db::DbPool::Postgres(p)) => p,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG webhook failure test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let admin = admin_pool.get().await.expect("admin client");

    // Sweep stale throwaway DBs from crashed runs, excluding any this
    // process is currently creating.
    let own_prefix = format!("oz_wh_fail_{}_", std::process::id());
    let stale: Vec<String> = admin
        .query(
            "SELECT d.datname FROM pg_database d
             WHERE d.datname LIKE 'oz_wh_fail_%'
               AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a WHERE a.datname = d.datname)",
            &[],
        )
        .await
        .expect("stale database query")
        .iter()
        .map(|r| r.get::<_, String>(0))
        .filter(|name| !name.starts_with(&own_prefix))
        .collect();
    for d in &stale {
        let _ = admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
            .await;
    }

    let db_name = format!(
        "oz_wh_fail_{}_{}",
        std::process::id(),
        uuid::Uuid::now_v7().simple()
    );
    admin
        .batch_execute(&format!("CREATE DATABASE {db_name}"))
        .await
        .expect("create throwaway database");
    let (base, _old_db) = url
        .rsplit_once('/')
        .expect("OZ_TEST_PG_URL must carry a database path");
    let db_url = format!("{base}/{db_name}");
    let schema_pool = match crate::db::DbPool::connect_postgres(&db_url, false, 5, true).await {
        Ok(crate::db::DbPool::Postgres(p)) => p,
        _ => unreachable!("schema pool is postgres"),
    };
    let state = CloudServerState {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: Some(schema_pool.clone()),
        started_at: Instant::now(),
        health_depth_cache: crate::HealthDepthCache::default(),
        stripe_webhook_secret: Some("whsec_pg_fail".into()),
        square_webhook_signature_key: None,
        square_webhook_url: None,
        midtrans_server_key: None,
        midtrans_sandbox: false,
        midtrans_qris_acquirer: None,
        stripe_pro_price_ids: vec!["price_pro_test".to_owned()],
    };

    // 1. Missing stripe_customers: the metadata write and the mapping read
    //    must surface as 500 naming the operation, not as "no tenant".
    {
        let client = schema_pool.get().await.expect("schema client");
        client
            .batch_execute("DROP TABLE stripe_customers")
            .await
            .expect("drop stripe_customers");
    }
    let (status, message) =
        record_stripe_customer_mapping(&state, "cus_pg_fail_write", "t-pg-fail")
            .await
            .expect_err("a failed mapping write must not record silently");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to record stripe customer mapping"),
        "got {message:?}"
    );
    let lookup_object = serde_json::json!({ "customer": "cus_pg_fail_lookup" });
    let (status, message) = resolve_subscription_tenant(&state, &lookup_object)
        .await
        .expect_err("a failed mapping read must not resolve silently");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to look up stripe customer mapping"),
        "got {message:?}"
    );

    // 2. Missing tenant_plans: a resolved subscription must not report
    //    "unchanged" when the plan write itself fails.
    {
        let client = schema_pool.get().await.expect("schema client");
        client
            .batch_execute("DROP TABLE tenant_plans")
            .await
            .expect("drop tenant_plans");
    }
    let event = StripeEvent {
        id: format!("evt_pg_fail_plan_{}", uuid::Uuid::now_v7()),
        r#type: "customer.subscription.created".into(),
        created: Some(1_700_000_000),
        data: StripeEventData {
            object: serde_json::json!({
                "id": "sub_pg_fail",
                "status": "active",
                "metadata": { "tenant_id": "t-pg-fail-plan" },
                "items": { "data": [{ "price": { "id": "price_pro_test" } }] },
            }),
        },
    };
    let (status, message) = handle_subscription_event(&state, &event)
        .await
        .expect_err("a failed plan write must not answer accepted");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to set tenant plan"),
        "got {message:?}"
    );

    // 3. Missing processed_webhooks: the dedup read and write both fail closed.
    {
        let client = schema_pool.get().await.expect("schema client");
        client
            .batch_execute("DROP TABLE processed_webhooks")
            .await
            .expect("drop processed_webhooks");
    }
    let (status, message) = event_already_processed(&state, "evt_pg_fail_dedup")
        .await
        .expect_err("a failed dedup read must not answer like a new event");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to read the webhook dedup state"),
        "got {message:?}"
    );
    let (status, message) = record_event_processed(
        &state,
        "evt_pg_fail_dedup",
        "stripe",
        Some("payment_intent.succeeded"),
    )
    .await
    .expect_err("a failed dedup write must not answer as recorded");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to record the webhook event as processed"),
        "got {message:?}"
    );

    // 4. Missing payments: the sale lookup is 500, not a permanent 404.
    {
        let client = schema_pool.get().await.expect("schema client");
        client
            .batch_execute("DROP TABLE payments")
            .await
            .expect("drop payments");
    }
    let (status, message) = lookup_sale_by_gateway_reference(&state, "pi_pg_fail")
        .await
        .expect_err("a failed sale lookup must not answer as a missing sale");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to read the gateway reference mapping"),
        "got {message:?}"
    );

    // 5. Missing offline_queue: the finalize enqueue failure is a 500.
    {
        let client = schema_pool.get().await.expect("schema client");
        client
            .batch_execute("DROP TABLE offline_queue")
            .await
            .expect("drop offline_queue");
    }
    let (status, message) = enqueue_finalize_sale(&state, "sale-pg-fail", "t-pg-fail")
        .await
        .expect_err("a failed enqueue must not answer as accepted");
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        message.contains("failed to enqueue finalize_sale"),
        "got {message:?}"
    );

    drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(schema_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(admin_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway database");
}

/// Malformed or unverifiable Midtrans notifications are refused before any
/// ledger read: an unsupported signature scheme must not settle even when
/// the SHA512 itself is genuine, a missing/non-hex/short signature is a
/// 401 (never a fall-through to an unverified path), and a numeric
/// `gross_amount` is a 400 — the amount stays a string exactly as signed,
/// so re-canonicalising a number can never manufacture a settlement.
#[tokio::test]
async fn midtrans_unverifiable_notifications_are_refused_before_the_ledger() {
    let state = midtrans_state();
    issue_order(&state, "QRIS-refuse", 15000).await;
    let sig = midtrans_sig("QRIS-refuse", "200", "15000.00", MID_KEY);

    let mut unsupported = settlement_body("QRIS-refuse", "15000.00", &sig);
    unsupported["signature_type"] = serde_json::json!("sha256");
    let mut missing_sig = settlement_body("QRIS-refuse", "15000.00", &sig);
    missing_sig
        .as_object_mut()
        .expect("settlement body is an object")
        .remove("signature_key");
    let mut numeric_gross = settlement_body("QRIS-refuse", "15000.00", &sig);
    numeric_gross["gross_amount"] = serde_json::json!(15000.00);
    let mut missing_order = settlement_body("QRIS-refuse", "15000.00", &sig);
    missing_order
        .as_object_mut()
        .expect("settlement body is an object")
        .remove("order_id");

    let cases = [
        (
            unsupported,
            StatusCode::UNAUTHORIZED,
            "unsupported signature_type",
        ),
        (
            missing_sig,
            StatusCode::UNAUTHORIZED,
            "missing signature_key",
        ),
        (
            settlement_body("QRIS-refuse", "15000.00", "not-hex-at-all"),
            StatusCode::UNAUTHORIZED,
            "invalid webhook signature",
        ),
        (
            settlement_body("QRIS-refuse", "15000.00", "abcd"),
            StatusCode::UNAUTHORIZED,
            "invalid webhook signature",
        ),
        (
            numeric_gross,
            StatusCode::BAD_REQUEST,
            "invalid notification body",
        ),
        (
            missing_order,
            StatusCode::BAD_REQUEST,
            "invalid notification body",
        ),
    ];
    for (body, want_status, want_message) in cases {
        let resp = notify(state.clone(), body).await;
        assert_eq!(resp.status(), want_status);
        let text = String::from_utf8(
            resp.into_body()
                .collect()
                .await
                .expect("response body")
                .to_bytes()
                .to_vec(),
        )
        .expect("utf8 response body");
        assert!(
            text.contains(want_message),
            "expected {want_message:?} in {text:?}"
        );
    }

    // Not even JSON: same 400 refusal, nothing recorded.
    let resp = webhooks_router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/webhooks/midtrans")
                .header("Content-Type", "application/json")
                .body(Body::from("{not json"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    assert_eq!(queue_depth(&state).await, 0);
    let ledger = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert_eq!(
        ledger.lookup("QRIS-refuse").await.unwrap().unwrap().status,
        "issued",
        "a refused notification must not touch the ledger row"
    );
}

/// The notification's `Debug` is the redacted impl the secret-debug gate
/// relies on: the signature value must never print, while the routing
/// fields stay visible for logs. The scheme name is case-insensitive, so
/// a genuine `SHA512` declaration still settles.
#[tokio::test]
async fn midtrans_notification_debug_redacts_signature_and_scheme_case_is_free() {
    let sig = midtrans_sig("QRIS-upper", "200", "15000.00", MID_KEY);
    let mut body = settlement_body("QRIS-upper", "15000.00", &sig);
    body["signature_type"] = serde_json::json!("SHA512");

    let parsed: MidtransNotification =
        serde_json::from_value(body.clone()).expect("settlement body parses");
    let debug = format!("{parsed:?}");
    assert!(debug.contains("QRIS-upper"), "got {debug}");
    assert!(debug.contains("<redacted>"), "got {debug}");
    assert!(
        !debug.contains(&sig),
        "signature value leaked into Debug: {debug}"
    );

    let state = midtrans_state();
    issue_order(&state, "QRIS-upper", 15000).await;
    let resp = notify(state.clone(), body).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(queue_depth(&state).await, 1);
}

/// A blank event id is not an identity: recording dedup under "" (or
/// whitespace) makes every later blank-id delivery a false
/// already-processed, so a paid sale silently never finalises.
/// Blank ids must refuse 400 before any side effect or dedup row,
/// and a genuine event afterwards must still finalise.
#[tokio::test]
async fn stripe_blank_event_id_is_refused_and_burns_nothing() {
    let secret = "whsec_blank_event_id";
    let state = test_state_with_stripe(secret);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_blank_event", "sale-blank-event");
    }
    for blank in ["", "   "] {
        let (status, body) = post_stripe_event(&state, blank, "pi_blank_event").await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "blank event id {blank:?} must refuse, got {body}"
        );
    }
    assert_eq!(finalize_queue_count(&state).await, 0);
    {
        let conn = state.db.lock().await;
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM processed_webhooks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "a refused blank id must leave no dedup row");
    }
    let (status, body) = post_stripe_event(&state, "evt_blank_then_real", "pi_blank_event").await;
    assert_eq!(status, StatusCode::OK, "genuine event after blanks: {body}");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

/// Square twin: a blank event_id must not finalise or burn the shared
/// blank dedup key, and a blank payment id (data.id) is a malformed
/// delivery (400), not a missing sale (404) the provider retries.
#[tokio::test]
async fn square_blank_event_or_payment_id_is_refused_and_burns_nothing() {
    let secret = "sq0csp-blank-id-key";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_square_blank", "sale-square-blank");
    }
    for payload in [
        square_completed_payload("", "pmt_square_blank"),
        square_completed_payload("   ", "pmt_square_blank"),
        square_completed_payload("evt_sq_blank_payment", ""),
        square_completed_payload("evt_sq_blank_payment_ws", "  "),
    ] {
        let signature = square_signature(payload.as_bytes(), url, secret);
        let (status, json) = post_square_event(&state, &payload, &signature).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "blank identity must refuse 400, got {json}"
        );
    }
    assert_eq!(finalize_queue_count(&state).await, 0);
    {
        let conn = state.db.lock().await;
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM processed_webhooks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "refused blank ids must leave no dedup row");
    }
    let payload = square_completed_payload("evt_sq_blank_then_real", "pmt_square_blank");
    let signature = square_signature(payload.as_bytes(), url, secret);
    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK, "genuine event after blanks: {json}");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

/// Blank subscription identities are not tenants or customers: a
/// blank metadata tenant must not receive a plan (or poison the
/// customer mapping with a blank tenant), and a blank customer id
/// must neither record nor look up a mapping. Resolution falls
/// through to the next real identity, or to None (ignored).
#[tokio::test]
async fn blank_subscription_identities_never_resolve_or_record() {
    let state = test_state();
    // Seed a real mapping the blank-tenant event should fall through to.
    {
        let conn = state.db.lock().await;
        kasirmu_core::Store::new(&conn)
            .set_stripe_customer("cus_blank_meta", "t-real-tenant")
            .unwrap();
    }
    let object = serde_json::json!({
        "customer": "cus_blank_meta",
        "metadata": { "tenant_id": "   " },
    });
    assert_eq!(
        resolve_subscription_tenant(&state, &object)
            .await
            .unwrap()
            .0,
        Some("t-real-tenant".to_owned()),
        "blank metadata tenant falls through to the customer mapping"
    );
    {
        let conn = state.db.lock().await;
        assert_eq!(
            kasirmu_core::Store::new(&conn)
                .get_tenant_for_stripe_customer("cus_blank_meta")
                .unwrap(),
            Some("t-real-tenant".to_owned()),
            "the mapping must not be poisoned with the blank tenant"
        );
    }

    // Blank tenant with no customer resolves to nobody.
    let object = serde_json::json!({ "metadata": { "tenant_id": "" } });
    assert_eq!(
        resolve_subscription_tenant(&state, &object).await.unwrap(),
        (None, None)
    );

    // Blank customer records no mapping and resolves to nobody;
    // a real tenant with a blank customer still resolves, unrecorded.
    let object = serde_json::json!({ "customer": "  " });
    assert_eq!(
        resolve_subscription_tenant(&state, &object).await.unwrap(),
        (None, None)
    );
    let object = serde_json::json!({
        "customer": "",
        "metadata": { "tenant_id": "t-blank-customer" },
    });
    assert_eq!(
        resolve_subscription_tenant(&state, &object).await.unwrap(),
        (Some("t-blank-customer".to_owned()), None),
        "a blank customer names no mapping to record"
    );
    {
        let conn = state.db.lock().await;
        let store = kasirmu_core::Store::new(&conn);
        assert_eq!(store.get_tenant_for_stripe_customer("").unwrap(), None);
        assert_eq!(store.get_tenant_for_stripe_customer("  ").unwrap(), None);
    }
}

/// Padded Stripe metadata tenant is trimmed before it resolves or is
/// recorded: the plan and the customer mapping must land on the tenant
/// every other door names, not on a padded lookalike.
#[tokio::test]
async fn padded_metadata_tenant_resolves_and_records_trimmed() {
    let state = test_state();
    let object = serde_json::json!({
        "customer": "cus_padded_meta",
        "metadata": { "tenant_id": "  t-padded-tenant  " },
    });
    let (resolved, pending) = resolve_subscription_tenant(&state, &object).await.unwrap();
    assert_eq!(
        resolved,
        Some("t-padded-tenant".to_owned()),
        "padded metadata tenant must resolve trimmed"
    );
    let (customer, tenant) = pending.expect("metadata names a mapping to record");
    record_stripe_customer_mapping(&state, &customer, &tenant)
        .await
        .unwrap();
    let conn = state.db.lock().await;
    assert_eq!(
        kasirmu_core::Store::new(&conn)
            .get_tenant_for_stripe_customer("cus_padded_meta")
            .unwrap(),
        Some("t-padded-tenant".to_owned()),
        "the customer mapping must record the trimmed tenant"
    );
}

/// Out-of-order money-back notifications win over a delayed settlement.
///
/// Midtrans does not guarantee notification order: a `refund`/`void` can be
/// delivered (and recorded) before the `settlement` notification for the
/// same order arrives. The money has gone back to the customer, so the
/// late settlement must NOT enqueue `finalize_sale` — finalizing would
/// complete the sale and deduct stock for a payment that was returned.
/// `refund`/`void` are therefore terminal ledger statuses, like
/// `settlement` itself. (`partial_refund` is terminal too — see
/// `midtrans_partial_refund_is_terminal_for_finalizing_the_full_sale`.)
#[tokio::test]
async fn midtrans_settlement_after_refund_or_void_never_finalizes() {
    for money_back in ["refund", "void"] {
        let state = midtrans_state();
        let order = format!("QRIS-back-{money_back}");
        issue_order(&state, &order, 15000).await;
        // Money-back notification first (signed status_code 200, as
        // Midtrans sends for refund/void).
        let sig = midtrans_sig(&order, "200", "15000.00", MID_KEY);
        let resp = notify(
            state.clone(),
            serde_json::json!({
                "order_id": order,
                "transaction_status": money_back,
                "status_code": "200",
                "gross_amount": "15000.00",
                "signature_type": "sha512",
                "signature_key": sig,
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(queue_depth(&state).await, 0);

        // The delayed settlement notification for the same order.
        let resp = notify(state.clone(), settlement_body(&order, "15000.00", &sig)).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let json: serde_json::Value =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(
            json["status"], "already_processed",
            "settlement after {money_back} must be treated as already processed"
        );
        assert_eq!(
            queue_depth(&state).await,
            0,
            "settlement after {money_back} must not enqueue finalize_sale"
        );
        let l = LedgerDb {
            db: state.db.clone(),
            pg: None,
        };
        assert_eq!(
            l.lookup(&order).await.unwrap().unwrap().status,
            money_back,
            "the {money_back} record must survive the late settlement"
        );
    }
}

/// A signed `partial_refund` recorded before the delayed settlement
/// must block finalizing the FULL sale, exactly as a partial refund
/// blocks the Stripe/Square twins: the net kept is below the issued
/// gross, so finalizing records a full sale (and deducts full stock)
/// for money already returned. `partial_refund` is therefore
/// terminal for finalizing, like `refund`/`void`. The mirror flip
/// guard applies too: `transaction_status` is unsigned, so a genuine
/// pending (signed 201) flipped to `partial_refund` must not mint
/// that terminal record and eat a later genuine settlement. And a
/// `partial_refund` arriving AFTER settlement must not enqueue a
/// second finalize or rewrite the settled ledger row (reversing an
/// already-finalized sale is a separate design decision).
#[tokio::test]
async fn midtrans_partial_refund_is_terminal_for_finalizing_the_full_sale() {
    // partial_refund first, delayed settlement second: no finalize.
    let state = midtrans_state();
    issue_order(&state, "QRIS-partial-first", 15000).await;
    let sig = midtrans_sig("QRIS-partial-first", "200", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        serde_json::json!({
            "order_id": "QRIS-partial-first",
            "transaction_status": "partial_refund",
            "status_code": "200",
            "gross_amount": "15000.00",
            "signature_type": "sha512",
            "signature_key": sig,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(queue_depth(&state).await, 0);
    let resp = notify(
        state.clone(),
        settlement_body("QRIS-partial-first", "15000.00", &sig),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let json: serde_json::Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        json["status"], "already_processed",
        "settlement after partial_refund must be treated as already processed"
    );
    assert_eq!(
        queue_depth(&state).await,
        0,
        "settlement after partial_refund must not enqueue finalize_sale for the full gross"
    );
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert_eq!(
        l.lookup("QRIS-partial-first")
            .await
            .unwrap()
            .unwrap()
            .status,
        "partial_refund",
        "the partial_refund record must survive the late settlement"
    );

    // Flipped pending (signed 201) cannot mint the terminal record.
    let state = midtrans_state();
    issue_order(&state, "QRIS-partial-flipped", 15000).await;
    let flipped_sig = midtrans_sig("QRIS-partial-flipped", "201", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        serde_json::json!({
            "order_id": "QRIS-partial-flipped",
            "transaction_status": "partial_refund",
            "status_code": "201",
            "gross_amount": "15000.00",
            "signature_type": "sha512",
            "signature_key": flipped_sig,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert_ne!(
        l.lookup("QRIS-partial-flipped")
            .await
            .unwrap()
            .unwrap()
            .status,
        "partial_refund",
        "a partial_refund flipped onto signed code 201 must not become terminal"
    );
    let settle_sig = midtrans_sig("QRIS-partial-flipped", "200", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        settlement_body("QRIS-partial-flipped", "15000.00", &settle_sig),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        queue_depth(&state).await,
        1,
        "genuine settlement after a flipped partial_refund must finalize"
    );

    // Settlement first, partial_refund second: exactly one finalize,
    // settled row not rewritten.
    let state = midtrans_state();
    issue_order(&state, "QRIS-partial-after", 15000).await;
    let sig = midtrans_sig("QRIS-partial-after", "200", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        settlement_body("QRIS-partial-after", "15000.00", &sig),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(queue_depth(&state).await, 1);
    let resp = notify(
        state.clone(),
        serde_json::json!({
            "order_id": "QRIS-partial-after",
            "transaction_status": "partial_refund",
            "status_code": "200",
            "gross_amount": "15000.00",
            "signature_type": "sha512",
            "signature_key": sig,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        queue_depth(&state).await,
        1,
        "partial_refund after settlement must not enqueue a second finalize"
    );
    let l = LedgerDb {
        db: state.db.clone(),
        pg: None,
    };
    assert_eq!(
        l.lookup("QRIS-partial-after")
            .await
            .unwrap()
            .unwrap()
            .status,
        "settlement",
        "partial_refund after settlement must not rewrite the settled row"
    );
}

/// The mirror image: `expire` then a signed settlement is a late-paid
/// order (paid just before expiry, notifications crossed) — the money
/// DID arrive, so the settlement must still finalize. Pins `expire`
/// (and by extension `cancel`/`pending`) as non-terminal so the
/// money-back terminal set cannot grow by accident.
#[tokio::test]
async fn midtrans_settlement_after_expire_still_finalizes() {
    let state = midtrans_state();
    issue_order(&state, "QRIS-late-paid", 15000).await;
    let expire_sig = midtrans_sig("QRIS-late-paid", "203", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        serde_json::json!({
            "order_id": "QRIS-late-paid",
            "transaction_status": "expire",
            "status_code": "203",
            "gross_amount": "15000.00",
            "signature_type": "sha512",
            "signature_key": expire_sig,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(queue_depth(&state).await, 0);

    let sig = midtrans_sig("QRIS-late-paid", "200", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        settlement_body("QRIS-late-paid", "15000.00", &sig),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        queue_depth(&state).await,
        1,
        "a signed settlement after expire is late-paid money and must finalize"
    );
}

/// A flipped non-settled notification must not mint a terminal
/// money-back record. `transaction_status` is unsigned, so anyone
/// holding one genuine pending (signed code 201) or expire (203)
/// notification can replay it with the status flipped to
/// `refund`/`void`; recording that verbatim made the ledger terminal
/// and the later genuine settlement was answered `already_processed`
/// without finalizing — a paid sale eaten by a mutated copy. Genuine
/// refund/void notifications carry signed code 200 (see
/// `midtrans_settlement_after_refund_or_void_never_finalizes`), so a
/// money-back status on any other signed code is ignored untouched.
#[tokio::test]
async fn midtrans_flipped_pending_or_expire_cannot_mint_terminal_money_back() {
    for (money_back, signed_code) in [("refund", "201"), ("void", "203")] {
        let state = midtrans_state();
        let order = format!("QRIS-flipped-{money_back}");
        issue_order(&state, &order, 15000).await;
        let sig = midtrans_sig(&order, signed_code, "15000.00", MID_KEY);
        let resp = notify(
            state.clone(),
            serde_json::json!({
                "order_id": order,
                "transaction_status": money_back,
                "status_code": signed_code,
                "gross_amount": "15000.00",
                "signature_type": "sha512",
                "signature_key": sig,
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(queue_depth(&state).await, 0);
        let l = LedgerDb {
            db: state.db.clone(),
            pg: None,
        };
        assert_ne!(
            l.lookup(&order).await.unwrap().unwrap().status,
            money_back,
            "a {money_back} flipped onto signed code {signed_code} must not become terminal"
        );

        // The genuine settlement still lands and finalizes.
        let settle_sig = midtrans_sig(&order, "200", "15000.00", MID_KEY);
        let resp = notify(
            state.clone(),
            settlement_body(&order, "15000.00", &settle_sig),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            queue_depth(&state).await,
            1,
            "genuine settlement after a flipped {money_back} must finalize"
        );
    }
}

#[tokio::test]
async fn stripe_charge_captured_with_refund_never_finalizes_the_full_sale() {
    // Twin of the Midtrans flipped-refund fix, signed-body edition:
    // Stripe signs the whole body, so refund fields cannot be flipped
    // onto a genuine event — but a genuine signed charge object can
    // ARRIVE carrying them. A charge captured then refunded (fully or
    // partly) before this delivery is processed still reads
    // status=succeeded, captured=true, amount_captured=full; the
    // money actually kept is amount_captured - amount_refunded.
    // Finalizing on the gross figure records a full sale for money
    // already returned. A `refunded=true` flag with no amount, a
    // negative amount, or a non-integer amount is unreadable money
    // state and must fail closed the same way.
    let state = test_state_with_stripe("whsec_charge_refunded");
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_charge_refunded", "sale-charge-refunded");
    }
    // Seeded payment row is 1000 USD. The first delivery is blocked
    // by the net-amount gate and records refund evidence as terminal
    // for the intent, so later deliveries for the same intent are
    // refused as refunded before the amount gate.
    for (event_id, expected_reason, object) in [
        (
            "evt_charge_full_refund",
            "amount_currency_mismatch",
            serde_json::json!({
                "id": "ch_full_refund", "payment_intent": "pi_charge_refunded",
                "amount": 1000, "amount_captured": 1000, "captured": true,
                "amount_refunded": 1000, "refunded": true,
                "currency": "usd", "status": "succeeded",
            }),
        ),
        (
            "evt_charge_partial_refund",
            "refunded",
            serde_json::json!({
                "id": "ch_partial_refund", "payment_intent": "pi_charge_refunded",
                "amount": 1000, "amount_captured": 1000, "captured": true,
                "amount_refunded": 400, "refunded": false,
                "currency": "usd", "status": "succeeded",
            }),
        ),
        (
            "evt_charge_refunded_no_amount",
            "refunded",
            serde_json::json!({
                "id": "ch_refunded_no_amount", "payment_intent": "pi_charge_refunded",
                "amount": 1000, "amount_captured": 1000, "captured": true,
                "refunded": true,
                "currency": "usd", "status": "succeeded",
            }),
        ),
        (
            "evt_charge_refund_malformed",
            "refunded",
            serde_json::json!({
                "id": "ch_refund_malformed", "payment_intent": "pi_charge_refunded",
                "amount": 1000, "amount_captured": 1000, "captured": true,
                "amount_refunded": "1000", "refunded": true,
                "currency": "usd", "status": "succeeded",
            }),
        ),
    ] {
        let (status, json) =
            post_stripe_payment_object(&state, event_id, "charge.captured", object).await;
        assert_eq!(status, StatusCode::OK, "{event_id} must be acknowledged");
        assert_eq!(json["status"], "ignored", "{event_id} must not finalise");
        assert_eq!(json["reason"], expected_reason, "{event_id}");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);

    // An explicit zero refund is the ordinary captured charge and
    // still finalizes -- on a fresh intent, since the intent above
    // is terminally refunded.
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_charge_zero_refund", "sale-charge-zero-refund");
    }
    let (status, json) = post_stripe_payment_object(
        &state,
        "evt_charge_zero_refund",
        "charge.captured",
        serde_json::json!({
            "id": "ch_zero_refund", "payment_intent": "pi_charge_zero_refund",
            "amount": 1000, "amount_captured": 1000, "captured": true,
            "amount_refunded": 0, "refunded": false,
            "currency": "usd", "status": "succeeded",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

#[tokio::test]
async fn square_completed_payment_with_refund_never_finalizes_the_full_sale() {
    // Square twin: payment.updated is re-sent when a payment changes,
    // including a refund, and the payment object stays COMPLETED with
    // amount_money at the gross figure while refunded_money carries
    // what went back. If the pre-refund delivery was missed or this
    // post-refund update is the first one processed, finalizing on
    // amount_money alone records a full sale for returned money (and
    // a post-refund update after a finalize would enqueue a second
    // finalize_sale). Net kept must equal the issued amount; a
    // malformed or foreign-currency refunded_money fails closed.
    let secret = "sq0csp-refunded-key";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_square_refunded", "sale-square-refunded");
    }
    // Seeded payment row is 1000 USD. The first delivery is blocked
    // by the net-amount gate and records refund evidence as terminal
    // for the payment, so later deliveries for the same payment are
    // refused as refunded before the amount gate.
    for (event_id, expected_reason, refunded_money) in [
        (
            "evt_sq_full_refund",
            "amount_currency_mismatch",
            r#","refunded_money":{"amount":1000,"currency":"USD"}"#,
        ),
        (
            "evt_sq_partial_refund",
            "refunded",
            r#","refunded_money":{"amount":400,"currency":"USD"}"#,
        ),
        (
            "evt_sq_refund_malformed",
            "refunded",
            r#","refunded_money":{"amount":"1000","currency":"USD"}"#,
        ),
        (
            "evt_sq_refund_foreign",
            "refunded",
            r#","refunded_money":{"amount":400,"currency":"EUR"}"#,
        ),
    ] {
        let created_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let payload = format!(
            r#"{{"merchant_id":"m_001","type":"payment.updated","event_id":"{event_id}","created_at":"{created_at}","data":{{"type":"payment","id":"pmt_square_refunded","object":{{"payment":{{"id":"pmt_square_refunded","status":"COMPLETED","amount_money":{{"amount":1000,"currency":"USD"}}{refunded_money}}}}}}}}}"#
        );
        let signature = square_signature(payload.as_bytes(), url, secret);
        let (status, json) = post_square_event(&state, &payload, &signature).await;
        assert_eq!(status, StatusCode::OK, "{event_id} must be acknowledged");
        assert_eq!(json["status"], "ignored", "{event_id} must not finalise");
        assert_eq!(json["reason"], expected_reason, "{event_id}");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);

    // An explicit zero refund is the ordinary completed payment and
    // still finalizes -- on a fresh payment, since the payment above
    // is terminally refunded.
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_square_zero_refund", "sale-square-zero-refund");
    }
    let created_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let payload = format!(
        r#"{{"merchant_id":"m_001","type":"payment.updated","event_id":"evt_sq_zero_refund","created_at":"{created_at}","data":{{"type":"payment","id":"pmt_square_zero_refund","object":{{"payment":{{"id":"pmt_square_zero_refund","status":"COMPLETED","amount_money":{{"amount":1000,"currency":"USD"}},"refunded_money":{{"amount":0,"currency":"USD"}}}}}}}}}}"#
    );
    let signature = square_signature(payload.as_bytes(), url, secret);
    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

#[tokio::test]
async fn stripe_refund_seen_before_delayed_paid_event_never_finalizes() {
    // Out-of-order delivery, PaymentIntent edition: a charge is
    // captured and refunded, `charge.refunded` is processed first,
    // and only then does the delayed `payment_intent.succeeded`
    // arrive. A PaymentIntent object carries no refund fields, so
    // the gross `amount_received` reads as fully kept money and the
    // refund gate on that event alone cannot see the refund. The
    // same holds when the first delivery is a `charge.captured`
    // already carrying `amount_refunded` (blocked by the gate) and
    // the gross PaymentIntent event follows. Refund evidence for a
    // payment intent is terminal for finalizing its sale, the way a
    // recorded Midtrans refund blocks a delayed settlement.
    let state = test_state_with_stripe("whsec_refund_terminal");
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_refund_first", "sale-refund-first");
        seed_payment(&conn, "pi_refunded_capture", "sale-refunded-capture");
        seed_payment(&conn, "pi_unrelated_paid", "sale-unrelated-paid");
    }
    // Seeded payment rows are 1000 USD.
    let (status, json) = post_stripe_payment_object(
        &state,
        "evt_charge_refunded_first",
        "charge.refunded",
        serde_json::json!({
            "id": "ch_refund_first", "payment_intent": "pi_refund_first",
            "amount": 1000, "amount_captured": 1000, "captured": true,
            "amount_refunded": 1000, "refunded": true,
            "currency": "usd", "status": "succeeded",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ignored");
    assert_eq!(finalize_queue_count(&state).await, 0);

    let (status, json) = post_stripe_payment_object(
        &state,
        "evt_refunded_capture_first",
        "charge.captured",
        serde_json::json!({
            "id": "ch_refunded_capture", "payment_intent": "pi_refunded_capture",
            "amount": 1000, "amount_captured": 1000, "captured": true,
            "amount_refunded": 400, "refunded": false,
            "currency": "usd", "status": "succeeded",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ignored");
    assert_eq!(finalize_queue_count(&state).await, 0);

    // Delayed gross PaymentIntent events carry no refund fields.
    for (event_id, payment_id) in [
        ("evt_pi_delayed_after_refund", "pi_refund_first"),
        ("evt_pi_delayed_after_capture", "pi_refunded_capture"),
    ] {
        let (status, json) = post_stripe_payment_object(
            &state,
            event_id,
            "payment_intent.succeeded",
            serde_json::json!({
                "id": payment_id, "amount": 1000, "amount_received": 1000,
                "currency": "usd", "status": "succeeded",
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{event_id} must be acknowledged");
        assert_eq!(json["status"], "ignored", "{event_id} must not finalise");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);

    // An unrelated payment intent with no refund evidence still
    // finalizes: the terminal marker is per payment, not global.
    let (status, json) = post_stripe_payment_object(
        &state,
        "evt_pi_unrelated_paid",
        "payment_intent.succeeded",
        serde_json::json!({
            "id": "pi_unrelated_paid", "amount": 1000, "amount_received": 1000,
            "currency": "usd", "status": "succeeded",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

#[tokio::test]
async fn square_refund_seen_before_delayed_completed_payment_never_finalizes() {
    // Square twin of the Stripe refund-terminal fix: delivery order
    // is not guaranteed. A `refund.created`/`refund.updated` event
    // names its payment only inside `object.refund.payment_id`
    // (`data.id` is the refund id), and a delayed gross
    // `payment.updated` COMPLETED delivery created before the refund
    // carries no `refunded_money`/`refund_ids` for the net gate to
    // see. The same holds when the first delivery is a post-refund
    // `payment.updated` (blocked by the net gate) or one carrying
    // `refund_ids` with no readable `refunded_money`. Refund evidence
    // for a payment is terminal for finalizing its sale. A refund
    // that explicitly FAILED/REJECTED moved no money and is not
    // evidence.
    let secret = "sq0csp-refund-terminal-key";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_sq_refund_first", "sale-sq-refund-first");
        seed_payment(&conn, "pmt_sq_refunded_update", "sale-sq-refunded-update");
        seed_payment(&conn, "pmt_sq_refund_ids_only", "sale-sq-refund-ids-only");
        seed_payment(&conn, "pmt_sq_failed_refund", "sale-sq-failed-refund");
        seed_payment(&conn, "pmt_sq_unrelated_paid", "sale-sq-unrelated-paid");
    }
    // Seeded payment rows are 1000 USD.
    let created_at = || chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    // Refund event first: data.id is the refund, payment_id inside.
    let payload = serde_json::json!({
        "merchant_id": "m_001", "type": "refund.updated",
        "event_id": "evt_sq_refund_first", "created_at": created_at(),
        "data": {"type": "refund", "id": "rfnd_first", "object": {"refund": {
            "id": "rfnd_first", "payment_id": "pmt_sq_refund_first",
            "status": "COMPLETED",
            "amount_money": {"amount": 1000, "currency": "USD"},
        }}},
    })
    .to_string();
    let signature = square_signature(payload.as_bytes(), url, secret);
    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ignored");
    assert_eq!(finalize_queue_count(&state).await, 0);

    // Post-refund payment update first (net gate blocks it), and a
    // payment update carrying refund_ids but no refunded_money.
    for (event_id, payment_id, extra) in [
        (
            "evt_sq_refunded_update_first",
            "pmt_sq_refunded_update",
            serde_json::json!({"refunded_money": {"amount": 400, "currency": "USD"}}),
        ),
        (
            "evt_sq_refund_ids_only_first",
            "pmt_sq_refund_ids_only",
            serde_json::json!({"refund_ids": ["rfnd_ids_only"]}),
        ),
    ] {
        let mut payment = serde_json::json!({
            "id": payment_id, "status": "COMPLETED",
            "amount_money": {"amount": 1000, "currency": "USD"},
        });
        payment
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let payload = serde_json::json!({
            "merchant_id": "m_001", "type": "payment.updated",
            "event_id": event_id, "created_at": created_at(),
            "data": {"type": "payment", "id": payment_id,
                     "object": {"payment": payment}},
        })
        .to_string();
        let signature = square_signature(payload.as_bytes(), url, secret);
        let (status, json) = post_square_event(&state, &payload, &signature).await;
        assert_eq!(status, StatusCode::OK, "{event_id} must be acknowledged");
        assert_eq!(json["status"], "ignored", "{event_id} must not finalise");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);

    // A failed refund moved no money: not terminal evidence.
    let payload = serde_json::json!({
        "merchant_id": "m_001", "type": "refund.updated",
        "event_id": "evt_sq_refund_failed", "created_at": created_at(),
        "data": {"type": "refund", "id": "rfnd_failed", "object": {"refund": {
            "id": "rfnd_failed", "payment_id": "pmt_sq_failed_refund",
            "status": "FAILED",
            "amount_money": {"amount": 1000, "currency": "USD"},
        }}},
    })
    .to_string();
    let signature = square_signature(payload.as_bytes(), url, secret);
    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ignored");
    assert_eq!(finalize_queue_count(&state).await, 0);

    // Delayed gross COMPLETED deliveries carry no refund fields.
    for (event_id, payment_id) in [
        ("evt_sq_delayed_after_refund", "pmt_sq_refund_first"),
        ("evt_sq_delayed_after_update", "pmt_sq_refunded_update"),
        ("evt_sq_delayed_after_ids", "pmt_sq_refund_ids_only"),
    ] {
        let payload = serde_json::json!({
            "merchant_id": "m_001", "type": "payment.updated",
            "event_id": event_id, "created_at": created_at(),
            "data": {"type": "payment", "id": payment_id, "object": {"payment": {
                "id": payment_id, "status": "COMPLETED",
                "amount_money": {"amount": 1000, "currency": "USD"},
            }}},
        })
        .to_string();
        let signature = square_signature(payload.as_bytes(), url, secret);
        let (status, json) = post_square_event(&state, &payload, &signature).await;
        assert_eq!(status, StatusCode::OK, "{event_id} must be acknowledged");
        assert_eq!(json["status"], "ignored", "{event_id} must not finalise");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);

    // The failed-refund payment and an unrelated payment still
    // finalize: the marker is per payment and needs real evidence.
    for (event_id, payment_id) in [
        ("evt_sq_failed_refund_paid", "pmt_sq_failed_refund"),
        ("evt_sq_unrelated_paid", "pmt_sq_unrelated_paid"),
    ] {
        let payload = serde_json::json!({
            "merchant_id": "m_001", "type": "payment.updated",
            "event_id": event_id, "created_at": created_at(),
            "data": {"type": "payment", "id": payment_id, "object": {"payment": {
                "id": payment_id, "status": "COMPLETED",
                "amount_money": {"amount": 1000, "currency": "USD"},
            }}},
        })
        .to_string();
        let signature = square_signature(payload.as_bytes(), url, secret);
        let (status, json) = post_square_event(&state, &payload, &signature).await;
        assert_eq!(status, StatusCode::OK, "{event_id}");
        assert_eq!(json["status"], "accepted", "{event_id} must finalise");
    }
    assert_eq!(finalize_queue_count(&state).await, 2);
}

/// Chargeback twin of the partial-refund terminal rule: Midtrans
/// documents `settlement` -> `chargeback`/`partial_chargeback` as
/// money-back statuses, so a signed chargeback recorded before the
/// delayed settlement must block finalizing the full sale (the net
/// kept is below gross, or zero). The unsigned-status flip guard
/// applies too: a pending (signed 201) flipped to `chargeback` must
/// not mint the terminal record.
#[tokio::test]
async fn midtrans_chargeback_is_terminal_for_finalizing_the_full_sale() {
    for money_back in ["chargeback", "partial_chargeback"] {
        let state = midtrans_state();
        let order = format!("QRIS-back-{money_back}");
        issue_order(&state, &order, 15000).await;
        let sig = midtrans_sig(&order, "200", "15000.00", MID_KEY);
        let resp = notify(
            state.clone(),
            serde_json::json!({
                "order_id": order,
                "transaction_status": money_back,
                "status_code": "200",
                "gross_amount": "15000.00",
                "signature_type": "sha512",
                "signature_key": sig,
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(queue_depth(&state).await, 0);
        let resp = notify(state.clone(), settlement_body(&order, "15000.00", &sig)).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let json: serde_json::Value =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(
            json["status"], "already_processed",
            "settlement after {money_back} must be treated as already processed"
        );
        assert_eq!(
            queue_depth(&state).await,
            0,
            "settlement after {money_back} must not enqueue finalize_sale for the full gross"
        );
        let l = LedgerDb {
            db: state.db.clone(),
            pg: None,
        };
        assert_eq!(
            l.lookup(&order).await.unwrap().unwrap().status,
            money_back,
            "the {money_back} record must survive the late settlement"
        );
    }

    // Flipped pending (signed 201) cannot mint the terminal record.
    let state = midtrans_state();
    issue_order(&state, "QRIS-chargeback-flipped", 15000).await;
    let flipped_sig = midtrans_sig("QRIS-chargeback-flipped", "201", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        serde_json::json!({
            "order_id": "QRIS-chargeback-flipped",
            "transaction_status": "chargeback",
            "status_code": "201",
            "gross_amount": "15000.00",
            "signature_type": "sha512",
            "signature_key": flipped_sig,
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let settle_sig = midtrans_sig("QRIS-chargeback-flipped", "200", "15000.00", MID_KEY);
    let resp = notify(
        state.clone(),
        settlement_body("QRIS-chargeback-flipped", "15000.00", &settle_sig),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        queue_depth(&state).await,
        1,
        "genuine settlement after a flipped chargeback must finalize"
    );
}

#[tokio::test]
async fn stripe_dispute_seen_before_delayed_paid_event_never_finalizes() {
    // Dispute twin of the refund-terminal fix: a formal dispute
    // (`charge.dispute.created`, status `needs_response`) withdraws
    // the money, so a delayed gross `payment_intent.succeeded`
    // created before the dispute must not finalize the sale. The
    // same holds for a `charge.captured` already carrying
    // `disputed: true`. An inquiry (`warning_needs_response`, no
    // funds withdrawn) and a won dispute move no money back and
    // are not terminal evidence.
    let state = test_state_with_stripe("whsec_dispute_terminal");
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pi_dispute_first", "sale-dispute-first");
        seed_payment(&conn, "pi_disputed_capture", "sale-disputed-capture");
        seed_payment(&conn, "pi_inquiry_only", "sale-inquiry-only");
        seed_payment(&conn, "pi_dispute_won", "sale-dispute-won");
    }
    let (status, json) = post_stripe_payment_object(
        &state,
        "evt_dispute_created_first",
        "charge.dispute.created",
        serde_json::json!({
            "id": "dp_first", "charge": "ch_dispute_first",
            "payment_intent": "pi_dispute_first",
            "amount": 1000, "currency": "usd", "status": "needs_response",
            "reason": "fraudulent",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ignored");
    assert_eq!(finalize_queue_count(&state).await, 0);

    let (status, json) = post_stripe_payment_object(
        &state,
        "evt_disputed_capture_first",
        "charge.captured",
        serde_json::json!({
            "id": "ch_disputed_capture", "payment_intent": "pi_disputed_capture",
            "amount": 1000, "amount_captured": 1000, "captured": true,
            "amount_refunded": 0, "refunded": false, "disputed": true,
            "currency": "usd", "status": "succeeded",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ignored");
    assert_eq!(finalize_queue_count(&state).await, 0);

    for (event_id, payment_id) in [
        ("evt_pi_delayed_after_dispute", "pi_dispute_first"),
        (
            "evt_pi_delayed_after_disputed_capture",
            "pi_disputed_capture",
        ),
    ] {
        let (status, json) = post_stripe_payment_object(
            &state,
            event_id,
            "payment_intent.succeeded",
            serde_json::json!({
                "id": payment_id, "amount": 1000, "amount_received": 1000,
                "currency": "usd", "status": "succeeded",
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{event_id} must be acknowledged");
        assert_eq!(json["status"], "ignored", "{event_id} must not finalise");
    }
    assert_eq!(finalize_queue_count(&state).await, 0);

    // Inquiry and won dispute: no money withdrawn, still finalizes.
    for (event_id, event_type, payment_id, dispute_status) in [
        (
            "evt_dispute_inquiry",
            "charge.dispute.created",
            "pi_inquiry_only",
            "warning_needs_response",
        ),
        (
            "evt_dispute_won",
            "charge.dispute.closed",
            "pi_dispute_won",
            "won",
        ),
    ] {
        let (status, json) = post_stripe_payment_object(
            &state,
            event_id,
            event_type,
            serde_json::json!({
                "id": format!("dp_{payment_id}"), "charge": "ch_other",
                "payment_intent": payment_id,
                "amount": 1000, "currency": "usd", "status": dispute_status,
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{event_id}");
        assert_eq!(json["status"], "ignored", "{event_id}");
        let (status, json) = post_stripe_payment_object(
            &state,
            &format!("evt_paid_{payment_id}"),
            "payment_intent.succeeded",
            serde_json::json!({
                "id": payment_id, "amount": 1000, "amount_received": 1000,
                "currency": "usd", "status": "succeeded",
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{payment_id} paid");
        assert_eq!(json["status"], "accepted", "{payment_id} must finalise");
    }
    assert_eq!(finalize_queue_count(&state).await, 2);
}

#[tokio::test]
async fn square_dispute_seen_before_delayed_completed_payment_never_finalizes() {
    // Square twin: `dispute.created` in a formal-dispute state
    // names its payment only in
    // `object.dispute.disputed_payment.payment_id` (`data.id` is
    // the dispute id), and a delayed gross `payment.updated`
    // COMPLETED delivery created before the dispute carries no
    // dispute fields. An inquiry state and a won dispute move no
    // money back and are not terminal evidence.
    let secret = "sq0csp-dispute-terminal-key";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_sq_dispute_first", "sale-sq-dispute-first");
        seed_payment(&conn, "pmt_sq_inquiry_only", "sale-sq-inquiry-only");
        seed_payment(&conn, "pmt_sq_dispute_won", "sale-sq-dispute-won");
    }
    let created_at = || chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let dispute_payload =
        |event_id: &str, event_type: &str, payment_id: &str, dispute_state: &str| {
            serde_json::json!({
                "merchant_id": "m_001", "type": event_type,
                "event_id": event_id, "created_at": created_at(),
                "data": {"type": "dispute", "id": format!("dsp_{payment_id}"),
                         "object": {"dispute": {
                             "id": format!("dsp_{payment_id}"),
                             "amount_money": {"amount": 1000, "currency": "USD"},
                             "reason": "NO_KNOWLEDGE", "state": dispute_state,
                             "disputed_payment": {"payment_id": payment_id},
                         }}},
            })
            .to_string()
        };
    let completed_payload = |event_id: &str, payment_id: &str| {
        serde_json::json!({
            "merchant_id": "m_001", "type": "payment.updated",
            "event_id": event_id, "created_at": created_at(),
            "data": {"type": "payment", "id": payment_id, "object": {"payment": {
                "id": payment_id, "status": "COMPLETED",
                "amount_money": {"amount": 1000, "currency": "USD"},
            }}},
        })
        .to_string()
    };

    let payload = dispute_payload(
        "evt_sq_dispute_first",
        "dispute.created",
        "pmt_sq_dispute_first",
        "EVIDENCE_REQUIRED",
    );
    let signature = square_signature(payload.as_bytes(), url, secret);
    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ignored");
    assert_eq!(finalize_queue_count(&state).await, 0);

    let payload = completed_payload("evt_sq_delayed_after_dispute", "pmt_sq_dispute_first");
    let signature = square_signature(payload.as_bytes(), url, secret);
    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        json["status"], "ignored",
        "disputed payment must not finalise"
    );
    assert_eq!(finalize_queue_count(&state).await, 0);

    for (event_id, event_type, payment_id, dispute_state) in [
        (
            "evt_sq_dispute_inquiry",
            "dispute.created",
            "pmt_sq_inquiry_only",
            "INQUIRY_EVIDENCE_REQUIRED",
        ),
        (
            "evt_sq_dispute_won",
            "dispute.state.updated",
            "pmt_sq_dispute_won",
            "WON",
        ),
    ] {
        let payload = dispute_payload(event_id, event_type, payment_id, dispute_state);
        let signature = square_signature(payload.as_bytes(), url, secret);
        let (status, json) = post_square_event(&state, &payload, &signature).await;
        assert_eq!(status, StatusCode::OK, "{event_id}");
        assert_eq!(json["status"], "ignored", "{event_id}");
        let payload = completed_payload(&format!("evt_sq_paid_{payment_id}"), payment_id);
        let signature = square_signature(payload.as_bytes(), url, secret);
        let (status, json) = post_square_event(&state, &payload, &signature).await;
        assert_eq!(status, StatusCode::OK, "{payment_id} paid");
        assert_eq!(json["status"], "accepted", "{payment_id} must finalise");
    }
    assert_eq!(finalize_queue_count(&state).await, 2);
}

#[tokio::test]
async fn square_ambiguous_gateway_reference_across_tenants_finalizes_neither() {
    // `gateway_reference` carries no uniqueness constraint and is an
    // overloaded field (gift-card numbers, customer names ride it on
    // other rails), so two tenants can hold payment rows naming the
    // same Square payment id -- a planted row, a checkout retry that
    // reused the payment for a second sale, sync corruption. The
    // lookup took `LIMIT 1` with no ordering, so a genuine signed
    // COMPLETED event finalised whichever sale the scan hit first:
    // potentially the foreign tenant's sale, at an amount gate
    // checked against that tenant's row. Ambiguity must refuse loud
    // and retryable (500, event not recorded) so the provider keeps
    // redelivering until an operator removes the duplicate row,
    // instead of silently finalising the wrong tenant.
    let secret = "sq0csp-ambiguous-ref-key";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    {
        let conn = state.db.lock().await;
        for (sale_id, tenant_id) in [
            ("sale-sq-ambiguous-a", "tenant-a"),
            ("sale-sq-ambiguous-b", "tenant-b"),
        ] {
            conn.execute(
                "INSERT INTO sales (id, tenant_id, total_minor, currency, line_count, status, created_at)
                 VALUES (?1, ?2, 1000, 'USD', 1, 'pending', '2026-07-01T00:00:00Z')",
                params![sale_id, tenant_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO payments (id, sale_id, method, amount_minor, currency,
                                          gateway_reference, gateway_status, created_at)
                 VALUES (?1, ?2, 'card', 1000, 'USD', 'pmt_sq_ambiguous', 'authorized',
                         '2026-07-01T00:00:00Z')",
                params![uuid::Uuid::now_v7().to_string(), sale_id],
            )
            .unwrap();
        }
    }
    let payload = square_completed_payload("evt_sq_ambiguous", "pmt_sq_ambiguous");
    let signature = square_signature(payload.as_bytes(), url, secret);

    let (status, _) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(
        status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "an ambiguous gateway reference must refuse, not pick a tenant"
    );
    assert_eq!(
        finalize_queue_count(&state).await,
        0,
        "neither tenant's sale may finalise on an ambiguous reference"
    );

    // The refusal must not burn the event id: redelivery after the
    // duplicate is removed has to be able to finalise, so while the
    // ambiguity stands the answer stays a retryable refusal, never
    // already_processed.
    let (status, _) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(finalize_queue_count(&state).await, 0);
}

#[tokio::test]
async fn square_duplicate_reference_rows_for_one_sale_still_finalize_once() {
    // The control for the ambiguity refusal: duplicate payment rows
    // naming the SAME sale, tenant, amount and currency (sync replay
    // of one tender) are not ambiguous and must keep finalising.
    let secret = "sq0csp-duplicate-ref-key";
    let url = "https://example.com/api/webhooks/square";
    let state = test_state_with_square(secret, url);
    {
        let conn = state.db.lock().await;
        seed_payment(&conn, "pmt_sq_dup_ref", "sale-sq-dup-ref");
        seed_payment(&conn, "pmt_sq_dup_ref", "sale-sq-dup-ref");
    }
    let payload = square_completed_payload("evt_sq_dup_ref", "pmt_sq_dup_ref");
    let signature = square_signature(payload.as_bytes(), url, secret);

    let (status, json) = post_square_event(&state, &payload, &signature).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "accepted");
    assert_eq!(json["sale_id"], "sale-sq-dup-ref");
    assert_eq!(finalize_queue_count(&state).await, 1);
}

#[test]
fn square_freshness_window_is_five_minutes_not_an_hour() {
    // The stale pin uses a 2020 timestamp, so widening the window to an
    // hour would survive it. A correctly signed delivery ten minutes
    // out in either direction must refuse; four minutes still verifies.
    let secret = "sq_window";
    let url = "https://example.com/api/webhooks/square";
    let payload = b"{\"event_id\":\"e-window\"}";
    let good = square_signature(payload, url, secret);
    for offset_secs in [-600i64, 600] {
        let ts = (chrono::Utc::now() + chrono::Duration::seconds(offset_secs))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        assert!(
            !verify_square_signature(payload, &good, url, secret, &ts),
            "offset {offset_secs}s must refuse"
        );
    }
    let ts = (chrono::Utc::now() - chrono::Duration::seconds(240))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert!(verify_square_signature(payload, &good, url, secret, &ts));
}

#[test]
fn base64_padding_must_be_trailing_and_canonical() {
    // Padding followed by data, padding in a non-final quartet, and
    // non-zero discarded trailing bits are all malformed encodings of
    // a signature: each must refuse rather than decode as a zero sextet
    // or as a second spelling of the same bytes.
    for malformed in ["AB=C", "AB==CD==", "AB==AB==", "YR==", "YWJ="] {
        assert_eq!(decode_base64(malformed), None, "{malformed:?} must refuse");
    }
    assert_eq!(decode_base64("YQ=="), Some(b"a".to_vec()));
    assert_eq!(decode_base64("YWI="), Some(b"ab".to_vec()));
}
