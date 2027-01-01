use super::*;

fn test_api_key() -> String {
    "EAAA_test_square_api_key_123456".to_string()
}

fn test_location_id() -> String {
    "L_ABC123".to_string()
}

#[test]
fn square_processor_construction() {
    let proc = SquarePaymentProcessor::new(&test_api_key(), &test_location_id());
    assert_eq!(proc.api_key, test_api_key());
    assert_eq!(proc.location_id, test_location_id());
}

#[test]
fn square_device_info() {
    let proc = SquarePaymentProcessor::new(&test_api_key(), &test_location_id());
    let info = proc.device_info();
    assert_eq!(info.vendor, "Square");
    assert_eq!(info.model, "Square API");
}

#[test]
fn square_debug_masks_key() {
    let proc = SquarePaymentProcessor::new(&test_api_key(), &test_location_id());
    let debug = format!("{proc:?}");
    assert!(!debug.contains("EAAA_test"));
    assert!(debug.contains("***"));
}

#[test]
fn square_parse_payment_success() {
    let json = r#"{
        "payment": {
            "id": "sq_payment_123",
            "status": "COMPLETED",
            "amount_money": {"amount": 1000, "currency": "USD"},
            "created_at": "2026-06-30T12:00:00Z"
        }
    }"#;
    let payment = SquarePaymentProcessor::parse_payment(json).unwrap();
    assert_eq!(payment.id, "sq_payment_123");
    assert_eq!(payment.status, "COMPLETED");
    assert_eq!(payment.amount_money.amount, 1000);
    assert_eq!(payment.created_at.unwrap(), "2026-06-30T12:00:00Z");
}

#[test]
fn square_parse_refund_success() {
    let json = r#"{
        "refund": {
            "id": "sq_refund_456",
            "status": "COMPLETED",
            "amount_money": {"amount": 500, "currency": "USD"}
        }
    }"#;
    let refund = SquarePaymentProcessor::parse_refund(json).unwrap();
    assert_eq!(refund.id, "sq_refund_456");
    assert_eq!(refund.status, "COMPLETED");
    assert_eq!(refund.amount_money.amount, 500);
}

#[test]
fn square_parse_error_body() {
    let json = r#"{
        "errors": [
            {"code": "CARD_DECLINED", "detail": "The card was declined."}
        ]
    }"#;
    let body: SquareErrorBody = serde_json::from_str(json).unwrap();
    assert_eq!(body.errors[0].code.as_deref(), Some("CARD_DECLINED"));
    assert_eq!(
        body.errors[0].detail.as_deref(),
        Some("The card was declined.")
    );
}

#[test]
fn square_parse_error_no_detail() {
    let json = r#"{"errors": [{"code": "NOT_FOUND"}]}"#;
    let body: SquareErrorBody = serde_json::from_str(json).unwrap();
    assert_eq!(body.errors[0].detail, None);
}

#[test]
fn square_parse_error_formats() {
    let err = SquarePaymentProcessor::parse_error(
        402,
        r#"{"errors":[{"code":"CARD_DECLINED","detail":"declined"}]}"#,
    );
    let msg = err.to_string();
    assert!(msg.contains("declined"));
}

#[test]
fn square_parse_error_non_json() {
    let err = SquarePaymentProcessor::parse_error(500, "Internal Server Error");
    let msg = err.to_string();
    assert!(msg.contains("500"));
    assert!(msg.contains("Internal Server Error"));
}

#[test]
fn square_payment_result_completed() {
    let data = PaymentData {
        id: "sq_1".into(),
        status: "COMPLETED".into(),
        amount_money: MoneyAmountResponse {
            amount: 1000,
            currency: "USD".into(),
        },
        created_at: None,
        refunded_money: None,
        refund_ids: None,
    };
    let (success, money) =
        SquarePaymentProcessor::payment_result(&data, PaymentOp::Authorize).unwrap();
    assert!(success);
    assert_eq!(money.minor_units, 1000);
}

#[test]
fn square_payment_result_approved() {
    let data = PaymentData {
        id: "sq_2".into(),
        status: "APPROVED".into(),
        amount_money: MoneyAmountResponse {
            amount: 2000,
            currency: "USD".into(),
        },
        created_at: None,
        refunded_money: None,
        refund_ids: None,
    };
    let (success, _) = SquarePaymentProcessor::payment_result(&data, PaymentOp::Authorize).unwrap();
    assert!(success);
}

