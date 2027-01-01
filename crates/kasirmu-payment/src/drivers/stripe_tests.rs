use super::*;
use std::str;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const STRIPE_SECRET_KEY_ENV: &str = "STRIPE_SECRET_KEY";

fn test_key() -> String {
    "sk_test_dummy_key_1234567890".to_string()
}

fn currency_code(c: &Currency) -> &str {
    str::from_utf8(&c.0).unwrap_or("???")
}

// ── PAY-A: a blank idempotency key is not sent ──────────────────────

/// A blank refund key must not become an `Idempotency-Key: ""` header.
///
/// The charge path has always guarded this (see `idempotency_key_for`): a
/// shared empty key makes Stripe reject every request after the first as a
/// conflict. The refund path passed the caller's key straight through, so
/// `Some("   ")` sent an empty header. This pins the refund half.
#[tokio::test]
async fn stripe_refund_omits_a_blank_idempotency_key() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    // A stated refund amount first fetches the original intent to verify
    // the refund currency matches the charge currency.
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_1","amount":1000,"amount_received":1000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"re_1","amount":1000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;

    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let usd: Currency = "USD".parse().unwrap();
    let amount = Money::from_major(10, usd).unwrap();

    // Blank key: must be treated as absent.
    let _ = proc.refund("pi_1", Some(amount), Some("   ")).await;
    let reqs = server.received_requests().await.unwrap();
    assert!(
        reqs[1].headers.get("idempotency-key").is_none(),
        "a blank key must not be sent as an Idempotency-Key header"
    );

    // A real key is still forwarded verbatim.
    let server2 = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_1","amount":1000,"amount_received":1000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server2)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"re_2","amount":1000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server2)
        .await;
    let proc2 = StripePaymentProcessor::new_with_endpoint(&test_key(), &server2.uri(), false);
    let _ = proc2
        .refund("pi_1", Some(amount), Some("refund-key-1"))
        .await;
    let reqs2 = server2.received_requests().await.unwrap();
    assert_eq!(
        reqs2[1]
            .headers
            .get("idempotency-key")
            .map(|v| v.to_str().unwrap()),
        Some("refund-key-1"),
        "a real key must be forwarded verbatim"
    );
}

#[test]
fn stripe_constructs() {
    let proc = StripePaymentProcessor::new(&test_key(), false);
    let info = proc.device_info();
    assert_eq!(info.vendor, "Stripe");
    assert_eq!(info.model, "REST API");
}

#[test]
fn stripe_pm_type_card() {
    let proc = StripePaymentProcessor::new(&test_key(), false);
    assert_eq!(proc.pm_type(), "card");
}

#[test]
fn stripe_pm_type_card_present() {
    let proc = StripePaymentProcessor::new(&test_key(), true);
    assert_eq!(proc.pm_type(), "card_present");
}

#[test]
fn stripe_to_stripe_amount() {
    let usd: Currency = "USD".parse().unwrap();
    let amount = Money::from_major(10, usd).unwrap();
    assert_eq!(StripePaymentProcessor::to_stripe_amount(&amount), 1000);
}

#[test]
fn stripe_to_currency_usd() {
    let c = StripePaymentProcessor::to_currency("usd").unwrap();
    assert_eq!(currency_code(&c), "USD");
}

#[test]
fn stripe_to_currency_eur() {
    let c = StripePaymentProcessor::to_currency("eur").unwrap();
    assert_eq!(currency_code(&c), "EUR");
}

#[test]
fn stripe_to_money_constructs() {
    let m = StripePaymentProcessor::to_money(1000, "usd").unwrap();
    assert_eq!(m.minor_units, 1000);
    assert_eq!(currency_code(&m.currency), "USD");
}

// PA-02: an unknown gateway currency code must be a hard error, never a
// silent USD fallback that mislabels the recorded amount.
#[test]
fn stripe_to_currency_rejects_unknown() {
    assert!(StripePaymentProcessor::to_currency("xx").is_err());
    assert!(StripePaymentProcessor::to_currency("us").is_err());
    assert!(StripePaymentProcessor::to_money(1000, "notacurrency").is_err());
}

#[test]
fn stripe_parse_intent_success() {
    let json = r#"{"id":"pi_test_123","amount":1000,"amount_received":1000,"currency":"usd","status":"succeeded"}"#;
    let intent = StripePaymentProcessor::parse_intent(json).unwrap();
    assert_eq!(intent.id, "pi_test_123");
    assert_eq!(intent.amount, 1000);
    assert_eq!(intent.amount_received, Some(1000));
    assert_eq!(intent.currency, "usd");
    assert_eq!(intent.status, "succeeded");
}

#[test]
fn stripe_parse_intent_no_amount_received() {
    let json = r#"{"id":"pi_test_456","amount":2000,"currency":"usd","status":"requires_capture"}"#;
    let intent = StripePaymentProcessor::parse_intent(json).unwrap();
    assert_eq!(intent.amount, 2000);
    assert_eq!(intent.amount_received, None);
}

#[test]
fn stripe_parse_refund_success() {
    let json = r#"{"id":"re_test_789","amount":500,"currency":"usd","status":"succeeded"}"#;
    let refund = StripePaymentProcessor::parse_refund(json).unwrap();
    assert_eq!(refund.id, "re_test_789");
    assert_eq!(refund.amount, 500);
    assert_eq!(refund.status, "succeeded");
}

#[test]
fn stripe_parse_error_body() {
    let json = r#"{"error":{"type":"card_error","message":"Your card was declined.","code":"card_declined"}}"#;
    let body: StripeErrorBody = serde_json::from_str(json).unwrap();
    assert_eq!(body.error.error_type, "card_error");
    assert_eq!(body.error.message.unwrap(), "Your card was declined.");
}

#[test]
fn stripe_parse_error_no_message() {
    let json = r#"{"error":{"type":"api_error"}}"#;
    let body: StripeErrorBody = serde_json::from_str(json).unwrap();
    assert_eq!(body.error.error_type, "api_error");
    assert!(body.error.message.is_none());
}

#[test]
fn stripe_secret_key_from_env_error_check() {
    let result = StripePaymentProcessor::from_env();
    match std::env::var(STRIPE_SECRET_KEY_ENV) {
        Ok(_) => assert!(result.is_ok()),
        Err(_) => {
            assert!(result.is_err());
            let msg = result.unwrap_err().to_string();
            assert!(msg.contains("not set"), "error: {msg}");
        }
    }
}

#[test]
fn stripe_intent_result_succeeded() {
    let intent = PaymentIntentResponse {
        id: "pi_1".into(),
        amount: 1000,
        amount_received: Some(1000),
        currency: "usd".into(),
        status: "succeeded".into(),
        latest_charge: None,
    };
    let (success, money) =
        StripePaymentProcessor::intent_result(&intent, IntentOp::Authorize).unwrap();
    assert!(success);
    assert_eq!(money.minor_units, 1000);
}

#[test]
fn stripe_intent_result_requires_capture() {
    let intent = PaymentIntentResponse {
        id: "pi_2".into(),
        amount: 2000,
        amount_received: None,
        currency: "usd".into(),
        status: "requires_capture".into(),
        latest_charge: None,
    };
    let (success, money) =
        StripePaymentProcessor::intent_result(&intent, IntentOp::Authorize).unwrap();
    assert!(success);
    assert_eq!(money.minor_units, 2000);
}

#[test]
fn stripe_intent_result_canceled() {
    let intent = PaymentIntentResponse {
        id: "pi_3".into(),
        amount: 500,
        amount_received: None,
        currency: "usd".into(),
        status: "canceled".into(),
        latest_charge: None,
    };
    let (success, _) = StripePaymentProcessor::intent_result(&intent, IntentOp::Authorize).unwrap();
    assert!(!success);
}

#[test]
fn stripe_parse_error_formats() {
    let err = StripePaymentProcessor::parse_error(
        402,
        r#"{"error":{"type":"card_error","message":"declined"}}"#,
    );
    let msg = err.to_string();
    assert!(msg.contains("declined"));
}

// ── PAY-4: decline classification ─────────────────────────────────────

#[test]
fn stripe_card_declined_maps_to_declined_not_invalid_card() {
    // card_declined is a bank/processor refusal — the previous classifier's
    // message.contains("card") heuristic sent this to InvalidCard, making
    // the "card_error => Declined" arm nearly unreachable.
    let err = StripePaymentProcessor::classify_stripe_error(
        "card_error",
        Some("Your card was declined."),
        Some("card_declined"),
    );
    assert!(
        matches!(err, PaymentError::Declined(_)),
        "card_declined should be Declined, got: {err}"
    );
}

#[test]
fn stripe_generic_card_error_maps_to_declined() {
    // No code — a plain card_error is a decline, not a card-data problem.
    let err = StripePaymentProcessor::classify_stripe_error("card_error", Some("declined"), None);
    assert!(
        matches!(err, PaymentError::Declined(_)),
        "plain card_error should be Declined, got: {err}"
    );
}

#[test]
fn stripe_card_data_problems_map_to_invalid_card() {
    for code in [
        "expired_card",
        "incorrect_number",
        "incorrect_cvc",
        "incorrect_zip",
    ] {
        let err = StripePaymentProcessor::classify_stripe_error(
            "card_error",
            Some("card problem"),
            Some(code),
        );
        assert!(
            matches!(err, PaymentError::InvalidCard(_)),
            "code {code} should be InvalidCard, got: {err}"
        );
    }
}

#[test]
fn stripe_processing_error_maps_to_declined() {
    let err = StripePaymentProcessor::classify_stripe_error(
        "card_error",
        Some("An error occurred while processing your card."),
        Some("processing_error"),
    );
    assert!(
        matches!(err, PaymentError::Declined(_)),
        "processing_error should be Declined, got: {err}"
    );
}

#[test]
fn stripe_idempotency_error_maps_to_duplicate() {
    let err = StripePaymentProcessor::classify_stripe_error(
        "idempotency_error",
        Some(
            "Keys for idempotent requests can only be used with the same parameters they were first used with.",
        ),
        Some("idempotency_key_in_use"),
    );
    assert!(
        matches!(err, PaymentError::Duplicate(_)),
        "idempotency_error should be Duplicate, got: {err}"
    );
}

#[test]
fn stripe_parse_error_non_json() {
    let err = StripePaymentProcessor::parse_error(500, "Internal Server Error");
    let msg = err.to_string();
    assert!(msg.contains("500"));
    assert!(msg.contains("Internal Server Error"));
}

#[test]
fn stripe_debug_masks_key() {
    let proc = StripePaymentProcessor::new(&test_key(), false);
    let debug = format!("{proc:?}");
    assert!(!debug.contains("sk_test"));
    assert!(!debug.contains("dummy_key"));
    assert!(debug.contains("***"));
}

#[test]
fn stripe_clone_preserves_config() {
    let proc = StripePaymentProcessor::new(&test_key(), true);
    let cloned = proc.clone();
    assert_eq!(cloned.pm_type(), "card_present");
    let info = cloned.device_info();
    assert_eq!(info.vendor, "Stripe");
}

#[test]
fn stripe_new_with_endpoint_uses_custom_base() {
    let proc = StripePaymentProcessor::new_with_endpoint("sk_test", "http://localhost:9999", false);
    let debug = format!("{proc:?}");
    assert!(debug.contains("localhost:9999"));
}