#[test]
fn square_payment_result_failed() {
    let data = PaymentData {
        id: "sq_3".into(),
        status: "FAILED".into(),
        amount_money: MoneyAmountResponse {
            amount: 500,
            currency: "USD".into(),
        },
        created_at: None,
        refunded_money: None,
        refund_ids: None,
    };
    let (success, _) = SquarePaymentProcessor::payment_result(&data, PaymentOp::Authorize).unwrap();
    assert!(!success);
}

#[test]
fn square_to_money_constructs() {
    let m = SquarePaymentProcessor::to_money(1000, "USD").unwrap();
    assert_eq!(m.minor_units, 1000);
}

// PA-02: an unknown gateway currency code must be a hard error, never a
// silent USD fallback that mislabels the recorded amount.
#[test]
fn square_to_money_rejects_unknown_currency() {
    assert!(SquarePaymentProcessor::to_money(1000, "XX").is_err());
    assert!(SquarePaymentProcessor::to_money(1000, "US").is_err());
    assert!(SquarePaymentProcessor::to_money(1000, "usd1").is_err());
}

#[test]
fn square_to_square_amount() {
    let usd: Currency = "USD".parse().unwrap();
    let amount = Money::from_major(10, usd).unwrap();
    assert_eq!(SquarePaymentProcessor::to_square_amount(&amount), 1000);
}

// ── PAY-2: idempotency key derivation ─────────────────────────

fn charge_request(key: Option<&str>) -> PaymentRequest {
    PaymentRequest {
        amount: Money::from_major(25, "USD".parse().unwrap()).unwrap(),
        reference: Some("order-42".into()),
        description: None,
        idempotency_key: key.map(str::to_string),
    }
}

#[test]
fn a_retried_charge_must_derive_the_same_idempotency_key() {
    // The PAY-2 property, stated once: two authorize() calls carrying the
    // same caller key must send the same key, or Square cannot recognise the
    // second as a retry and both are charged.
    let first = SquarePaymentProcessor::idempotency_key_for(&charge_request(Some("order-42-v1")));
    let retry = SquarePaymentProcessor::idempotency_key_for(&charge_request(Some("order-42-v1")));
    assert_eq!(
        first, retry,
        "same caller key must derive the same idempotency_key, got {first} and {retry}"
    );
}

#[test]
fn the_caller_key_is_used_verbatim() {
    // Square's idempotency_key is free-form, so unlike Midtrans there is no
    // charset to sanitize into. Passing the value through unchanged keeps
    // `order-42-v1` and `order-42-v2` distinct; any rewriting here risks two
    // different caller keys landing on one, which drops a payment silently.
    let key = "018f3c2e-7b1a-7000-8000-00000000abcd";
    assert_eq!(
        SquarePaymentProcessor::idempotency_key_for(&charge_request(Some(key))),
        key
    );
}

#[test]
fn a_long_caller_key_is_not_truncated() {
    // Tempting to clamp to a "safe" length, and wrong: truncation maps two
    // distinct keys onto one, and a collision on the money path means a
    // legitimate charge is silently treated as a duplicate and dropped. If
    // the key is too long for Square, the API should say so loudly.
    let long = "k".repeat(200);
    let derived = SquarePaymentProcessor::idempotency_key_for(&charge_request(Some(&long)));
    assert_eq!(
        derived.len(),
        200,
        "the key must be passed through, not clamped: got {} chars",
        derived.len()
    );
}

#[test]
fn a_missing_key_still_produces_a_unique_one_per_call() {
    // Guard, not a fix: PaymentRequest documents idempotency_key as
    // optional, and the previous behavior of minting per call is correct for
    // callers that do not supply one. The fix must not make keyless calls
    // collide.
    let first = SquarePaymentProcessor::idempotency_key_for(&charge_request(None));
    let second = SquarePaymentProcessor::idempotency_key_for(&charge_request(None));
    assert_ne!(first, second, "keyless calls must not share a key");
    assert!(!first.is_empty());
}

#[test]
fn a_blank_key_is_treated_as_no_key_at_all() {
    // The sharp edge of "honor the caller key": Some("") is a key. Sent
    // verbatim, every caller that leaves the field blank would share one
    // idempotency key, and after the first charge Square would reject each
    // subsequent one as a duplicate. Blank and whitespace-only are absent.
    let blank = SquarePaymentProcessor::idempotency_key_for(&charge_request(Some("")));
    let spaces = SquarePaymentProcessor::idempotency_key_for(&charge_request(Some("   ")));
    assert!(!blank.is_empty(), "a blank key must not be sent as-is");
    assert_ne!(
        blank, spaces,
        "both blank forms must fall back to fresh keys, not share one"
    );
}

fn square_refund(status: &str) -> RefundData {
    RefundData {
        id: format!("refund-{status}"),
        status: status.to_string(),
        amount_money: MoneyAmountResponse {
            amount: 1_250,
            currency: "usd".to_string(),
        },
        payment_id: None,
    }
}

#[test]
fn a_pending_square_refund_is_not_reported_as_success() {
    // PENDING refunds can still end FAILED; the caller must not book them as returned.
    let result = SquarePaymentProcessor::refund_result(&square_refund("PENDING")).unwrap();
    assert!(!result.success, "a pending refund is not money returned");
    assert_eq!(
        result.phase,
        PaymentPhase::Issued,
        "it is issued, not confirmed"
    );
    assert_eq!(result.message.as_deref(), Some("PENDING"));
    assert_eq!(result.amount_charged.minor_units, 1_250);
}

#[test]
fn a_completed_or_approved_square_refund_is_success() {
    for status in ["COMPLETED", "APPROVED"] {
        let result = SquarePaymentProcessor::refund_result(&square_refund(status)).unwrap();
        assert!(result.success, "{status} is a completed refund");
        assert_eq!(result.phase, PaymentPhase::Confirmed);
    }
    let failed = SquarePaymentProcessor::refund_result(&square_refund("FAILED")).unwrap();
    assert!(!failed.success, "a FAILED refund is not success");
}

// ── Operation-specific status mapping ─────────────────────────
// `payment_result` used one success predicate (COMPLETED|APPROVED) for
// authorize, capture AND void: a successful cancel (CANCELED) reported
// success:false, and a capture still APPROVED reported success:true.

async fn square_payment_op(op: &str, status: &str) -> PaymentResult {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    let body = format!(
        r#"{{"payment":{{"id":"sq_op","status":"{status}","amount_money":{{"amount":5000,"currency":"USD"}}}}}}"#
    );
    Mock::given(method("POST"))
        .and(path(format!("/payments/sq_op/{op}")))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    match op {
        "complete" => proc.capture("sq_op").await.unwrap(),
        "cancel" => proc.void("sq_op").await.unwrap(),
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn square_void_of_a_canceled_payment_is_success() {
    let result = square_payment_op("cancel", "CANCELED").await;
    assert!(result.success, "a CANCELED payment is a successful void");
}

#[tokio::test]
async fn square_capture_still_approved_is_not_success() {
    let result = square_payment_op("complete", "APPROVED").await;
    assert!(
        !result.success,
        "APPROVED means authorized only — not captured"
    );
}

#[tokio::test]
async fn square_capture_completed_is_success_and_void_completed_is_not() {
    assert!(square_payment_op("complete", "COMPLETED").await.success);
    assert!(
        !square_payment_op("cancel", "COMPLETED").await.success,
        "voiding a COMPLETED payment did not void anything"
    );
}

// ── Amount preflight ──────────────────────────────────────────

#[tokio::test]
async fn square_zero_and_negative_charges_are_refused_before_any_request() {
    use wiremock::MockServer;
    for minor in [0, -100] {
        let server = MockServer::start().await;
        let proc = SquarePaymentProcessor::new_with_endpoint(
            &test_api_key(),
            &test_location_id(),
            &server.uri(),
        );
        let mut request = charge_request(None);
        request.amount = Money {
            minor_units: minor,
            currency: "USD".parse().unwrap(),
        };
        let err = proc.authorize(&request).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "minor={minor}: got {err:?}"
        );
        assert!(server.received_requests().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn square_refund_in_another_currency_than_the_charge_is_refused() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payments/sq_usd"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"payment":{"id":"sq_usd","status":"COMPLETED","amount_money":{"amount":5000,"currency":"USD"}}}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"refund":{"id":"sq_re_1","status":"COMPLETED","amount_money":{"amount":1000,"currency":"USD"}}}"#,
        ))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    let eur = Money {
        minor_units: 1000,
        currency: "EUR".parse().unwrap(),
    };
    let err = proc.refund("sq_usd", Some(eur), None).await.unwrap_err();
    assert!(matches!(err, PaymentError::InvalidAmount(_)), "got {err:?}");
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1, "only the original-charge lookup may run");
    assert_eq!(reqs[0].method.as_str(), "GET");

    // Zero refund refused locally; same-currency partial still goes through.
    let zero = Money {
        minor_units: 0,
        currency: "USD".parse().unwrap(),
    };
    let err = proc.refund("sq_usd", Some(zero), None).await.unwrap_err();
    assert!(matches!(err, PaymentError::InvalidAmount(_)), "got {err:?}");
    let usd = Money {
        minor_units: 1000,
        currency: "USD".parse().unwrap(),
    };
    let result = proc.refund("sq_usd", Some(usd), None).await.unwrap();
    assert!(result.success);
    assert_eq!(result.amount_charged.minor_units, 1000);
}