#[test]
fn stripe_authorize_reports_the_authorized_amount_before_capture() {
    // Manual-capture intents carry `amount_received: 0` until captured. The
    // authorization is still for `amount`, and reporting 0 as "charged" makes
    // every pre-capture receipt read zero.
    let json = r#"{"id":"pi_auth_zero","amount":5000,"amount_received":0,"currency":"usd","status":"requires_capture"}"#;
    let intent = StripePaymentProcessor::parse_intent(json).unwrap();
    let (success, amount) =
        StripePaymentProcessor::intent_result(&intent, IntentOp::Authorize).unwrap();
    assert!(success, "requires_capture is a successful authorization");
    assert_eq!(amount.minor_units, 5000);
}

#[test]
fn stripe_capture_reports_the_received_amount_once_it_is_non_zero() {
    let json = r#"{"id":"pi_captured","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded"}"#;
    let intent = StripePaymentProcessor::parse_intent(json).unwrap();
    let (success, amount) =
        StripePaymentProcessor::intent_result(&intent, IntentOp::Authorize).unwrap();
    assert!(success);
    assert_eq!(amount.minor_units, 5000);
}

// ── Operation-specific status mapping ─────────────────────────
// `intent_result` used one success predicate (succeeded|requires_capture)
// for authorize, capture AND void: a successful cancel reported
// success:false, and a capture that was still requires_capture reported
// success:true — money booked as captured while only authorized.

async fn stripe_intent_op(op: &str, status: &str) -> PaymentResult {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    let body = format!(
        r#"{{"id":"pi_op","amount":5000,"amount_received":0,"currency":"usd","status":"{status}"}}"#
    );
    Mock::given(method("POST"))
        .and(path(format!("/payment_intents/pi_op/{op}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    match op {
        "capture" => proc.capture("pi_op").await.unwrap(),
        "cancel" => proc.void("pi_op").await.unwrap(),
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn stripe_void_of_a_canceled_intent_is_success() {
    let result = stripe_intent_op("cancel", "canceled").await;
    assert!(result.success, "a canceled intent is a successful void");
}

#[tokio::test]
async fn stripe_capture_still_requiring_capture_is_not_success() {
    let result = stripe_intent_op("capture", "requires_capture").await;
    assert!(
        !result.success,
        "requires_capture means authorized only — not captured"
    );
}

#[tokio::test]
async fn stripe_capture_succeeded_is_success_and_void_succeeded_is_not() {
    assert!(stripe_intent_op("capture", "succeeded").await.success);
    assert!(
        !stripe_intent_op("cancel", "succeeded").await.success,
        "voiding an already-succeeded intent did not void anything"
    );
}

// ── Amount preflight ──────────────────────────────────────────
// No driver refused a zero/negative charge or refund locally: the
// gateway was the only guard, and a refund amount in a different
// currency than the charge was sent as bare minor units to be
// reinterpreted in the charge currency.

fn stripe_request(minor_units: i64) -> PaymentRequest {
    PaymentRequest {
        amount: Money {
            minor_units,
            currency: "USD".parse().unwrap(),
        },
        reference: None,
        description: None,
        idempotency_key: None,
    }
}

#[tokio::test]
async fn stripe_zero_and_negative_charges_are_refused_before_any_request() {
    use wiremock::MockServer;
    for minor in [0, -100] {
        let server = MockServer::start().await;
        let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
        let err = proc.authorize(&stripe_request(minor)).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "minor={minor}: got {err:?}"
        );
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "minor={minor}: no gateway request may be sent"
        );
    }
}

#[tokio::test]
async fn stripe_zero_refund_is_refused_before_any_request() {
    use wiremock::MockServer;
    let server = MockServer::start().await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let err = proc
        .refund("pi_1", Some(stripe_request(0).amount), None)
        .await
        .unwrap_err();
    assert!(matches!(err, PaymentError::InvalidAmount(_)), "got {err:?}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn stripe_refund_in_another_currency_than_the_charge_is_refused() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_usd"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_usd","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"re_1","amount":1000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let eur = Money {
        minor_units: 1000,
        currency: "EUR".parse().unwrap(),
    };
    let err = proc.refund("pi_usd", Some(eur), None).await.unwrap_err();
    assert!(matches!(err, PaymentError::InvalidAmount(_)), "got {err:?}");
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1, "only the original-charge lookup may run");
    assert_eq!(reqs[0].method.as_str(), "GET");

    // Same-currency partial refund still goes through.
    let usd = Money {
        minor_units: 1000,
        currency: "USD".parse().unwrap(),
    };
    let result = proc.refund("pi_usd", Some(usd), None).await.unwrap();
    assert!(result.success);
    assert_eq!(result.amount_charged.minor_units, 1000);
}

// ── Refund response cross-check ───────────────────────────────
// The refund response was trusted on `status == "succeeded"` alone:
// a body refunding a different amount/currency, naming another
// intent, or carrying an unrecognised status still reported
// success and booked the echoed amount.

async fn stripe_refund_response_case(refund_body: &str) -> Result<PaymentResult, PaymentError> {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_refund_x"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_refund_x","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(refund_body.to_string()))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let amount = Money {
        minor_units: 1000,
        currency: "USD".parse().unwrap(),
    };
    proc.refund("pi_refund_x", Some(amount), None).await
}

#[tokio::test]
async fn stripe_refund_response_mismatches_are_invalid_response() {
    for (label, body) in [
        (
            "amount",
            r#"{"id":"re_x","amount":999,"currency":"usd","status":"succeeded","payment_intent":"pi_refund_x"}"#,
        ),
        (
            "currency",
            r#"{"id":"re_x","amount":1000,"currency":"eur","status":"succeeded","payment_intent":"pi_refund_x"}"#,
        ),
        (
            "other intent",
            r#"{"id":"re_x","amount":1000,"currency":"usd","status":"succeeded","payment_intent":"pi_other"}"#,
        ),
        (
            "unknown status",
            r#"{"id":"re_x","amount":1000,"currency":"usd","status":"mystery","payment_intent":"pi_refund_x"}"#,
        ),
        (
            "empty id",
            r#"{"id":"","amount":1000,"currency":"usd","status":"succeeded","payment_intent":"pi_refund_x"}"#,
        ),
        (
            "zero amount",
            r#"{"id":"re_x","amount":0,"currency":"usd","status":"succeeded","payment_intent":"pi_refund_x"}"#,
        ),
    ] {
        let err = stripe_refund_response_case(body)
            .await
            .expect_err(&format!("{label}: mismatched refund response must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label}: got {err:?}"
        );
    }
}

#[tokio::test]
async fn stripe_refund_known_non_success_status_is_not_success() {
    // `failed`/`canceled` are real Stripe refund states: an honest
    // non-success result, not an InvalidResponse and never success.
    for status in ["failed", "canceled", "pending", "requires_action"] {
        let body = format!(
            r#"{{"id":"re_x","amount":1000,"currency":"usd","status":"{status}","payment_intent":"pi_refund_x"}}"#
        );
        let result = stripe_refund_response_case(&body).await.unwrap();
        assert!(!result.success, "{status} must not report success");
        assert_eq!(result.amount_charged.minor_units, 1000);
    }
}

#[test]
fn stripe_infrastructure_errors_are_transient_network_not_declines() {
    // Auth/rate-limit/connection failures say nothing about the card:
    // classifying them as Declined would stop fallback chains and tell
    // the customer their card was refused for a gateway-side problem.
    for error_type in [
        "invalid_request_error",
        "api_error",
        "api_connection_error",
        "authentication_error",
        "rate_limit_error",
        "some_future_error_type",
    ] {
        let err = StripePaymentProcessor::classify_stripe_error(
            error_type,
            Some("gateway problem"),
            None,
        );
        assert!(
            matches!(err, PaymentError::Network(_)),
            "{error_type} should be Network, got {err:?}"
        );
        assert_eq!(err.classify(), crate::error::ErrorClass::Transient);
    }
}

#[test]
fn stripe_malformed_refund_body_is_network_error_not_success() {
    let err = StripePaymentProcessor::parse_refund("not json")
        .expect_err("a malformed refund body must not parse as a refund");
    assert!(matches!(err, PaymentError::Network(_)), "got {err:?}");
}

#[test]
fn stripe_key_with_header_illegal_bytes_does_not_panic_construction() {
    // A key pasted with a trailing newline is a config error, but the
    // infallible constructor must not panic the till at startup; it falls
    // back to a placeholder credential the gateway will refuse.
    let proc = StripePaymentProcessor::new_with_endpoint(
        "sk_test_bad\nkey",
        "http://localhost.invalid",
        false,
    );
    assert_eq!(proc.device_info().vendor, "Stripe");
}

#[tokio::test]
async fn stripe_unbuildable_client_refuses_instead_of_plain_fallback() {
    // Builder failure used to fall back to a plain client —
    // unbounded, proxy-honouring, redirect-following, and missing
    // the default auth header. Calls must refuse instead.
    let mut proc = StripePaymentProcessor::new("sk_test_unbuildable", false);
    proc.client = None;
    let err = proc
        .post("/payment_intents", vec![("amount", "1000")], None)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PaymentError::Network(msg) if msg.contains("unavailable")),
        "{err:?}"
    );
    let err = proc.get("/payment_intents/pi_1").await.unwrap_err();
    assert!(
        matches!(&err, PaymentError::Network(msg) if msg.contains("unavailable")),
        "{err:?}"
    );
}

// ── Refund ceiling and intent echo cross-check ────────────────
// Mutation-found survivors: dropping the refundable-ceiling check
// (`amount > refundable`) and dropping the currency half of the
// intent echo check both survived the whole lib suite.

#[tokio::test]
async fn stripe_refund_above_the_captured_amount_is_refused_before_submitting() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    // Partial capture: 5000 authorized, only 3000 captured, so the
    // refundable ceiling is 3000, not the authorized amount.
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_partial"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_partial","amount":5000,"amount_received":3000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"re_1","amount":3000,"currency":"usd","status":"succeeded","payment_intent":"pi_partial"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let over = Money {
        minor_units: 3001,
        currency: "USD".parse().unwrap(),
    };
    let err = proc
        .refund("pi_partial", Some(over), None)
        .await
        .unwrap_err();
    assert!(matches!(err, PaymentError::InvalidAmount(_)), "got {err:?}");
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1, "only the original-charge lookup may run");
    assert_eq!(reqs[0].method.as_str(), "GET");

    // Refunding exactly the captured amount still goes through.
    let exact = Money {
        minor_units: 3000,
        currency: "USD".parse().unwrap(),
    };
    let result = proc.refund("pi_partial", Some(exact), None).await.unwrap();
    assert!(result.success);
    assert_eq!(result.amount_charged.minor_units, 3000);
}