#[tokio::test]
async fn square_full_refund_after_partial_refunds_only_the_remaining_balance() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Gross 5000, already refunded 2000: a full refund (None) must
    // submit the remaining 3000 (the Stripe twin refunds the remaining
    // balance), not the gross 5000 the gateway can only reject as
    // exceeding the refundable remainder. A stated 4000 is likewise
    // above the remainder even though it is below the gross.
    let payment_body = r#"{"payment":{"id":"sq_part","status":"COMPLETED","amount_money":{"amount":5000,"currency":"USD"},"refunded_money":{"amount":2000,"currency":"USD"},"refund_ids":["sq_re_prior"]}}"#;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payments/sq_part"))
        .respond_with(ResponseTemplate::new(200).set_body_string(payment_body))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"refund":{"id":"sq_re_rest","status":"COMPLETED","amount_money":{"amount":3000,"currency":"USD"},"payment_id":"sq_part"}}"#,
        ))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    let too_much = Money {
        minor_units: 4000,
        currency: "USD".parse().unwrap(),
    };
    let err = proc
        .refund("sq_part", Some(too_much), None)
        .await
        .unwrap_err();
    assert!(matches!(err, PaymentError::InvalidAmount(_)), "got {err:?}");
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1, "over-remainder refund must not be submitted");

    let result = proc.refund("sq_part", None, None).await.unwrap();
    assert!(result.success);
    assert_eq!(result.amount_charged.minor_units, 3000);
    let reqs = server.received_requests().await.unwrap();
    let post = reqs.iter().find(|r| r.method.as_str() == "POST").unwrap();
    let body: serde_json::Value = serde_json::from_slice(&post.body).unwrap();
    assert_eq!(body["amount_money"]["amount"], 3000);

    // Fully refunded already, and refund-ids-without-amount: both
    // refuse before submitting anything.
    for (label, payment_body, invalid_amount) in [
        (
            "fully refunded",
            r#"{"payment":{"id":"sq_done","status":"COMPLETED","amount_money":{"amount":5000,"currency":"USD"},"refunded_money":{"amount":5000,"currency":"USD"},"refund_ids":["sq_re_all"]}}"#,
            true,
        ),
        (
            "refund ids without amount",
            r#"{"payment":{"id":"sq_done","status":"COMPLETED","amount_money":{"amount":5000,"currency":"USD"},"refund_ids":["sq_re_prior"]}}"#,
            false,
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/payments/sq_done"))
            .respond_with(ResponseTemplate::new(200).set_body_string(payment_body))
            .mount(&server)
            .await;
        let proc = SquarePaymentProcessor::new_with_endpoint(
            &test_api_key(),
            &test_location_id(),
            &server.uri(),
        );
        let err = proc.refund("sq_done", None, None).await.unwrap_err();
        if invalid_amount {
            assert!(
                matches!(err, PaymentError::InvalidAmount(_)),
                "{label}: got {err:?}"
            );
        } else {
            assert!(
                matches!(err, PaymentError::InvalidResponse(_)),
                "{label}: got {err:?}"
            );
        }
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            1,
            "{label}"
        );
    }
}

// ── Refund response cross-check ───────────────────────────────
// The refund response was trusted on status alone: a body
// refunding a different amount/currency, naming another payment,
// or carrying an unrecognised status still booked as success.

async fn square_refund_response_case(refund_body: &str) -> Result<PaymentResult, PaymentError> {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payments/sq_refund_x"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"payment":{"id":"sq_refund_x","status":"COMPLETED","amount_money":{"amount":5000,"currency":"USD"}}}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(refund_body.to_string()))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    let amount = Money {
        minor_units: 1000,
        currency: "USD".parse().unwrap(),
    };
    proc.refund("sq_refund_x", Some(amount), None).await
}