#[tokio::test]
async fn stripe_authorize_intent_echo_must_match_amount_and_currency() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    for (label, body) in [
        (
            "amount",
            r#"{"id":"pi_echo","amount":999,"amount_received":0,"currency":"usd","status":"requires_capture"}"#,
        ),
        (
            "currency",
            r#"{"id":"pi_echo","amount":1000,"amount_received":0,"currency":"eur","status":"requires_capture"}"#,
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/payment_intents"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
        let err = proc
            .authorize(&stripe_request(1000))
            .await
            .expect_err(&format!("{label}: mismatched intent echo must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label}: got {err:?}"
        );
    }
}

#[tokio::test]
async fn stripe_authorize_blank_intent_id_is_invalid_response_not_success() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Twin of the Square blank payment-id fix: verify_refund already
    // refuses a blank refund id, but verify_intent had no blank check
    // and authorize passes no expected id, so a blank/whitespace intent
    // id with a success status reported Confirmed success carrying
    // transaction_id Some("") — nothing to capture, void, or reconcile.
    for (label, id, status) in [
        ("empty", "", "requires_capture"),
        ("whitespace", "   ", "succeeded"),
    ] {
        let server = MockServer::start().await;
        let body = format!(
            r#"{{"id":"{id}","amount":1000,"amount_received":0,"currency":"usd","status":"{status}"}}"#
        );
        Mock::given(method("POST"))
            .and(path("/payment_intents"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
        let err = proc
            .authorize(&stripe_request(1000))
            .await
            .expect_err(&format!("{label}: blank intent id must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label}: got {err:?}"
        );
    }
}

// ── Mutation survivors (Agent #3, 2026-12-29) ─────────────────
// Manual mutation of stripe.rs: 38 mutants, 22 killed, 16 survived
// (one equivalent: dropping `api_error` from the Network list only
// changes the message prefix). The pins below kill the rest. One
// survivor was a real bug, not a missing assertion: a pending/failed
// refund reported `phase: Confirmed` — money "definitively
// confirmed" that Stripe had not returned — where the Square twin
// reports Issued for every unconfirmed refund.

#[test]
fn stripe_non_success_intent_statuses_never_report_success() {
    // Only the operation's own terminal state is success. In
    // particular `requires_action` (customer must still authenticate)
    // is not an authorization, and a partial capture reports the
    // received amount, not the authorized one.
    for (op, statuses) in [
        (
            IntentOp::Authorize,
            [
                "requires_payment_method",
                "requires_confirmation",
                "requires_action",
                "processing",
                "canceled",
            ],
        ),
        (
            IntentOp::Capture,
            [
                "requires_capture",
                "requires_action",
                "processing",
                "canceled",
                "requires_payment_method",
            ],
        ),
        (
            IntentOp::Void,
            [
                "succeeded",
                "requires_capture",
                "processing",
                "requires_action",
                "requires_payment_method",
            ],
        ),
    ] {
        for status in statuses {
            let intent = PaymentIntentResponse {
                id: "pi_ns".into(),
                amount: 5000,
                amount_received: Some(0),
                currency: "usd".into(),
                status: status.into(),
                latest_charge: None,
            };
            let (success, _) = StripePaymentProcessor::intent_result(&intent, op).unwrap();
            assert!(!success, "{op:?} {status} is not success");
        }
    }
    let partial = PaymentIntentResponse {
        id: "pi_partial_capture".into(),
        amount: 5000,
        amount_received: Some(3000),
        currency: "usd".into(),
        status: "succeeded".into(),
        latest_charge: None,
    };
    let (success, amount) =
        StripePaymentProcessor::intent_result(&partial, IntentOp::Capture).unwrap();
    assert!(success);
    assert_eq!(
        amount.minor_units, 3000,
        "a partial capture moved 3000, not the authorized 5000"
    );
}

#[tokio::test]
async fn stripe_authorize_result_shape_and_request_currency_on_the_wire() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    // 201 is a 2xx success, not an error to classify.
    Mock::given(method("POST"))
        .and(path("/payment_intents"))
        .respond_with(ResponseTemplate::new(201).set_body_string(
            r#"{"id":"pi_eur","amount":2500,"amount_received":0,"currency":"eur","status":"requires_capture"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let mut request = stripe_request(2500);
    request.amount.currency = "EUR".parse().unwrap();
    let result = proc.authorize(&request).await.unwrap();
    assert!(result.success);
    assert_eq!(result.phase, PaymentPhase::Confirmed);
    assert_eq!(result.transaction_id.as_deref(), Some("pi_eur"));
    assert_eq!(result.auth_code, None);
    assert_eq!(result.message.as_deref(), Some("requires_capture"));
    assert_eq!(result.amount_charged.minor_units, 2500);
    assert_eq!(currency_code(&result.amount_charged.currency), "EUR");
    let reqs = server.received_requests().await.unwrap();
    let body = std::str::from_utf8(&reqs[0].body).unwrap();
    // The charge currency comes from the Money value: a hardcoded
    // USD here would charge EUR-denominated sales in dollars.
    assert!(body.contains("currency=EUR"), "body: {body}");
    assert!(body.contains("amount=2500"), "body: {body}");

    // 300 is not a success status: the error body decides.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/payment_intents"))
        .respond_with(
            ResponseTemplate::new(300)
                .set_body_string(r#"{"error":{"type":"api_error","message":"moved"}}"#),
        )
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let err = proc.authorize(&stripe_request(1000)).await.unwrap_err();
    assert!(matches!(err, PaymentError::Network(_)), "got {err:?}");
}

#[tokio::test]
async fn stripe_refund_wire_amount_and_result_shape() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_wire"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_wire","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"re_wire","amount":1000,"currency":"usd","status":"succeeded","payment_intent":"pi_wire"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let partial = Money {
        minor_units: 1000,
        currency: "USD".parse().unwrap(),
    };
    let result = proc.refund("pi_wire", Some(partial), None).await.unwrap();
    assert!(result.success);
    assert_eq!(result.phase, PaymentPhase::Confirmed);
    assert_eq!(result.transaction_id.as_deref(), Some("re_wire"));
    assert_eq!(result.message.as_deref(), Some("succeeded"));
    let reqs = server.received_requests().await.unwrap();
    let body = std::str::from_utf8(&reqs[1].body).unwrap();
    // A partial refund that omits `amount` refunds the WHOLE charge
    // at Stripe, whatever the mock above echoes back.
    assert!(body.contains("amount=1000"), "body: {body}");
    assert!(body.contains("payment_intent=pi_wire"), "body: {body}");

    // A full refund omits `amount` so Stripe refunds the remaining
    // balance; sending a stated amount would cap it wrongly. The
    // original intent is still fetched first: its captured amount
    // is the ceiling the full-refund echo is checked against.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_wire"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_wire","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"re_full","amount":5000,"currency":"usd","status":"succeeded","payment_intent":"pi_wire"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let result = proc.refund("pi_wire", None, None).await.unwrap();
    assert!(result.success);
    assert_eq!(result.amount_charged.minor_units, 5000);
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 2, "lookup first, then the refund");
    let body = std::str::from_utf8(&reqs[1].body).unwrap();
    assert!(!body.contains("amount="), "body: {body}");
}

#[tokio::test]
async fn stripe_unconfirmed_refund_is_issued_not_confirmed() {
    // Twin of the Square pending-refund rule: only `succeeded` is
    // money returned. An unconfirmed refund reporting
    // `phase: Confirmed` tells a phase-checking caller the money is
    // definitively back when Stripe may still fail it.
    for status in ["pending", "failed", "canceled", "requires_action"] {
        let body = format!(
            r#"{{"id":"re_x","amount":1000,"currency":"usd","status":"{status}","payment_intent":"pi_refund_x"}}"#
        );
        let result = stripe_refund_response_case(&body).await.unwrap();
        assert!(!result.success, "{status} must not report success");
        assert_eq!(result.phase, PaymentPhase::Issued, "{status}");
        assert_eq!(result.message.as_deref(), Some(status), "{status}");
    }
}

#[tokio::test]
async fn stripe_full_refund_response_must_be_positive_and_named() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // A full refund has no stated amount to echo, so the positive
    // check, the refund-id check, and the original-charge ceiling
    // are the guards against booking a zero/negative or
    // unreconcilable refund as success.
    for (label, body) in [
        (
            "zero amount",
            r#"{"id":"re_x","amount":0,"currency":"usd","status":"succeeded","payment_intent":"pi_full"}"#,
        ),
        (
            "negative amount",
            r#"{"id":"re_x","amount":-500,"currency":"usd","status":"succeeded","payment_intent":"pi_full"}"#,
        ),
        (
            "empty id",
            r#"{"id":"","amount":5000,"currency":"usd","status":"succeeded","payment_intent":"pi_full"}"#,
        ),
        (
            "whitespace id",
            r#"{"id":"   ","amount":5000,"currency":"usd","status":"succeeded","payment_intent":"pi_full"}"#,
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/payment_intents/pi_full"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"id":"pi_full","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded"}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/refunds"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
        let err = proc
            .refund("pi_full", None, None)
            .await
            .expect_err(&format!("{label}: full refund response must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label}: got {err:?}"
        );
    }
}

#[tokio::test]
async fn stripe_refund_lookup_must_name_the_same_intent() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // The ceiling/currency checks read the looked-up intent: if the
    // lookup answers for another intent, those checks grade the
    // wrong charge and the refund must not be submitted.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_mine"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_other","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"re_1","amount":1000,"currency":"usd","status":"succeeded","payment_intent":"pi_mine"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let amount = Money {
        minor_units: 1000,
        currency: "USD".parse().unwrap(),
    };
    let err = proc
        .refund("pi_mine", Some(amount), None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1, "only the lookup may run");

    // Ceiling fallback: `amount_received: 0` means nothing captured
    // YET on the intent record, so the refundable ceiling is the
    // authorized amount, not zero — a zero ceiling would refuse
    // every refund against such a record locally.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_held"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_held","amount":5000,"amount_received":0,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"re_2","amount":5000,"currency":"usd","status":"succeeded","payment_intent":"pi_held"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let full = Money {
        minor_units: 5000,
        currency: "USD".parse().unwrap(),
    };
    let result = proc.refund("pi_held", Some(full), None).await.unwrap();
    assert!(result.success);
    assert_eq!(result.amount_charged.minor_units, 5000);
}