#[tokio::test]
async fn square_refund_response_mismatches_are_invalid_response() {
    for (label, body) in [
        (
            "amount",
            r#"{"refund":{"id":"sq_re_x","status":"COMPLETED","amount_money":{"amount":999,"currency":"USD"},"payment_id":"sq_refund_x"}}"#,
        ),
        (
            "currency",
            r#"{"refund":{"id":"sq_re_x","status":"COMPLETED","amount_money":{"amount":1000,"currency":"EUR"},"payment_id":"sq_refund_x"}}"#,
        ),
        (
            "other payment",
            r#"{"refund":{"id":"sq_re_x","status":"COMPLETED","amount_money":{"amount":1000,"currency":"USD"},"payment_id":"sq_other"}}"#,
        ),
        (
            "unknown status",
            r#"{"refund":{"id":"sq_re_x","status":"MYSTERY","amount_money":{"amount":1000,"currency":"USD"},"payment_id":"sq_refund_x"}}"#,
        ),
        (
            "empty id",
            r#"{"refund":{"id":"","status":"COMPLETED","amount_money":{"amount":1000,"currency":"USD"},"payment_id":"sq_refund_x"}}"#,
        ),
        (
            "whitespace id",
            r#"{"refund":{"id":"   ","status":"COMPLETED","amount_money":{"amount":1000,"currency":"USD"},"payment_id":"sq_refund_x"}}"#,
        ),
        (
            "zero amount",
            r#"{"refund":{"id":"sq_re_x","status":"COMPLETED","amount_money":{"amount":0,"currency":"USD"},"payment_id":"sq_refund_x"}}"#,
        ),
    ] {
        let err = square_refund_response_case(body)
            .await
            .expect_err(&format!("{label}: mismatched refund response must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label}: got {err:?}"
        );
    }
}

#[test]
fn square_error_classification_matrix() {
    // Config/parameter problems are not card declines; duplicate-key reuse
    // is Duplicate (the fallback chain must not re-present it); gateway
    // timeouts stay transient.
    for code in [
        "INVALID_LOCATION",
        "MISSING_REQUIRED_PARAMETER",
        "UNSUPPORTED_CARD_BRAND",
        "CARD_NOT_SUPPORTED",
        "UNSUPPORTED_ENTRY_METHOD",
    ] {
        let err = SquarePaymentProcessor::classify_square_error(Some(code), Some("detail"));
        assert!(
            matches!(err, PaymentError::InvalidCard(_)),
            "{code}: {err:?}"
        );
    }
    for code in ["DUPLICATE_CARD", "IDEMPOTENCY_KEY_REUSED"] {
        let err = SquarePaymentProcessor::classify_square_error(Some(code), None);
        assert!(matches!(err, PaymentError::Duplicate(_)), "{code}: {err:?}");
    }
    for code in ["TIMEOUT", "GATEWAY_TIMEOUT"] {
        let err = SquarePaymentProcessor::classify_square_error(Some(code), None);
        assert!(matches!(err, PaymentError::Timeout(_)), "{code}: {err:?}");
        assert_eq!(err.classify(), crate::error::ErrorClass::Transient);
    }
    // No code and no detail still produces a named network error.
    let err = SquarePaymentProcessor::classify_square_error(None, None);
    assert!(matches!(err, PaymentError::Network(_)));
}

#[test]
fn square_empty_error_list_and_malformed_refund_are_named_errors() {
    let err = SquarePaymentProcessor::parse_error(400, r#"{"errors":[]}"#);
    assert!(matches!(err, PaymentError::Network(_)), "got {err:?}");
    assert!(err.to_string().contains("400"), "{err}");
    let err = SquarePaymentProcessor::parse_refund("not json")
        .expect_err("a malformed refund body must not parse as a refund");
    assert!(matches!(err, PaymentError::Network(_)), "got {err:?}");
}

#[test]
fn square_key_with_header_illegal_bytes_does_not_panic_construction() {
    let proc = SquarePaymentProcessor::new_with_endpoint(
        "EAAA_bad\nkey",
        "L_ABC123",
        "http://localhost.invalid",
    );
    assert_eq!(proc.device_info().vendor, "Square");
}

#[tokio::test]
async fn square_receipt_without_created_at_still_timestamps() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payments/pay_1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"payment":{"id":"pay_1","status":"COMPLETED","amount_money":{"amount":5000,"currency":"USD"}}}"#,
        ))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    let receipt = proc.receipt("pay_1").await.expect("settled receipt");
    assert_eq!(receipt.amount.minor_units, 5000);
    assert!(!receipt.timestamp.is_empty());
    assert!(receipt.timestamp.contains('T'), "{}", receipt.timestamp);
}

#[tokio::test]
async fn square_unbuildable_client_refuses_instead_of_plain_fallback() {
    // Builder failure used to fall back to a plain client —
    // unbounded, proxy-honouring, redirect-following, and missing
    // the default auth header. Calls must refuse instead.
    let mut proc = SquarePaymentProcessor::new(&test_api_key(), &test_location_id());
    proc.client = None;
    let err = proc
        .post("/payments", &serde_json::json!({"amount": 1000}))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PaymentError::Network(msg) if msg.contains("unavailable")),
        "{err:?}"
    );
    let err = proc.get("/payments/pay_1").await.unwrap_err();
    assert!(
        matches!(&err, PaymentError::Network(msg) if msg.contains("unavailable")),
        "{err:?}"
    );
}