#[tokio::test]
async fn stripe_receipt_reports_received_amount_on_partial_capture() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // A receipt proves settled money: on a partial capture that is
    // the received 3000, not the authorized 5000.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_receipt_partial"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_receipt_partial","amount":5000,"amount_received":3000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let receipt = proc.receipt("pi_receipt_partial").await.unwrap();
    assert_eq!(receipt.transaction_id, "pi_receipt_partial");
    assert_eq!(receipt.method, PaymentMethod::Card);
    assert_eq!(receipt.amount.minor_units, 3000);
    assert!(receipt.timestamp.contains('T'), "{}", receipt.timestamp);
}

#[test]
fn stripe_error_without_message_names_the_error_type() {
    // A message-less gateway error must still name what failed; an
    // operator reading "unknown" cannot tell an auth failure from a
    // rate limit.
    let err = StripePaymentProcessor::classify_stripe_error("api_error", None, None);
    assert!(matches!(err, PaymentError::Network(_)), "got {err:?}");
    assert!(err.to_string().contains("api_error"), "{err}");
    let err = StripePaymentProcessor::parse_error(500, r#"{"error":{"type":"rate_limit_error"}}"#);
    assert!(matches!(err, PaymentError::Network(_)), "got {err:?}");
    assert!(err.to_string().contains("rate_limit_error"), "{err}");
}

#[tokio::test]
async fn stripe_over_ceiling_charge_and_refund_are_refused_before_any_request() {
    // require_positive_amount alone let i64::MAX through to the gateway:
    // an amount no ledger row may carry (house ingest ceiling) must be
    // refused locally, for refunds as well as charges.
    use wiremock::MockServer;
    for minor in [foundation::money::MAX_MINOR_UNITS + 1, i64::MAX] {
        let server = MockServer::start().await;
        let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
        let err = proc.authorize(&stripe_request(minor)).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "charge minor={minor}: got {err:?}"
        );
        let err = proc
            .refund("pi_1", Some(stripe_request(minor).amount), None)
            .await
            .unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "refund minor={minor}: got {err:?}"
        );
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "minor={minor}: no gateway request may be sent"
        );
    }
}

#[tokio::test]
async fn stripe_over_ceiling_or_negative_intent_response_is_not_success() {
    // Capture/receipt carry no expected amount, so a succeeded intent
    // echoing i64::MAX (or a negative amount) booked that figure.
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    for amount in [foundation::money::MAX_MINOR_UNITS + 1, i64::MAX, -5, 0] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/payment_intents/pi_big/capture"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"id":"pi_big","amount":{amount},"amount_received":{amount},"currency":"usd","status":"succeeded"}}"#
            )))
            .mount(&server)
            .await;
        let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
        let err = proc.capture("pi_big").await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "amount={amount}: got {err:?}"
        );
    }
}

#[tokio::test]
async fn stripe_over_ceiling_full_refund_response_is_not_booked() {
    // A full refund (None) has no stated amount to echo, so the echoed
    // figure is the booked one: it must still sit under the ceiling.
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_1","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"id":"re_big","amount":{},"currency":"usd","status":"succeeded","payment_intent":"pi_1"}}"#,
            i64::MAX
        )))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let err = proc.refund("pi_1", None, None).await.unwrap_err();
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn stripe_full_refund_echo_above_original_is_invalid_response() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Twin of the QRIS full-refund fix: a full refund (amount: None)
    // states no amount to echo, so the echoed figure is the booked
    // one. Above the original captured amount it records money
    // returned that was never taken, and in another currency it
    // books the wrong value entirely. Both must refuse.
    for (label, refund_body) in [
        (
            "echo above original",
            r#"{"id":"re_over","amount":6000,"currency":"usd","status":"succeeded","payment_intent":"pi_full_over"}"#,
        ),
        (
            "echo in another currency",
            r#"{"id":"re_eur","amount":5000,"currency":"eur","status":"succeeded","payment_intent":"pi_full_over"}"#,
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/payment_intents/pi_full_over"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"id":"pi_full_over","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded"}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/refunds"))
            .respond_with(ResponseTemplate::new(200).set_body_string(refund_body))
            .mount(&server)
            .await;
        let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
        let err = proc
            .refund("pi_full_over", None, None)
            .await
            .expect_err(&format!("{label}: full refund echo must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label}: got {err:?}"
        );
    }
}

// ── Refund state guard (PAYMENT-REFUND-STATE-GUARD-PARITY-01) ──
// QRIS refuses a refund against a transaction that never settled
// locally, before submitting. Stripe fetched the original intent
// but never read its status: a hold (`requires_capture`,
// amount_received 0) fell back to the authorized amount as the
// refundable ceiling and the refund was submitted against money
// that was never captured, relying on the gateway to reject it.

#[tokio::test]
async fn stripe_refund_against_an_uncaptured_intent_is_refused_before_submitting() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    for (status, declined) in [
        ("requires_capture", false),
        ("requires_payment_method", false),
        ("requires_confirmation", false),
        ("requires_action", false),
        ("processing", false),
        ("canceled", true),
        ("mystery", false),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/payment_intents/pi_uncaptured"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"id":"pi_uncaptured","amount":5000,"amount_received":0,"currency":"usd","status":"{status}"}}"#
            )))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/refunds"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"id":"re_1","amount":1000,"currency":"usd","status":"succeeded","payment_intent":"pi_uncaptured"}"#,
            ))
            .mount(&server)
            .await;
        let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
        let amount = Money {
            minor_units: 1000,
            currency: "USD".parse().unwrap(),
        };
        let err = proc
            .refund("pi_uncaptured", Some(amount), None)
            .await
            .expect_err(&format!("{status}: refund must refuse locally"));
        if declined {
            assert!(
                matches!(err, PaymentError::Declined(_)),
                "{status}: got {err:?}"
            );
        } else {
            assert!(
                matches!(err, PaymentError::InvalidResponse(_)),
                "{status}: got {err:?}"
            );
        }
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(reqs.len(), 1, "{status}: only the lookup may run");
    }
}

// ── Phase parity (PAYMENT-REFUND-STATE-GUARD-PARITY-01) ───────
// A non-success result reported `phase: Confirmed` — money
// "definitively confirmed" — for a capture still in
// `requires_capture`, a void of an already-succeeded intent, and
// an authorize still needing action. The refund twin already
// rules unconfirmed is Issued; QRIS capture/void either succeed
// Confirmed or error. Only success is Confirmed here.

#[tokio::test]
async fn stripe_non_success_intent_ops_are_issued_not_confirmed() {
    for (op, status) in [
        ("capture", "requires_capture"),
        ("capture", "canceled"),
        ("cancel", "succeeded"),
        ("cancel", "requires_capture"),
    ] {
        let result = stripe_intent_op(op, status).await;
        assert!(!result.success, "{op} {status}");
        assert_eq!(result.phase, PaymentPhase::Issued, "{op} {status}");
        assert_eq!(result.message.as_deref(), Some(status), "{op} {status}");
    }
    for (op, status) in [("capture", "succeeded"), ("cancel", "canceled")] {
        let result = stripe_intent_op(op, status).await;
        assert!(result.success, "{op} {status}");
        assert_eq!(result.phase, PaymentPhase::Confirmed, "{op} {status}");
    }
}

#[tokio::test]
async fn stripe_authorize_still_needing_action_is_issued_not_confirmed() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/payment_intents"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_action","amount":1000,"amount_received":0,"currency":"usd","status":"requires_action"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let result = proc.authorize(&stripe_request(1000)).await.unwrap();
    assert!(!result.success);
    assert_eq!(result.phase, PaymentPhase::Issued);
}

#[tokio::test]
async fn stripe_void_crafted_transaction_id_cannot_become_a_capture() {
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    // The transaction id is interpolated into the request path. An id
    // carrying `/capture?x=` used to turn void() into a POST to the
    // capture endpoint of another intent (the `/cancel` suffix became
    // the query value) — a void that captures money. The id must travel
    // as ONE percent-encoded path segment, and a blank id must refuse
    // locally instead of addressing the collection endpoint.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"pi_victim/capture?x=","amount":1000,"amount_received":0,"currency":"usd","status":"canceled"}"#,
        ))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    let result = proc.void("pi_victim/capture?x=").await.unwrap();
    assert!(result.success);
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1);
    assert_eq!(
        reqs[0].url.path(),
        "/payment_intents/pi_victim%2Fcapture%3Fx%3D/cancel",
        "the id must be one encoded segment naming the cancel endpoint"
    );
    assert_eq!(reqs[0].url.query(), None);

    for blank in ["", "   "] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"id":"","amount":1000,"amount_received":0,"currency":"usd","status":"canceled"}"#,
            ))
            .mount(&server)
            .await;
        let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
        let err = proc
            .void(blank)
            .await
            .expect_err("a blank transaction id must refuse locally");
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{blank:?}: {err:?}"
        );
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "{blank:?}: no gateway request may be sent for a blank id"
        );
    }
}