// ── Mutation survivors (Agent #3, 2026-12-28) ─────────────────
// Manual mutation of square.rs left 14/22 mutants alive; the pins
// below kill them. Declined-vs-Network matters beyond the message:
// Declined classifies Terminal, so the fallback chain stops instead
// of re-presenting a declined card to a second acquirer.

#[test]
fn square_declined_codes_classify_terminal_not_transient() {
    for code in [
        "CARD_DECLINED",
        "VERIFY_CVV_FAILURE",
        "VERIFY_AVS_FAILURE",
        "INVALID_EXPIRATION",
        "INVALID_CARD",
        "CARD_EXPIRED",
        "INVALID_PIN",
        "INVALID_ACCOUNT",
        "CARDHOLDER_VERIFICATION_REQUIRED",
    ] {
        let err = SquarePaymentProcessor::classify_square_error(Some(code), Some("detail"));
        assert!(matches!(err, PaymentError::Declined(_)), "{code}: {err:?}");
        assert_eq!(err.classify(), crate::error::ErrorClass::Terminal, "{code}");
    }
    // The timeout budget is the client's 30s total bound, not zero.
    let err = SquarePaymentProcessor::classify_square_error(Some("TIMEOUT"), None);
    assert!(matches!(err, PaymentError::Timeout(30000)), "{err:?}");
    // With several errors the first (most specific) decides: a decline
    // followed by a timeout hint is still a terminal decline.
    let err = SquarePaymentProcessor::parse_error(
        402,
        r#"{"errors":[{"code":"CARD_DECLINED","detail":"no"},{"code":"TIMEOUT","detail":"slow"}]}"#,
    );
    assert!(matches!(err, PaymentError::Declined(_)), "{err:?}");
}

#[test]
fn square_non_success_statuses_never_report_success() {
    for status in ["CANCELED", "FAILED", "PENDING"] {
        let data = PaymentData {
            id: "sq_ns".into(),
            status: status.into(),
            amount_money: MoneyAmountResponse {
                amount: 1000,
                currency: "USD".into(),
            },
            created_at: None,
            refunded_money: None,
            refund_ids: None,
        };
        let (success, _) =
            SquarePaymentProcessor::payment_result(&data, PaymentOp::Authorize).unwrap();
        assert!(!success, "authorize {status} is not a hold");
    }
    for status in ["REJECTED", "FAILED"] {
        let result = SquarePaymentProcessor::refund_result(&square_refund(status)).unwrap();
        assert!(!result.success, "{status} refund returned no money");
        assert_eq!(result.phase, PaymentPhase::Issued, "{status}");
    }
}

#[tokio::test]
async fn square_authorize_sends_caller_key_and_request_currency() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    // 201 is a 2xx success, not an error to classify.
    Mock::given(method("POST"))
        .and(path("/payments"))
        .respond_with(ResponseTemplate::new(201).set_body_string(
            r#"{"payment":{"id":"sq_eur","status":"APPROVED","amount_money":{"amount":2500,"currency":"EUR"}}}"#,
        ))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    let mut request = charge_request(Some("order-42-v1"));
    request.amount = Money {
        minor_units: 2500,
        currency: "EUR".parse().unwrap(),
    };
    let result = proc.authorize(&request).await.unwrap();
    assert!(result.success);
    let reqs = server.received_requests().await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
    // The caller key reaches the wire verbatim — deriving it correctly
    // in a helper nobody calls would still double-charge on retry.
    assert_eq!(body["idempotency_key"], "order-42-v1", "body: {body}");
    assert_eq!(body["amount_money"]["currency"], "EUR", "body: {body}");
    assert_eq!(body["amount_money"]["amount"], 2500, "body: {body}");
    // Two-phase authorize is a hold: autocomplete on the wire would
    // capture immediately and break the authorize->capture lifecycle
    // (mutation survivor, Agent #3 2026-12-30).
    assert_eq!(body["autocomplete"], false, "body: {body}");
}