// ── Refund remainder after a partial refund (Square twin) ──────
// Square 24975a7f0: the refundable ceiling is gross minus
// `refunded_money`, not the gross. Stripe's intent shape carries
// no refunded figure until `latest_charge` is expanded, so the
// stated-amount ceiling here was the captured gross: after a
// partial refund, a stated amount above the remaining balance
// (but below gross) was submitted for Stripe to reject as a
// transient Network error, and a full-refund echo up to the gross
// booked money already returned.

async fn stripe_refund_remainder_case(
    intent_body: &str,
    refund_body: &str,
) -> (wiremock::MockServer, StripePaymentProcessor) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payment_intents/pi_remainder"))
        .respond_with(ResponseTemplate::new(200).set_body_string(intent_body.to_string()))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(refund_body.to_string()))
        .mount(&server)
        .await;
    let proc = StripePaymentProcessor::new_with_endpoint(&test_key(), &server.uri(), false);
    (server, proc)
}

fn stripe_usd(minor_units: i64) -> Money {
    Money {
        minor_units,
        currency: "USD".parse().unwrap(),
    }
}

#[tokio::test]
async fn stripe_refund_above_the_remaining_balance_is_refused_before_submitting() {
    // Captured 5000, 4000 already refunded: only 1000 remains.
    let intent = r#"{"id":"pi_remainder","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded","latest_charge":{"id":"ch_1","amount":5000,"amount_refunded":4000,"currency":"usd","payment_intent":"pi_remainder"}}"#;
    let refund = r#"{"id":"re_1","amount":1000,"currency":"usd","status":"succeeded","payment_intent":"pi_remainder"}"#;
    let (server, proc) = stripe_refund_remainder_case(intent, refund).await;
    let err = proc
        .refund("pi_remainder", Some(stripe_usd(2000)), None)
        .await
        .expect_err("2000 exceeds the 1000 remaining balance");
    assert!(matches!(err, PaymentError::InvalidAmount(_)), "got {err:?}");
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1, "only the original-charge lookup may run");
    assert!(
        reqs[0]
            .url
            .query()
            .is_some_and(|q| q.contains("expand") && q.contains("latest_charge")),
        "lookup must expand latest_charge to read amount_refunded, got {:?}",
        reqs[0].url.query()
    );

    // Refunding exactly the remaining balance still goes through.
    let result = proc
        .refund("pi_remainder", Some(stripe_usd(1000)), None)
        .await
        .unwrap();
    assert!(result.success);
    assert_eq!(result.amount_charged.minor_units, 1000);
}

#[tokio::test]
async fn stripe_full_refund_echo_above_the_remaining_balance_is_not_booked() {
    // A full refund (None) refunds the remaining balance at Stripe;
    // an echo above that remainder books money already returned.
    let intent = r#"{"id":"pi_remainder","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded","latest_charge":{"id":"ch_1","amount":5000,"amount_refunded":4000,"currency":"usd","payment_intent":"pi_remainder"}}"#;
    let refund = r#"{"id":"re_1","amount":5000,"currency":"usd","status":"succeeded","payment_intent":"pi_remainder"}"#;
    let (_server, proc) = stripe_refund_remainder_case(intent, refund).await;
    let err = proc
        .refund("pi_remainder", None, None)
        .await
        .expect_err("full-refund echo 5000 exceeds the 1000 remainder");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn stripe_refund_with_no_remaining_balance_or_unreadable_remainder_refuses() {
    for (label, intent) in [
        (
            "fully refunded",
            r#"{"id":"pi_remainder","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded","latest_charge":{"id":"ch_1","amount":5000,"amount_refunded":5000,"currency":"usd","payment_intent":"pi_remainder"}}"#,
        ),
        (
            "latest_charge not expanded",
            r#"{"id":"pi_remainder","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded","latest_charge":"ch_1"}"#,
        ),
        (
            "refunded above captured",
            r#"{"id":"pi_remainder","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded","latest_charge":{"id":"ch_1","amount":5000,"amount_refunded":5001,"currency":"usd","payment_intent":"pi_remainder"}}"#,
        ),
        (
            "refunded in another currency",
            r#"{"id":"pi_remainder","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded","latest_charge":{"id":"ch_1","amount":5000,"amount_refunded":4000,"currency":"eur","payment_intent":"pi_remainder"}}"#,
        ),
        (
            "negative refunded",
            r#"{"id":"pi_remainder","amount":5000,"amount_received":5000,"currency":"usd","status":"succeeded","latest_charge":{"id":"ch_1","amount":5000,"amount_refunded":-1,"currency":"usd","payment_intent":"pi_remainder"}}"#,
        ),
    ] {
        let refund = r#"{"id":"re_1","amount":1000,"currency":"usd","status":"succeeded","payment_intent":"pi_remainder"}"#;
        let (server, proc) = stripe_refund_remainder_case(intent, refund).await;
        let err = proc
            .refund("pi_remainder", None, None)
            .await
            .expect_err(&format!("{label}: refund must refuse locally"));
        assert!(
            matches!(
                err,
                PaymentError::InvalidAmount(_) | PaymentError::InvalidResponse(_)
            ),
            "{label}: got {err:?}"
        );
        let reqs = server.received_requests().await.unwrap();
        assert_eq!(reqs.len(), 1, "{label}: no refund may be submitted");
    }
}