#[tokio::test]
async fn square_authorize_blank_payment_id_is_invalid_response() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    for id in ["", "   "] {
        let server = MockServer::start().await;
        let body = format!(
            r#"{{"payment":{{"id":"{id}","status":"APPROVED","amount_money":{{"amount":2500,"currency":"USD"}}}}}}"#
        );
        Mock::given(method("POST"))
            .and(path("/payments"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        let proc = SquarePaymentProcessor::new_with_endpoint(
            &test_api_key(),
            &test_location_id(),
            &server.uri(),
        );
        // A success naming no payment cannot be captured or reconciled;
        // verify_refund already refuses this shape for refunds.
        let err = proc.authorize(&charge_request(None)).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "id={id:?}: {err:?}"
        );
    }
}

#[tokio::test]
async fn square_refund_sends_caller_key_currency_and_allows_full_amount() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payments/sq_eur_charge"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"payment":{"id":"sq_eur_charge","status":"COMPLETED","amount_money":{"amount":5000,"currency":"EUR"}}}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/refunds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"refund":{"id":"sq_re_eur","status":"COMPLETED","amount_money":{"amount":5000,"currency":"EUR"},"payment_id":"sq_eur_charge"}}"#,
        ))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    // A stated refund equal to the whole charge is legitimate (only
    // exceeding it refuses), in the charge currency, under the
    // caller's key so a retry cannot refund twice.
    let full = Money {
        minor_units: 5000,
        currency: "EUR".parse().unwrap(),
    };
    let result = proc
        .refund("sq_eur_charge", Some(full), Some("refund-42-v1"))
        .await
        .unwrap();
    assert!(result.success);
    let reqs = server.received_requests().await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
    assert_eq!(body["idempotency_key"], "refund-42-v1", "body: {body}");
    assert_eq!(body["amount_money"]["currency"], "EUR", "body: {body}");
    assert_eq!(body["amount_money"]["amount"], 5000, "body: {body}");

    // Blank refund keys are absent, not a shared key every blank
    // caller collides on: each mints a fresh one.
    for blank in ["", "   "] {
        let amount = Money {
            minor_units: 5000,
            currency: "EUR".parse().unwrap(),
        };
        proc.refund("sq_eur_charge", Some(amount), Some(blank))
            .await
            .unwrap();
    }
    let reqs = server.received_requests().await.unwrap();
    let keys: Vec<String> = reqs[3..]
        .iter()
        .step_by(2)
        .map(|r| {
            let b: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
            b["idempotency_key"].as_str().unwrap_or("").to_string()
        })
        .collect();
    assert_eq!(keys.len(), 2, "reqs: {}", reqs.len());
    assert!(keys.iter().all(|k| k.len() >= 36), "keys: {keys:?}");
    assert_ne!(keys[0], keys[1], "blank keys must not share one key");
}

#[tokio::test]
async fn square_over_ceiling_charge_and_refund_are_refused_before_any_request() {
    // Twin of the Stripe ceiling guard: require_positive_amount alone
    // let i64::MAX through to the gateway — an amount no ledger row
    // may carry (house ingest ceiling, MAX_MINOR_UNITS) must be
    // refused locally, for refunds as well as charges.
    use wiremock::MockServer;
    for minor in [foundation::money::MAX_MINOR_UNITS + 1, i64::MAX] {
        let server = MockServer::start().await;
        let proc = SquarePaymentProcessor::new_with_endpoint(
            &test_api_key(),
            &test_location_id(),
            &server.uri(),
        );
        let mut request = charge_request(None);
        request.amount = Money {
            minor_units: minor,
            currency: "USD".parse().unwrap(),
        };
        let err = proc.authorize(&request).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "charge minor={minor}: got {err:?}"
        );
        let err = proc
            .refund("sq_1", Some(request.amount), None)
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
async fn square_over_ceiling_or_non_positive_capture_response_is_not_success() {
    // Capture/receipt carry no expected amount, so a COMPLETED body
    // echoing i64::MAX (or a negative/zero amount) booked that figure
    // as captured money. The ceiling itself remains legitimate.
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    for amount in [foundation::money::MAX_MINOR_UNITS + 1, i64::MAX, -5, 0] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/payments/sq_big/complete"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"payment":{{"id":"sq_big","status":"COMPLETED","amount_money":{{"amount":{amount},"currency":"USD"}}}}}}"#
            )))
            .mount(&server)
            .await;
        let proc = SquarePaymentProcessor::new_with_endpoint(
            &test_api_key(),
            &test_location_id(),
            &server.uri(),
        );
        let err = proc.capture("sq_big").await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "amount={amount}: got {err:?}"
        );
    }
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/payments/sq_max/complete"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"payment":{{"id":"sq_max","status":"COMPLETED","amount_money":{{"amount":{},"currency":"USD"}}}}}}"#,
            foundation::money::MAX_MINOR_UNITS
        )))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    let result = proc.capture("sq_max").await.unwrap();
    assert!(result.success);
    assert_eq!(
        result.amount_charged.minor_units,
        foundation::money::MAX_MINOR_UNITS
    );
}

#[tokio::test]
async fn square_authorize_under_echo_is_invalid_response() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Mutation survivor (Agent #3, 2026-12-30): weakening the echo
    // cross-check to `amount > expected` survived — only an over-echo
    // was pinned. A hold for less than requested must not book as the
    // requested authorization.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/payments"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"payment":{"id":"sq_under","status":"APPROVED","amount_money":{"amount":2499,"currency":"USD"}}}"#,
        ))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    let err = proc.authorize(&charge_request(None)).await.unwrap_err();
    assert!(matches!(err, PaymentError::InvalidResponse(_)), "{err:?}");
}

#[tokio::test]
async fn square_receipt_for_an_approved_hold_is_refused() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Mutation survivor (Agent #3, 2026-12-30): admitting APPROVED
    // alongside COMPLETED survived — an authorized hold has moved no
    // money, so its receipt would fabricate settled funds.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/payments/pay_hold"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"payment":{"id":"pay_hold","status":"APPROVED","amount_money":{"amount":5000,"currency":"USD"}}}"#,
        ))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    let err = proc.receipt("pay_hold").await.unwrap_err();
    assert!(matches!(err, PaymentError::InvalidResponse(_)), "{err:?}");
}

// ── Refund state guard (PAYMENT-REFUND-STATE-GUARD-PARITY-01) ──
// QRIS refuses a refund against a transaction that never settled
// locally, before submitting. Square fetched the original payment
// but never read its status: an APPROVED hold (or a CANCELED /
// FAILED payment) was submitted for refund against money that was
// never captured, relying on the gateway to reject it.

#[tokio::test]
async fn square_refund_against_an_uncaptured_payment_is_refused_before_submitting() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    for (status, declined) in [
        ("APPROVED", false),
        ("PENDING", false),
        ("CANCELED", true),
        ("FAILED", true),
        ("MYSTERY", false),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/payments/sq_uncaptured"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"payment":{{"id":"sq_uncaptured","status":"{status}","amount_money":{{"amount":5000,"currency":"USD"}}}}}}"#
            )))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/refunds"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"refund":{"id":"sq_re_1","status":"COMPLETED","amount_money":{"amount":1000,"currency":"USD"},"payment_id":"sq_uncaptured"}}"#,
            ))
            .mount(&server)
            .await;
        let proc = SquarePaymentProcessor::new_with_endpoint(
            &test_api_key(),
            &test_location_id(),
            &server.uri(),
        );
        let amount = Money {
            minor_units: 1000,
            currency: "USD".parse().unwrap(),
        };
        let err = proc
            .refund("sq_uncaptured", Some(amount), None)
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
// "definitively confirmed" — for a capture still APPROVED, a void
// of a COMPLETED payment, and a FAILED authorize. The refund twin
// already rules unconfirmed is Issued; QRIS capture/void either
// succeed Confirmed or error. Only success is Confirmed here.

#[tokio::test]
async fn square_non_success_payment_ops_are_issued_not_confirmed() {
    for (op, status) in [
        ("complete", "APPROVED"),
        ("complete", "CANCELED"),
        ("cancel", "COMPLETED"),
        ("cancel", "APPROVED"),
    ] {
        let result = square_payment_op(op, status).await;
        assert!(!result.success, "{op} {status}");
        assert_eq!(result.phase, PaymentPhase::Issued, "{op} {status}");
        assert_eq!(result.message.as_deref(), Some(status), "{op} {status}");
    }
    for (op, status) in [("complete", "COMPLETED"), ("cancel", "CANCELED")] {
        let result = square_payment_op(op, status).await;
        assert!(result.success, "{op} {status}");
        assert_eq!(result.phase, PaymentPhase::Confirmed, "{op} {status}");
    }
}

#[tokio::test]
async fn square_failed_authorize_is_issued_not_confirmed() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/payments"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"payment":{"id":"sq_failed","status":"FAILED","amount_money":{"amount":2500,"currency":"USD"}}}"#,
        ))
        .mount(&server)
        .await;
    let proc = SquarePaymentProcessor::new_with_endpoint(
        &test_api_key(),
        &test_location_id(),
        &server.uri(),
    );
    let mut request = charge_request(None);
    request.amount = Money {
        minor_units: 2500,
        currency: "USD".parse().unwrap(),
    };
    let result = proc.authorize(&request).await.unwrap();
    assert!(!result.success);
    assert_eq!(result.phase, PaymentPhase::Issued);
}
