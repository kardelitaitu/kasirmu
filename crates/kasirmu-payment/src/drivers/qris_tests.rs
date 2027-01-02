use super::*;
use crate::processor::PaymentProcessor as _;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const MIDTRANS_SERVER_KEY_ENV: &str = "MIDTRANS_SERVER_KEY";

fn test_key() -> String {
    "MID-server_test_key_123456".to_string()
}

#[test]
fn qris_constructs() {
    let proc = QrisPaymentProcessor::new(&test_key(), false);
    let info = proc.device_info();
    assert_eq!(info.vendor, "Midtrans");
    assert_eq!(info.model, "QRIS");
}

#[test]
fn qris_constructs_sandbox() {
    let proc = QrisPaymentProcessor::new(&test_key(), true);
    assert!(proc.sandbox);
}

#[test]
fn qris_base_url_production() {
    let proc = QrisPaymentProcessor::new(&test_key(), false);
    assert_eq!(proc.base_url(), "https://api.midtrans.com/v2");
}

#[test]
fn qris_base_url_sandbox() {
    let proc = QrisPaymentProcessor::new(&test_key(), true);
    assert_eq!(proc.base_url(), "https://api.sandbox.midtrans.com/v2");
}

#[test]
fn qris_base_url_custom_endpoint() {
    let proc = QrisPaymentProcessor::new_with_endpoint("sk_test", "http://localhost:9999", false);
    assert_eq!(proc.base_url(), "http://localhost:9999");
}

#[test]
fn qris_from_env_missing_key() {
    let result = QrisPaymentProcessor::from_env();
    match std::env::var(MIDTRANS_SERVER_KEY_ENV) {
        Ok(_) => assert!(result.is_ok()),
        Err(_) => {
            assert!(result.is_err());
            let msg = result.unwrap_err().to_string();
            assert!(msg.contains("not set"), "error: {msg}");
        }
    }
}

#[test]
fn qris_generate_order_id_format() {
    let id = QrisPaymentProcessor::generate_order_id();
    assert!(
        id.starts_with("QRIS-"),
        "order id should start with QRIS-: {id}"
    );
    assert!(id.len() > 10, "order id should have reasonable length");
}

#[test]
fn qris_to_amount_string() {
    let idr = Currency(*b"IDR");
    let money = Money {
        minor_units: 50000,
        currency: idr,
    };
    assert_eq!(QrisPaymentProcessor::to_amount_string(&money), "50000");
}

#[test]
fn qris_parse_amount() {
    // PAY-1: Midtrans decimal-form amounts must parse, never zero out.
    // IDR is exp-0 (minor unit == Rupiah) and to_amount_string sends minor
    // units raw, so the major part maps 1:1 to minor units.
    assert_eq!(QrisPaymentProcessor::parse_amount("75000").unwrap(), 75000);
    assert_eq!(QrisPaymentProcessor::parse_amount("0").unwrap(), 0);
    assert_eq!(
        QrisPaymentProcessor::parse_amount("14500.00").unwrap(),
        14500
    );
    assert_eq!(
        QrisPaymentProcessor::parse_amount(" 25000.00 ").unwrap(),
        25000
    );
    assert_eq!(QrisPaymentProcessor::parse_amount("-50.00").unwrap(), -50);
}

#[test]
fn qris_parse_amount_rejects_malformed_and_sub_minor() {
    // Malformed input is a hard error — the old unwrap_or(0) silently
    // zeroed these and corrupted charge/capture/refund accounting.
    assert!(QrisPaymentProcessor::parse_amount("abc").is_err());
    assert!(QrisPaymentProcessor::parse_amount("").is_err());
    assert!(QrisPaymentProcessor::parse_amount("1.2.3").is_err());
    // Non-zero fractions are sub-Rupiah and unrepresentable in exp-0 IDR.
    assert!(QrisPaymentProcessor::parse_amount("14500.50").is_err());
    assert!(QrisPaymentProcessor::parse_amount("0.01").is_err());
    assert!(QrisPaymentProcessor::parse_amount("1.999").is_err());
}

#[test]
fn qris_order_id_uses_idempotency_key() {
    // PAY-2: a retried charge with the same idempotency key must resolve to
    // the same Midtrans order_id instead of minting a duplicate QR code.
    let req = |key: Option<&str>| PaymentRequest {
        amount: Money {
            minor_units: 50000,
            currency: Currency(*b"IDR"),
        },
        reference: None,
        description: None,
        idempotency_key: key.map(str::to_string),
    };
    let first =
        QrisPaymentProcessor::order_id_for(&req(Some("018f3c2e-7b1a-7000-8000-000000000001")));
    let retry =
        QrisPaymentProcessor::order_id_for(&req(Some("018f3c2e-7b1a-7000-8000-000000000001")));
    assert_eq!(first, retry, "same key must derive the same order_id");
    assert!(first.starts_with("QRIS-"));
    assert!(
        first.len() <= 50,
        "Midtrans caps order_id at 50 chars: {first}"
    );

    // Keys are sanitized to Midtrans's charset (alphanumerics, '-', '_').
    let dirty = QrisPaymentProcessor::order_id_for(&req(Some("key/with spaces!@#")));
    assert!(!dirty.contains(' '));
    assert!(!dirty.contains('/'));

    // A key that sanitizes to nothing still derives a deterministic id
    // (pinned in qris_order_id_key_sanitising_to_empty_is_still_deterministic).
    let junk = QrisPaymentProcessor::order_id_for(&req(Some("!!!")));
    assert!(junk.starts_with("QRIS-"));
    assert!(junk != "QRIS-");

    // No key: documented fallback is a freshly generated order id.
    let none_a = QrisPaymentProcessor::order_id_for(&req(None));
    let none_b = QrisPaymentProcessor::order_id_for(&req(None));
    assert_ne!(none_a, none_b, "fallback order ids must be unique");
}

#[test]
fn qris_order_id_lossy_keys_do_not_collide() {
    // Sanitisation and the 44-char truncation are lossy: distinct
    // idempotency keys that differ only in stripped characters or past
    // the truncation point must not derive the same Midtrans order_id,
    // or two different sales silently attach to one QR transaction.
    let req = |key: &str| PaymentRequest {
        amount: Money {
            minor_units: 50000,
            currency: Currency(*b"IDR"),
        },
        reference: None,
        description: None,
        idempotency_key: Some(key.to_string()),
    };
    let id = |key: &str| QrisPaymentProcessor::order_id_for(&req(key));

    // Clean short keys keep the historical verbatim form (fixtures and
    // in-flight retries derive QRIS-<key>).
    assert_eq!(id("sale-001"), "QRIS-sale-001");
    // Known-answer pin for the hash suffix (SHA-256 of the
    // domain-separated raw key, first 16 hex chars): derivation must
    // stay stable across releases or retries mint new transactions.
    assert_eq!(
        id("key/with spaces!@#"),
        "QRIS-keywithspaces-bbbcf8517290fdfa"
    );

    // Differ only in a stripped character (bridge split keys use ':').
    assert_ne!(id("att-x:0"), id("att-x0"));
    assert_ne!(id("key/with"), id("keywith"));
    // Differ only past the 44-char truncation point.
    let long_a = format!("{}-aaaa", "k".repeat(44));
    let long_b = format!("{}-bbbb", "k".repeat(44));
    assert_ne!(id(&long_a), id(&long_b));
    // A long key must not collide with its own truncated prefix as a
    // clean key.
    assert_ne!(id(&long_a), id(&"k".repeat(44)));

    // Retry stability: same lossy key derives the same id every time,
    // within Midtrans charset and length cap.
    for key in ["att-x:0", long_a.as_str(), "key/with spaces!@#"] {
        let first = id(key);
        assert_eq!(first, id(key), "same key must derive same order_id");
        assert!(first.len() <= 50, "order_id over Midtrans cap: {first}");
        assert!(
            first
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "order_id outside Midtrans charset: {first}"
        );
    }

    // A clean key that literally spells a hashed form must not collide
    // with the lossy key that hashes to it: hashed ids live in a
    // reserved namespace clean keys are also routed out of.
    let hashed = id("att-x:0");
    let literal = hashed.strip_prefix("QRIS-").unwrap().to_string();
    assert_ne!(id(&literal), hashed);
}

#[test]
fn qris_order_id_key_sanitising_to_empty_is_still_deterministic() {
    // A caller-supplied non-blank key is a dedup promise: the resilience
    // layer treats it as Keyed and retries the (keyed) QRIS sale, so the
    // driver must derive the SAME order_id on every attempt even when
    // sanitisation strips every character. Minting a fresh id here turns
    // a retry after a lost reply into a second charge/QR for one sale.
    let req = |key: &str| PaymentRequest {
        amount: Money {
            minor_units: 50000,
            currency: Currency(*b"IDR"),
        },
        reference: None,
        description: None,
        idempotency_key: Some(key.to_string()),
    };
    let id = |key: &str| QrisPaymentProcessor::order_id_for(&req(key));

    for key in ["!!!", "???", " :/ "] {
        assert_eq!(id(key), id(key), "same key must derive same order_id");
        assert!(
            id(key).len() <= 50,
            "order_id over Midtrans cap: {}",
            id(key)
        );
        assert!(
            id(key)
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "order_id outside Midtrans charset: {}",
            id(key)
        );
    }
    // Distinct junk keys are distinct sales: they must not share an id.
    assert_ne!(id("!!!"), id("???"));
    // The derived id lives in the reserved hashed namespace: a clean key
    // spelling it literally must not collide with it.
    let hashed = id("!!!");
    let literal = hashed.strip_prefix("QRIS-").unwrap().to_string();
    assert_ne!(id(&literal), hashed);
}

#[test]
fn qris_parse_charge_response() {
    let json = r#"{
        "status_code": "201",
        "status_message": "QRIS transaction is created",
        "transaction_id": "txn_qris_001",
        "order_id": "QRIS-1234567890-abc",
        "gross_amount": "25000",
        "transaction_status": "pending",
        "qr_code_url": "https://api.midtrans.com/qris/qr-code-abc"
    }"#;
    let resp: QrisChargeResponse = serde_json::from_str(json).unwrap();
    assert_eq!(resp.status_code, "201");
    assert_eq!(resp.transaction_id, "txn_qris_001");
    assert_eq!(resp.order_id, "QRIS-1234567890-abc");
    assert_eq!(resp.gross_amount, "25000");
    assert_eq!(resp.transaction_status, "pending");
    assert_eq!(
        resp.qr_code_url.unwrap(),
        "https://api.midtrans.com/qris/qr-code-abc"
    );
}

#[test]
fn qris_parse_charge_response_minimal() {
    let json = r#"{
        "status_code": "201",
        "transaction_id": "txn_002",
        "order_id": "QRIS-xxx",
        "gross_amount": "10000",
        "transaction_status": "pending",
        "status_message": "OK"
    }"#;
    let resp: QrisChargeResponse = serde_json::from_str(json).unwrap();
    assert_eq!(resp.transaction_id, "txn_002");
    assert!(resp.qr_code_url.is_none());
}

#[test]
fn qris_parse_transaction_status() {
    let json = r#"{
        "transaction_id": "txn_003",
        "order_id": "QRIS-abc",
        "gross_amount": "50000",
        "transaction_status": "settlement",
        "status_code": "200",
        "status_message": "Success",
        "currency": "IDR",
        "payment_type": "qris"
    }"#;
    let tx: TransactionStatusResponse = serde_json::from_str(json).unwrap();
    assert_eq!(tx.transaction_status, "settlement");
    assert_eq!(tx.gross_amount, "50000");
    assert_eq!(tx.currency, "IDR");
}

#[test]
fn qris_parse_charge_response_qr_string_alias() {
    // The live Midtrans QRIS charge response names the payload `qr_string`
    // (https://docs.midtrans.com/reference/charge-bapi-1). The fixture above
    // used the struct field's own name and passed while the real gateway
    // would have deserialized to None — the alias is the fix, found wiring
    // the cloud charge endpoint (todo-payment-agents-1, 09-13).
    let json = r#"{
        "status_code": "201",
        "transaction_id": "txn_qris_003",
        "order_id": "QRIS-live-abc",
        "gross_amount": "15000.00",
        "transaction_status": "pending",
        "currency": "IDR",
        "qr_string": "0002010212154354112093600002AGWID20103UMI5144001646346777669208ID.CO.QRIS.WWW63041C96"
    }"#;
    let resp: QrisChargeResponse = serde_json::from_str(json).unwrap();
    assert!(
        resp.qr_code_url
            .unwrap()
            .starts_with("0002010212154354112093600002AGWID20103UMI")
    );
}

#[test]
fn qris_parse_error_response() {
    let json = r#"{"status_code": "402", "status_message": "Transaction amount exceeds limit"}"#;
    let err: MidtransErrorResponse = serde_json::from_str(json).unwrap();
    assert_eq!(err.status_code, "402");
    assert_eq!(err.status_message, "Transaction amount exceeds limit");
}

#[test]
fn qris_parse_error_empty() {
    let json = r#"{"status_code": "500", "status_message": ""}"#;
    let err: MidtransErrorResponse = serde_json::from_str(json).unwrap();
    assert_eq!(err.status_code, "500");
    assert!(err.status_message.is_empty());
}

#[test]
fn qris_debug_masks_key() {
    let proc = QrisPaymentProcessor::new(&test_key(), false);
    let debug = format!("{proc:?}");
    assert!(!debug.contains("test_key"));
    assert!(!debug.contains("MID-server"));
    assert!(debug.contains("***"));
}

#[test]
fn qris_clone_preserves_config() {
    let proc = QrisPaymentProcessor::new(&test_key(), true);
    let cloned = proc.clone();
    assert!(cloned.sandbox);
    let info = cloned.device_info();
    assert_eq!(info.vendor, "Midtrans");
}

#[test]
fn qris_base64_encoding() {
    let encoded = base64_standard("test:key");
    assert!(!encoded.is_empty());
    assert!(!encoded.contains('\n'));
}

#[tokio::test]
async fn a_non_idr_charge_is_refused_before_any_request() {
    // The endpoint is unreachable on purpose: if the currency guard were absent the
    // call would fail as a Network error, so the variant proves the guard ran first.
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", "http://127.0.0.1:1/", true);
    let request = PaymentRequest {
        amount: Money {
            minor_units: 5_000,
            currency: "USD".parse::<Currency>().unwrap(),
        },
        reference: None,
        description: None,
        idempotency_key: Some("qr-currency-guard".to_string()),
    };
    let err = processor
        .authorize(&request)
        .await
        .expect_err("a USD charge must be refused, not sent as 5,000 rupiah");
    assert!(
        matches!(err, PaymentError::Unsupported(_)),
        "expected the currency refusal, got {err:?}"
    );
    assert!(
        err.to_string().contains("IDR"),
        "the refusal must name the supported currency: {err}"
    );
}

#[test]
fn a_status_body_that_reports_an_error_is_not_treated_as_pending() {
    let error_body = TransactionStatusResponse {
        transaction_id: String::default(),
        order_id: String::default(),
        gross_amount: String::default(),
        transaction_status: String::default(),
        status_code: "404".to_string(),
        status_message: "Transaction doesn't exist.".to_string(),
        currency: String::default(),
        payment_type: String::default(),
    };
    let verdict = QrisPaymentProcessor::body_status_error(&error_body)
        .expect("a 404 body must fail the poll, not look pending");
    assert!(
        verdict.to_string().contains("404"),
        "the error must carry the gateway code: {verdict}"
    );

    let ok_body = TransactionStatusResponse {
        transaction_id: String::default(),
        order_id: String::default(),
        gross_amount: String::default(),
        transaction_status: "pending".to_string(),
        status_code: "200".to_string(),
        status_message: String::default(),
        currency: String::default(),
        payment_type: String::default(),
    };
    assert!(
        QrisPaymentProcessor::body_status_error(&ok_body).is_none(),
        "a 200 body is not an error"
    );
}

/// A tiny HTTP server for the duplicate-charge path: `/charge` answers 406 (the
/// gateway already has this order id) and `/…/status` answers whichever body the
/// test passes.
fn spawn_gateway(status_response: &'static str) -> std::net::SocketAddr {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        for _ in 0..4 {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf);
            let request = String::from_utf8_lossy(&buf).to_string();
            let (code, body) = if request.contains("/charge") {
                (
                    "406 Not Acceptable",
                    r#"{"status_code":"406","status_message":"duplicate","transaction_status":"duplicate"}"#,
                )
            } else {
                ("200 OK", status_response)
            };
            let response = format!(
                "HTTP/1.1 {code}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes());
            let _ = socket.flush();
        }
    });
    addr
}

#[tokio::test]
async fn a_retried_charge_resolves_the_landed_transaction() {
    // The first charge landed at the gateway but the reply was lost; the caller
    // retries with the same idempotency key and gets 406 duplicate. Failing here
    // tells the cashier nothing — the money may have moved — so the driver must
    // resolve the order and report its real state.
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"Success","transaction_id":"tx-1","order_id":"QRIS-qr-retry-duplicate","transaction_status":"settlement","gross_amount":"50000.00","payment_type":"qris"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let request = PaymentRequest {
        amount: Money {
            minor_units: 50_000,
            currency: Currency(*b"IDR"),
        },
        reference: None,
        description: None,
        idempotency_key: Some("qr-retry-duplicate".to_string()),
    };
    let result = processor
        .authorize(&request)
        .await
        .expect("a duplicate charge must resolve, not fail");
    assert!(result.success, "the landed transaction settled");
    assert_eq!(result.phase, PaymentPhase::Confirmed);
    assert_eq!(result.transaction_id.as_deref(), Some("tx-1"));
}

#[tokio::test]
async fn an_unresolvable_duplicate_reports_the_duplicate() {
    // The status query itself fails: the driver must report the duplicate rather
    // than inventing a settled transaction.
    let addr = spawn_gateway(r#"{"status_code":"500","status_message":"boom"}"#);
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let request = PaymentRequest {
        amount: Money {
            minor_units: 50_000,
            currency: Currency(*b"IDR"),
        },
        reference: None,
        description: None,
        idempotency_key: Some("qr-retry-duplicate-2".to_string()),
    };
    let err = processor
        .authorize(&request)
        .await
        .expect_err("an unresolvable duplicate must still be an error");
    assert!(matches!(err, PaymentError::Duplicate(_)), "got {err:?}");
}

#[tokio::test]
async fn a_duplicate_authorize_for_a_different_amount_stays_a_duplicate() {
    // Same order id, different amount (key reuse / sanitisation
    // collision): the landed transaction is not this authorize.
    // sale() already refuses to resolve this shape; authorize()
    // resolved it via capture() with no amount cross-check, so a
    // settled Rp99,999 order reported Confirmed success for a
    // Rp50,000 request and booked the wrong amount.
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"Success","transaction_id":"tx-12","order_id":"QRIS-qr-authorize-mismatch","transaction_status":"settlement","gross_amount":"99999.00","payment_type":"qris"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let request = PaymentRequest {
        amount: Money {
            minor_units: 50_000,
            currency: Currency(*b"IDR"),
        },
        reference: None,
        description: None,
        idempotency_key: Some("qr-authorize-mismatch".to_string()),
    };
    let err = processor
        .authorize(&request)
        .await
        .expect_err("amount-mismatched duplicate must not resolve as success");
    assert!(matches!(err, PaymentError::Duplicate(_)), "got {err:?}");
}

#[tokio::test]
async fn a_retried_authorize_resolves_the_landed_pending_charge() {
    // Twin of the sale duplicate arm: the first charge landed but its
    // reply was lost, and the customer has not scanned yet, so the
    // landed transaction is still `pending` -- the normal state for a
    // fresh authorize. authorize() resolved duplicates through
    // capture()'s settlement poll instead: pending polled the full
    // budget and then surfaced as a terminal Duplicate, telling the
    // caller the authorize failed while a live QR existed at the
    // gateway (inviting a second charge under a new key). A landed
    // terminal state was likewise masked as Duplicate instead of the
    // Declined/Expired the sale arm reports.
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"Success","transaction_id":"tx-13","order_id":"QRIS-qr-authorize-pending","transaction_status":"pending","gross_amount":"50000.00","payment_type":"qris"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let result = processor
        .authorize(&sale_request("qr-authorize-pending"))
        .await
        .expect("a duplicate authorize must resolve the landed charge, not fail");
    assert!(result.success, "the landed QR is still live");
    assert_eq!(result.phase, PaymentPhase::Issued);
    assert_eq!(
        result.transaction_id.as_deref(),
        Some("QRIS-qr-authorize-pending")
    );
    assert_eq!(result.amount_charged.minor_units, 50_000);
    // Same message shape a fresh authorize returns when it carries no
    // QR payload: the bare status, never the sale arm's SCAN_QR form.
    assert_eq!(result.message.as_deref(), Some("pending"));

    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"denied by issuer","transaction_id":"tx-14","order_id":"QRIS-qr-authorize-denied","transaction_status":"deny","gross_amount":"50000.00","payment_type":"qris"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .authorize(&sale_request("qr-authorize-denied"))
        .await
        .expect_err("a denied landed charge must not resolve as success");
    assert!(
        matches!(err, PaymentError::Declined(_)),
        "terminal landed state must surface as Declined, not Duplicate: got {err:?}"
    );

    // Preserved capture-arm refusal: a settled landed body naming no
    // transaction id is not a handle authorize can return, so the
    // duplicate stands rather than booking Confirmed on order id alone.
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"Success","transaction_id":"","order_id":"QRIS-qr-authorize-blank-tx","transaction_status":"settlement","gross_amount":"50000.00","payment_type":"qris"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .authorize(&sale_request("qr-authorize-blank-tx"))
        .await
        .expect_err("settled duplicate with no transaction id must not resolve");
    assert!(matches!(err, PaymentError::Duplicate(_)), "got {err:?}");
}

fn sale_request(key: &str) -> PaymentRequest {
    PaymentRequest {
        amount: Money {
            minor_units: 50_000,
            currency: Currency(*b"IDR"),
        },
        reference: None,
        description: None,
        idempotency_key: Some(key.to_string()),
    }
}

#[tokio::test]
async fn a_retried_sale_resolves_the_landed_pending_charge() {
    // sale() is the keyed path ResilientProcessor retries (sale_is_keyed):
    // the first charge landed but its reply was lost, the retry gets 406
    // duplicate. authorize() already resolves this; sale() reported a
    // terminal Duplicate, so the caller recorded nothing while a live QR
    // (possibly already paid) existed at the gateway.
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"Success","transaction_id":"tx-9","order_id":"QRIS-qr-sale-duplicate","transaction_status":"pending","gross_amount":"50000.00","payment_type":"qris"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let result = processor
        .sale(&sale_request("qr-sale-duplicate"))
        .await
        .expect("a duplicate sale must resolve the landed charge, not fail");
    assert!(result.success, "the landed QR is still live");
    assert_eq!(result.phase, PaymentPhase::Issued);
    assert_eq!(
        result.transaction_id.as_deref(),
        Some("QRIS-qr-sale-duplicate")
    );
    assert_eq!(result.amount_charged.minor_units, 50_000);
    assert!(
        result
            .message
            .as_deref()
            .is_some_and(|m| m.starts_with("SCAN_QR|QRIS-qr-sale-duplicate")),
        "message: {:?}",
        result.message
    );
}

#[tokio::test]
async fn a_retried_sale_resolves_an_already_settled_charge() {
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"Success","transaction_id":"tx-10","order_id":"QRIS-qr-sale-settled","transaction_status":"settlement","gross_amount":"50000.00","payment_type":"qris"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let result = processor
        .sale(&sale_request("qr-sale-settled"))
        .await
        .expect("a duplicate sale that already settled must resolve");
    assert!(result.success);
    assert_eq!(result.phase, PaymentPhase::Confirmed);
    assert_eq!(result.amount_charged.minor_units, 50_000);
}

#[tokio::test]
async fn a_duplicate_sale_for_a_different_amount_stays_a_duplicate() {
    // Same order id, different amount: the landed transaction is not this
    // sale (key reuse / sanitisation collision). Resolving it as success
    // would book the wrong amount, so the duplicate must stand.
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"Success","transaction_id":"tx-11","order_id":"QRIS-qr-sale-mismatch","transaction_status":"settlement","gross_amount":"99999.00","payment_type":"qris"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .sale(&sale_request("qr-sale-mismatch"))
        .await
        .expect_err("amount-mismatched duplicate must not resolve as success");
    assert!(matches!(err, PaymentError::Duplicate(_)), "got {err:?}");
}

// ── Amount preflight ──────────────────────────────────────────

#[tokio::test]
async fn qris_zero_and_negative_amounts_are_refused_before_any_request() {
    // Unreachable endpoint: a Network error would prove the guard did not run.
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", "http://127.0.0.1:1/", true);
    for minor in [0, -50_000] {
        let mut request = sale_request("qr-amount-guard");
        request.amount.minor_units = minor;
        let err = processor.sale(&request).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "sale minor={minor}: got {err:?}"
        );
        let err = processor.authorize(&request).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "authorize minor={minor}: got {err:?}"
        );
    }
    let zero_idr = Money {
        minor_units: 0,
        currency: Currency(*b"IDR"),
    };
    let err = processor
        .refund("order-1", Some(zero_idr), None)
        .await
        .unwrap_err();
    assert!(matches!(err, PaymentError::InvalidAmount(_)), "got {err:?}");
}

// ── Charge/receipt cross-checks ───────────────────────────────
// A fresh charge was trusted on status_code alone: a response naming a
// different order, a different amount, or a denied transaction still
// issued a QR as success, and receipt() returned an amount for a
// transaction in ANY state, pending included.

/// Gateway whose `/charge` answers the given body (HTTP 201) and whose
/// status endpoint answers the same body.
fn spawn_charge_gateway(charge_response: &'static str) -> std::net::SocketAddr {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        for _ in 0..4 {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf);
            let body = charge_response;
            let response = format!(
                "HTTP/1.1 201 Created\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes());
            let _ = socket.flush();
        }
    });
    addr
}

#[tokio::test]
async fn a_charge_for_a_different_amount_is_not_issued() {
    let addr = spawn_charge_gateway(
        r#"{"status_code":"201","status_message":"created","transaction_id":"tx-a","order_id":"QRIS-qr-amount-xcheck","gross_amount":"99999.00","transaction_status":"pending","qr_string":"qr"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .sale(&sale_request("qr-amount-xcheck"))
        .await
        .expect_err("a QR for 99999 must not issue against a 50000 sale");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn a_charge_for_a_different_order_is_not_issued() {
    let addr = spawn_charge_gateway(
        r#"{"status_code":"201","status_message":"created","transaction_id":"tx-b","order_id":"QRIS-someone-else","gross_amount":"50000.00","transaction_status":"pending","qr_string":"qr"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .sale(&sale_request("qr-order-xcheck"))
        .await
        .expect_err("another order's QR must not issue for this sale");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn a_denied_charge_is_not_issued_as_success() {
    let addr = spawn_charge_gateway(
        r#"{"status_code":"201","status_message":"denied","transaction_id":"tx-c","order_id":"QRIS-qr-denied-xcheck","gross_amount":"50000.00","transaction_status":"deny"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .authorize(&sale_request("qr-denied-xcheck"))
        .await
        .expect_err("a denied transaction is not an issued QR");
    assert!(matches!(err, PaymentError::Declined(_)), "got {err:?}");
}

#[tokio::test]
async fn a_charge_body_reporting_an_error_code_is_not_issued() {
    let addr = spawn_charge_gateway(
        r#"{"status_code":"400","status_message":"bad request","transaction_id":"tx-d","order_id":"QRIS-qr-code-xcheck","gross_amount":"50000.00","transaction_status":"pending","qr_string":"qr"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .sale(&sale_request("qr-code-xcheck"))
        .await
        .expect_err("the body's own verdict must be honoured");
    assert!(
        !matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn a_matching_pending_charge_still_issues() {
    let addr = spawn_charge_gateway(
        r#"{"status_code":"201","status_message":"created","transaction_id":"tx-e","order_id":"QRIS-qr-ok-xcheck","gross_amount":"50000.00","transaction_status":"pending","qr_string":"qr-payload"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let result = processor.sale(&sale_request("qr-ok-xcheck")).await.unwrap();
    assert!(result.success);
    assert_eq!(result.phase, PaymentPhase::Issued);
    assert_eq!(result.amount_charged.minor_units, 50_000);
}

#[tokio::test]
async fn a_fresh_pending_charge_without_a_qr_payload_is_not_issued() {
    // `Issued` promises a QR the customer can scan: the payload rides
    // in `message` and no later door can fetch it (the status body
    // carries no QR field). A fresh pending charge with no payload --
    // absent, blank, or only a deeplink action the caller never
    // receives -- used to report success/Issued with nothing to scan,
    // so the sale booked an unpayable QR as issued and a cashier retry
    // minted a second live charge. The duplicate-resolve arm is the
    // deliberate exception (the first attempt already showed the QR);
    // a fresh charge is not.
    for (key, extra) in [
        ("qr-absent-xcheck", ""),
        ("qr-blank-xcheck", r#","qr_string":"""#),
        ("qr-space-xcheck", r#","qr_string":"   ""#),
        (
            "qr-action-xcheck",
            r#","actions":[{"name":"deeplink_redirect","url":"https://example.invalid/pay"}]"#,
        ),
    ] {
        let body: &'static str = Box::leak(
            format!(
                r#"{{"status_code":"201","status_message":"created","transaction_id":"tx-noqr","order_id":"QRIS-{key}","gross_amount":"50000.00","transaction_status":"pending"{extra}}}"#
            )
            .into_boxed_str(),
        );
        let addr = spawn_charge_gateway(body);
        let processor =
            QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
        // Both arms share the charge door; alternate so each is proven.
        let result = if key.contains("blank") || key.contains("action") {
            processor.authorize(&sale_request(key)).await
        } else {
            processor.sale(&sale_request(key)).await
        };
        let err = result.expect_err("a fresh charge with no QR payload is not issued");
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{key}: {err:?}"
        );
    }
}

#[tokio::test]
async fn a_receipt_for_an_unsettled_transaction_is_refused() {
    for (status, order) in [
        ("pending", "order-pending-receipt"),
        ("expire", "order-expired-receipt"),
        ("deny", "order-denied-receipt"),
    ] {
        let body: &'static str = Box::leak(
            format!(
                r#"{{"status_code":"200","status_message":"ok","transaction_id":"tx-r","order_id":"{order}","gross_amount":"50000.00","transaction_status":"{status}","currency":"IDR"}}"#
            )
            .into_boxed_str(),
        );
        let addr = spawn_gateway(body);
        let processor =
            QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
        let err = processor
            .receipt(order)
            .await
            .expect_err("no receipt before settlement");
        match status {
            "expire" => assert!(matches!(err, PaymentError::Expired(_)), "got {err:?}"),
            "deny" => assert!(matches!(err, PaymentError::Declined(_)), "got {err:?}"),
            _ => assert!(
                matches!(err, PaymentError::InvalidResponse(_)),
                "got {err:?}"
            ),
        }
    }
}

#[tokio::test]
async fn a_receipt_named_by_transaction_id_is_returned() {
    // capture() hands the caller the Midtrans transaction_id, and
    // capture/refund/void all accept either echoed id as linkage.
    // receipt() alone demanded order_id, so the id capture returned
    // could never receipt the settled payment it proved.
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-r3","order_id":"order-mine","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let receipt = processor
        .receipt("tx-r3")
        .await
        .expect("receipt by the transaction id capture returned");
    assert_eq!(receipt.transaction_id, "tx-r3");
    assert_eq!(receipt.amount.minor_units, 50_000);
}

#[tokio::test]
async fn a_receipt_for_another_order_is_refused() {
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-r2","order_id":"order-other","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .receipt("order-mine")
        .await
        .expect_err("another order's receipt must not be returned");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

// ── Refund response cross-check ───────────────────────────────
// The refund response was trusted on `status_code == "200"`
// alone: a body refunding a different amount, naming another
// order, in another currency, or with a non-200 body verdict
// still reported success (or a silent success:false) and booked
// the echoed amount. The status mock also serves the original-
// transaction lookup the refund ceiling check performs.

async fn qris_refund_response_case(refund_body: &str) -> Result<PaymentResult, PaymentError> {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-refund-x/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-refund-x","order_id":"order-refund-x","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/order-refund-x/refund"))
        .respond_with(ResponseTemplate::new(200).set_body_string(refund_body.to_string()))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let amount = Money {
        minor_units: 10_000,
        currency: Currency(*b"IDR"),
    };
    processor.refund("order-refund-x", Some(amount), None).await
}

#[tokio::test]
async fn qris_refund_response_mismatches_are_invalid_response() {
    for (label, body) in [
        (
            "amount",
            r#"{"transaction_id":"tx-refund-x","order_id":"order-refund-x","refund_amount":"9999.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
        ),
        (
            "other order",
            r#"{"transaction_id":"tx-refund-x","order_id":"order-other","refund_amount":"10000.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
        ),
        (
            "currency",
            r#"{"transaction_id":"tx-refund-x","order_id":"order-refund-x","refund_amount":"10000.00","currency":"USD","status_code":"200","status_message":"ok"}"#,
        ),
        (
            "zero amount",
            r#"{"transaction_id":"tx-refund-x","order_id":"order-refund-x","refund_amount":"0.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
        ),
        (
            "empty transaction id",
            r#"{"transaction_id":"","order_id":"order-refund-x","refund_amount":"10000.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
        ),
    ] {
        let err = qris_refund_response_case(body)
            .await
            .expect_err(&format!("{label}: mismatched refund response must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label}: got {err:?}"
        );
    }
}

#[tokio::test]
async fn qris_refund_body_verdict_failure_is_not_silent_non_success() {
    // HTTP 200 with a non-200 body verdict is the gateway refusing
    // the refund; it must surface as an error, not Ok(success:false)
    // with a booked amount.
    let err = qris_refund_response_case(
        r#"{"transaction_id":"tx-refund-x","order_id":"order-refund-x","refund_amount":"10000.00","currency":"IDR","status_code":"412","status_message":"refund not allowed"}"#,
    )
    .await
    .expect_err("a refused refund body verdict must be an error");
    assert!(
        !matches!(err, PaymentError::InvalidResponse(_)) || err.to_string().contains("412"),
        "got {err:?}"
    );
}

// ── Refund ceiling ────────────────────────────────────────────
// QRIS was the only driver whose refund ceiling was purely
// gateway-guarded: a stated refund above the original charge, or
// against a transaction that never settled, was submitted and
// left for Midtrans to reject. The status endpoint already
// reports the original gross amount, currency, and state.

async fn qris_refund_ceiling_case(
    status_body: &str,
    refund_minor: i64,
) -> (Result<PaymentResult, PaymentError>, Vec<String>) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-ceiling/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(status_body.to_string()))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/order-ceiling/refund"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"transaction_id":"tx-ceiling","order_id":"order-ceiling","refund_amount":"60000.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let amount = Money {
        minor_units: refund_minor,
        currency: Currency(*b"IDR"),
    };
    let result = processor.refund("order-ceiling", Some(amount), None).await;
    let paths = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| format!("{} {}", r.method, r.url.path()))
        .collect();
    (result, paths)
}

#[tokio::test]
async fn qris_refund_exceeding_original_is_refused_before_submitting() {
    let (result, paths) = qris_refund_ceiling_case(
        r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-ceiling","order_id":"order-ceiling","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR"}"#,
        60_000,
    )
    .await;
    let err = result.expect_err("refund above the original charge must refuse locally");
    assert!(matches!(err, PaymentError::InvalidAmount(_)), "got {err:?}");
    assert_eq!(
        paths,
        vec!["GET /order-ceiling/status".to_string()],
        "the refund must not be submitted"
    );
}

#[tokio::test]
async fn qris_refund_against_unsettled_or_foreign_original_is_refused() {
    for (label, status_body) in [
        (
            "pending",
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-ceiling","order_id":"order-ceiling","gross_amount":"50000.00","transaction_status":"pending","currency":"IDR"}"#,
        ),
        (
            "other currency",
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-ceiling","order_id":"order-ceiling","gross_amount":"50000.00","transaction_status":"settlement","currency":"USD"}"#,
        ),
        (
            "other order",
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-other","order_id":"order-other","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR"}"#,
        ),
    ] {
        let (result, paths) = qris_refund_ceiling_case(status_body, 10_000).await;
        let err = result.expect_err(&format!("{label}: refund must refuse locally"));
        assert!(
            matches!(
                err,
                PaymentError::InvalidAmount(_) | PaymentError::InvalidResponse(_)
            ),
            "{label}: got {err:?}"
        );
        assert_eq!(
            paths,
            vec!["GET /order-ceiling/status".to_string()],
            "{label}: the refund must not be submitted"
        );
    }
}

#[tokio::test]
async fn qris_full_refund_echo_above_original_is_invalid_response() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // A full refund (amount: None) states no amount to echo, but the
    // original gross amount was already fetched for the ceiling
    // check: a refund body echoing MORE than the original charge
    // must not book as a Confirmed refund of money never taken.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-full-over/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-full-over","order_id":"order-full-over","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/order-full-over/refund"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"transaction_id":"tx-full-over","order_id":"order-full-over","refund_amount":"60000.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let err = processor
        .refund("order-full-over", None, None)
        .await
        .expect_err("full refund echo above the original charge must refuse");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn a_duplicate_sale_in_a_terminal_state_reports_that_state() {
    // The landed transaction is this sale, but it already died at the
    // gateway: resolving the duplicate must surface Declined/Expired, not
    // a live QR and not the raw duplicate.
    for (label, body, expect_declined) in [
        (
            "deny with message",
            r#"{"status_code":"200","status_message":"denied by issuer","transaction_id":"tx-d1","order_id":"QRIS-qr-dup-deny","transaction_status":"deny","gross_amount":"50000.00","payment_type":"qris"}"#,
            true,
        ),
        (
            "failure without message",
            r#"{"status_code":"200","status_message":"","transaction_id":"tx-d2","order_id":"QRIS-qr-dup-fail","transaction_status":"failure","gross_amount":"50000.00","payment_type":"qris"}"#,
            true,
        ),
        (
            "expire with message",
            r#"{"status_code":"200","status_message":"qr expired","transaction_id":"tx-d3","order_id":"QRIS-qr-dup-exp","transaction_status":"expire","gross_amount":"50000.00","payment_type":"qris"}"#,
            false,
        ),
        (
            "expire without message",
            r#"{"status_code":"200","status_message":"","transaction_id":"tx-d4","order_id":"QRIS-qr-dup-exp2","transaction_status":"expire","gross_amount":"50000.00","payment_type":"qris"}"#,
            false,
        ),
    ] {
        let key = match label {
            "deny with message" => "qr-dup-deny",
            "failure without message" => "qr-dup-fail",
            "expire with message" => "qr-dup-exp",
            _ => "qr-dup-exp2",
        };
        let addr = spawn_gateway(body);
        let processor =
            QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
        let err = processor
            .sale(&sale_request(key))
            .await
            .expect_err(&format!(
                "{label}: terminal duplicate must not resolve as success"
            ));
        if expect_declined {
            assert!(matches!(err, PaymentError::Declined(_)), "{label}: {err:?}");
        } else {
            assert!(matches!(err, PaymentError::Expired(_)), "{label}: {err:?}");
        }
    }

    // An unrecognised landed state, or another order's transaction, proves
    // nothing about this sale: the duplicate stands.
    for (key, body) in [
        (
            "qr-dup-unknown",
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-d5","order_id":"QRIS-qr-dup-unknown","transaction_status":"authorize","gross_amount":"50000.00","payment_type":"qris"}"#,
        ),
        (
            "qr-dup-other",
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-d6","order_id":"QRIS-someone-else","transaction_status":"settlement","gross_amount":"50000.00","payment_type":"qris"}"#,
        ),
    ] {
        let addr = spawn_gateway(body);
        let processor =
            QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
        let err = processor
            .sale(&sale_request(key))
            .await
            .expect_err("unproven duplicate must stay a duplicate");
        assert!(matches!(err, PaymentError::Duplicate(_)), "{key}: {err:?}");
    }
    assert!(QrisPaymentProcessor::new("k", true).sale_is_keyed());
}

#[tokio::test]
async fn capture_poll_terminal_states_surface_immediately() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    for (label, body, expect_declined) in [
        (
            "deny",
            r#"{"status_code":"200","status_message":"denied","transaction_id":"tx-p1","order_id":"order-poll","transaction_status":"deny","gross_amount":"50000.00"}"#,
            true,
        ),
        (
            "cancel without message",
            r#"{"status_code":"200","status_message":"","transaction_id":"tx-p2","order_id":"order-poll","transaction_status":"cancel","gross_amount":"50000.00"}"#,
            true,
        ),
        (
            "failure",
            r#"{"status_code":"200","status_message":"failed","transaction_id":"tx-p5","order_id":"order-poll","transaction_status":"failure","gross_amount":"50000.00"}"#,
            true,
        ),
        (
            "failure without message",
            r#"{"status_code":"200","status_message":"","transaction_id":"tx-p6","order_id":"order-poll","transaction_status":"failure","gross_amount":"50000.00"}"#,
            true,
        ),
        (
            "expire",
            r#"{"status_code":"200","status_message":"expired","transaction_id":"tx-p3","order_id":"order-poll","transaction_status":"expire","gross_amount":"50000.00"}"#,
            false,
        ),
        (
            "expire without message",
            r#"{"status_code":"200","status_message":"","transaction_id":"tx-p4","order_id":"order-poll","transaction_status":"expire","gross_amount":"50000.00"}"#,
            false,
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/order-poll/status"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body.to_string()))
            .mount(&server)
            .await;
        let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
        let err = processor
            .capture("order-poll")
            .await
            .expect_err(&format!("{label}: terminal poll state must error"));
        if expect_declined {
            assert!(matches!(err, PaymentError::Declined(_)), "{label}: {err:?}");
        } else {
            assert!(matches!(err, PaymentError::Expired(_)), "{label}: {err:?}");
        }
    }
}

#[tokio::test]
async fn capture_poll_refunded_states_are_terminal_not_transient_timeout() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // A refunded / partially refunded transaction will never settle by
    // polling longer: the money already went back (in part or in full),
    // so capture can neither confirm the gross nor wait it out. The
    // poll used to treat both states as still-pending, burn the full
    // 30-attempt budget, and surface a Transient Timeout -- inviting a
    // keyed retry/fallback to issue a second charge for a payment the
    // gateway already reversed, and telling the caller (per capture's
    // doc) to re-enter capture until settlement that cannot come.
    // Terminal InvalidResponse on the first poll instead: no booking,
    // no retry, reconciliation owns the reversal.
    for (label, status) in [("refund", "refund"), ("partial_refund", "partial_refund")] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/order-refunded/status"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"status_code":"200","status_message":"ok","transaction_id":"tx-rf","order_id":"order-refunded","transaction_status":"{status}","gross_amount":"50000.00","currency":"IDR","payment_type":"qris"}}"#
            )))
            .mount(&server)
            .await;
        let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
        let err = processor
            .capture("order-refunded")
            .await
            .expect_err(&format!("{label}: refunded poll state must error"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label}: expected terminal InvalidResponse, got {err:?}"
        );
        assert_eq!(
            err.classify(),
            crate::error::ErrorClass::Terminal,
            "{label}: a reversed payment must not classify Transient"
        );
        let requests = server.received_requests().await.unwrap_or_default();
        assert_eq!(
            requests.len(),
            1,
            "{label}: terminal state must surface on the first poll, not after the budget"
        );
    }
}

#[tokio::test]
async fn malformed_refund_and_cancel_bodies_are_invalid_response() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Refund: settled original, then a non-JSON refund body.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-mal/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-mal","order_id":"order-mal","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/order-mal/refund"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/order-mal/cancel"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let amount = Money {
        minor_units: 10_000,
        currency: Currency(*b"IDR"),
    };
    assert!(matches!(
        processor.refund("order-mal", Some(amount), None).await,
        Err(PaymentError::InvalidResponse(_))
    ));
    assert!(matches!(
        processor.void("order-mal").await,
        Err(PaymentError::InvalidResponse(_))
    ));
}

#[test]
fn midtrans_classification_without_a_message_still_names_the_code() {
    let err = QrisPaymentProcessor::classify_midtrans_status("500", "");
    assert!(matches!(err, PaymentError::Network(_)));
    assert!(err.to_string().contains("500"), "{err}");
}

#[tokio::test]
async fn a_fresh_charge_in_a_terminal_or_unexpected_state_is_not_issued() {
    // A fresh QRIS charge is `pending` until scanned. An already-expired,
    // cancelled, or failed transaction must surface as that terminal state,
    // and a state a fresh charge cannot be in (already settled, awaiting
    // authorisation) must not issue a QR booked against this sale either.
    // A terminal state with no gateway message still names the state, so
    // the cashier is not shown an empty refusal.
    for (key, state, message) in [
        ("qr-expired-xcheck", "expire", "qr expired"),
        ("qr-cancelled-xcheck", "cancel", ""),
        ("qr-failed-xcheck", "failure", ""),
        ("qr-settled-xcheck", "settlement", "settled"),
        ("qr-authorize-xcheck", "authorize", "authorised"),
    ] {
        let body: &'static str = Box::leak(
            format!(
                r#"{{"status_code":"201","status_message":"{message}","transaction_id":"tx-s","order_id":"QRIS-{key}","gross_amount":"50000.00","transaction_status":"{state}","qr_string":"qr"}}"#
            )
            .into_boxed_str(),
        );
        let addr = spawn_charge_gateway(body);
        let processor =
            QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
        let err = processor
            .sale(&sale_request(key))
            .await
            .expect_err(&format!("a fresh charge in state {state} is not a live QR"));
        match state {
            "expire" => assert!(matches!(err, PaymentError::Expired(_)), "{state}: {err:?}"),
            "cancel" | "failure" => {
                assert!(matches!(err, PaymentError::Declined(_)), "{state}: {err:?}");
                assert!(
                    err.to_string().contains(state),
                    "empty gateway message must still name the state: {err}"
                );
            }
            _ => {
                assert!(
                    matches!(err, PaymentError::InvalidResponse(_)),
                    "{state}: {err:?}"
                );
                assert!(
                    err.to_string().contains(state),
                    "unexpected state must be named: {err}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_duplicate_sale_whose_status_query_is_unreadable_stays_a_duplicate() {
    // Resolving a duplicate sale trusts the status query to prove the
    // landed transaction is this sale. A status body that cannot be
    // parsed, or whose own verdict is an error, proves nothing: the
    // original duplicate stands rather than a guessed success or a
    // fresh error that loses the duplicate-order handle.
    for (key, status_body) in [
        ("qr-dup-garbage", "not json"),
        (
            "qr-dup-body404",
            r#"{"status_code":"404","status_message":"transaction not found"}"#,
        ),
    ] {
        let addr = spawn_gateway(status_body);
        let processor =
            QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
        let err = processor
            .sale(&sale_request(key))
            .await
            .expect_err("an unreadable status query must not resolve the duplicate");
        assert!(matches!(err, PaymentError::Duplicate(_)), "{key}: {err:?}");
    }
}

#[tokio::test]
async fn qris_unbuildable_client_refuses_instead_of_plain_fallback() {
    // Builder failure used to fall back to a plain client —
    // unbounded, proxy-honouring, redirect-following, and missing
    // the default auth header. Calls must refuse instead.
    let mut proc = QrisPaymentProcessor::new("server-key-unbuildable", false);
    proc.client = None;
    let err = proc
        .post_json("/charge", serde_json::json!({"amount": 1000}))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PaymentError::Network(msg) if msg.contains("unavailable")),
        "{err:?}"
    );
    let err = proc.get_json("/status/order_1").await.unwrap_err();
    assert!(
        matches!(&err, PaymentError::Network(msg) if msg.contains("unavailable")),
        "{err:?}"
    );
}

#[tokio::test]
async fn qris_blank_transaction_id_is_not_confirmed_cancelled_or_receipted() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Twin of the Square/Stripe blank-id fixes and of this driver's own
    // refund cross-check (which already refuses a blank transaction id):
    // a settled status body or a 200 cancel body naming no transaction
    // reported Confirmed success carrying transaction_id Some("") — a
    // paid/cancelled booking with nothing to refund, void, or reconcile.
    // A settled body naming neither the requested order nor its own
    // transaction id likewise confirmed a sale it does not identify.
    for (label, id) in [("empty", ""), ("whitespace", "   ")] {
        // capture: settled, correct order, blank transaction id.
        let server = MockServer::start().await;
        let body = format!(
            r#"{{"status_code":"200","status_message":"ok","transaction_id":"{id}","order_id":"order-blank","transaction_status":"settlement","gross_amount":"50000.00","currency":"IDR"}}"#
        );
        Mock::given(method("GET"))
            .and(path("/order-blank/status"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
        let err = processor
            .capture("order-blank")
            .await
            .expect_err(&format!("{label}: blank-id settlement must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label} capture: got {err:?}"
        );
        // receipt: same settled body must not receipt a blank id.
        let err = processor
            .receipt("order-blank")
            .await
            .expect_err(&format!("{label}: blank-id receipt must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label} receipt: got {err:?}"
        );
        // void: 200 cancel naming no transaction.
        let server = MockServer::start().await;
        let body = format!(
            r#"{{"transaction_id":"{id}","status_code":"200","status_message":"Success, transaction is canceled"}}"#
        );
        Mock::given(method("POST"))
            .and(path("/order-blank/cancel"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
        let err = processor
            .void("order-blank")
            .await
            .expect_err(&format!("{label}: blank-id cancel must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label} void: got {err:?}"
        );
    }
    // capture: settled body identifying neither the requested order
    // (blank order id) nor the requested id as its transaction id.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-blank/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-foreign","order_id":"","transaction_status":"settlement","gross_amount":"50000.00","currency":"IDR"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let err = processor
        .capture("order-blank")
        .await
        .expect_err("settlement naming no requested id must refuse");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "unidentified settlement: got {err:?}"
    );
}

#[tokio::test]
async fn a_duplicate_status_naming_no_requested_id_stays_a_duplicate() {
    // Twin of the capture linkage check: resolve_duplicate_sale let an
    // EMPTY order_id bypass the cross-check, so a settled body naming
    // neither the requested order nor its transaction id (foreign or
    // blank) resolved Confirmed for this sale on amount alone — and
    // same-amount sales are the common case, not a coincidence guard.
    for (label, key, tx_id, state) in [
        (
            "foreign settled",
            "qr-dup-unlinked-settled",
            "tx-foreign",
            "settlement",
        ),
        ("blank settled", "qr-dup-unlinked-blank", "", "settlement"),
        (
            "foreign pending",
            "qr-dup-unlinked-pending",
            "tx-foreign",
            "pending",
        ),
    ] {
        let body: &'static str = Box::leak(
            format!(
                r#"{{"status_code":"200","status_message":"Success","transaction_id":"{tx_id}","order_id":"","transaction_status":"{state}","gross_amount":"50000.00","payment_type":"qris"}}"#
            )
            .into_boxed_str(),
        );
        let addr = spawn_gateway(body);
        let processor =
            QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
        let err = processor
            .sale(&sale_request(key))
            .await
            .expect_err(&format!("{label}: unlinked duplicate must not resolve"));
        assert!(
            matches!(err, PaymentError::Duplicate(_)),
            "{label}: got {err:?}"
        );
    }
}

#[tokio::test]
async fn a_charge_with_blank_transaction_id_but_echoed_order_still_issues() {
    // Deliberate asymmetry with capture/receipt/void, whose returned
    // handle IS the transaction id: a fresh charge returns the derived
    // order id as its handle (capture/refund/void all address Midtrans
    // by order id), the echoed order id + amount + pending state prove
    // linkage, and phase is Issued, not Confirmed — no money booked.
    // Refusing here would strand a live QR the customer may still pay,
    // with the caller recording failure. Capture still refuses a
    // settled body whose transaction id stays blank.
    let addr = spawn_charge_gateway(
        r#"{"status_code":"201","status_message":"created","transaction_id":"","order_id":"QRIS-qr-blank-tx-charge","gross_amount":"50000.00","transaction_status":"pending","qr_string":"qr-payload"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let result = processor
        .sale(&sale_request("qr-blank-tx-charge"))
        .await
        .expect("order-linked pending charge must issue");
    assert!(result.success);
    assert_eq!(result.phase, PaymentPhase::Issued);
    assert_eq!(
        result.transaction_id.as_deref(),
        Some("QRIS-qr-blank-tx-charge")
    );
}

#[tokio::test]
async fn qris_refund_empty_order_id_does_not_bypass_linkage() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Same empty-order bypass as the duplicate resolver, on both refund
    // doors: (a) a 200 refund body with empty order_id and a foreign
    // transaction id reported Confirmed success for a refund it does
    // not identify; (b) an original-transaction lookup naming neither
    // id let the ceiling/state guard run against another transaction
    // and still submit the refund.
    let err = qris_refund_response_case(
        r#"{"transaction_id":"tx-foreign","order_id":"","refund_amount":"10000.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
    )
    .await
    .expect_err("unlinked refund response must refuse");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "response: got {err:?}"
    );

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-refund-unlinked/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-foreign","order_id":"","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/order-refund-unlinked/refund"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"transaction_id":"tx-refund-unlinked","order_id":"order-refund-unlinked","refund_amount":"10000.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let amount = Money {
        minor_units: 10_000,
        currency: Currency(*b"IDR"),
    };
    let err = processor
        .refund("order-refund-unlinked", Some(amount), None)
        .await
        .expect_err("unlinked original lookup must refuse before submitting");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "lookup: got {err:?}"
    );
}

#[tokio::test]
async fn qris_void_must_name_the_requested_transaction() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // CancelResponse never parsed order_id (Midtrans cancel bodies
    // carry it), so any non-blank transaction id in a 200 body booked
    // a Confirmed void — including another order's cancellation,
    // while this sale's QR stayed live and payable.
    for (label, body) in [
        (
            "foreign order",
            r#"{"transaction_id":"tx-foreign","order_id":"order-other","status_code":"200","status_message":"Success, transaction is canceled"}"#,
        ),
        (
            "empty order, foreign transaction",
            r#"{"transaction_id":"tx-foreign","order_id":"","status_code":"200","status_message":"Success, transaction is canceled"}"#,
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/order-void-x/cancel"))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(&server)
            .await;
        let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
        let err = processor
            .void("order-void-x")
            .await
            .expect_err(&format!("{label}: unlinked cancel must refuse"));
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "{label}: got {err:?}"
        );
    }
    // The documented cancel shape echoes the requested order id with
    // Midtrans's own transaction id: that still voids.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/order-void-x/cancel"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"transaction_id":"tx-void-x","order_id":"order-void-x","status_code":"200","status_message":"Success, transaction is canceled"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let result = processor
        .void("order-void-x")
        .await
        .expect("linked cancel voids");
    assert!(result.success);
    assert_eq!(result.phase, PaymentPhase::Confirmed);
    assert_eq!(result.transaction_id.as_deref(), Some("tx-void-x"));
}

#[tokio::test]
async fn qris_over_ceiling_amounts_are_refused_before_any_request() {
    // Twin of the Stripe ceiling guard: require_positive_amount alone
    // let i64::MAX through to Midtrans — an amount no ledger row may
    // carry (house ingest ceiling, MAX_MINOR_UNITS) must be refused
    // locally. Unreachable endpoint: a Network error would prove the
    // guard did not run.
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", "http://127.0.0.1:1/", true);
    for minor in [foundation::money::MAX_MINOR_UNITS + 1, i64::MAX] {
        let mut request = sale_request("qr-ceiling-guard");
        request.amount.minor_units = minor;
        let err = processor.sale(&request).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "sale minor={minor}: got {err:?}"
        );
        let err = processor.authorize(&request).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "authorize minor={minor}: got {err:?}"
        );
        let err = processor
            .refund("order-1", Some(request.amount), None)
            .await
            .unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "refund minor={minor}: got {err:?}"
        );
    }
}

#[tokio::test]
async fn qris_over_ceiling_or_non_positive_settlement_is_not_success() {
    // Capture carries no expected amount, so a settlement body echoing
    // an over-ceiling (or negative/zero) gross_amount booked that
    // figure as Confirmed money. The ceiling itself stays legitimate.
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    for amount in [foundation::money::MAX_MINOR_UNITS + 1, i64::MAX, -5, 0] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/order-big/status"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"status_code":"200","status_message":"Success","transaction_id":"tx-big","order_id":"order-big","transaction_status":"settlement","gross_amount":"{amount}.00","currency":"IDR","payment_type":"qris"}}"#
            )))
            .mount(&server)
            .await;
        let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
        let err = processor.capture("order-big").await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidResponse(_)),
            "amount={amount}: got {err:?}"
        );
    }
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-max/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"status_code":"200","status_message":"Success","transaction_id":"tx-max","order_id":"order-max","transaction_status":"settlement","gross_amount":"{}.00","currency":"IDR","payment_type":"qris"}}"#,
            foundation::money::MAX_MINOR_UNITS
        )))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let result = processor.capture("order-max").await.unwrap();
    assert!(result.success);
    assert_eq!(
        result.amount_charged.minor_units,
        foundation::money::MAX_MINOR_UNITS
    );
}

#[test]
fn qris_action_debug_never_prints_the_url() {
    let action = QrisAction {
        name: "deeplink_redirect".into(),
        url: "https://pay.example/redirect?token=do-not-print".into(),
    };
    let printed = format!("{action:?}");
    assert!(!printed.contains("do-not-print"), "{printed}");
    assert!(!printed.contains("pay.example"), "{printed}");
    assert!(printed.contains("<redacted>"), "{printed}");
    assert!(printed.contains("deeplink_redirect"), "{printed}");
}

#[test]
fn qris_charge_response_debug_never_prints_qr_payload() {
    let resp: QrisChargeResponse = serde_json::from_value(serde_json::json!({
        "transaction_id": "tx-1",
        "qr_string": "000201-do-not-print-qr-payload",
        "actions": [{"name": "deeplink_redirect", "url": "https://pay.example/?t=do-not-print"}]
    }))
    .expect("charge response parses");
    let printed = format!("{resp:?}");
    assert!(!printed.contains("do-not-print"), "{printed}");
    assert!(printed.contains("<redacted>"), "{printed}");
    assert!(printed.contains("tx-1"), "{printed}");
}

#[tokio::test]
async fn a_charge_for_less_than_the_sale_is_not_issued() {
    // Mutation survivor (Agent #3, 2026-12-30): weakening the charge
    // cross-check to `amount > requested` survived — only an
    // over-amount QR was pinned. A QR collecting less than the sale
    // total must not issue as that sale's payment.
    let addr = spawn_charge_gateway(
        r#"{"status_code":"201","status_message":"created","transaction_id":"tx-under","order_id":"QRIS-qr-under-xcheck","gross_amount":"49999.00","transaction_status":"pending","qr_string":"qr"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .sale(&sale_request("qr-under-xcheck"))
        .await
        .expect_err("a QR for 49999 must not issue against a 50000 sale");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn qris_full_refund_echo_equal_to_original_succeeds() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Mutation survivor (Agent #3, 2026-12-30): `refunded > original`
    // -> `>=` survived — the over-echo refusal was pinned, a full
    // refund echoing exactly the original charge was not.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-full-eq/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-full-eq","order_id":"order-full-eq","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/order-full-eq/refund"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"transaction_id":"tx-full-eq","order_id":"order-full-eq","refund_amount":"50000.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let result = processor
        .refund("order-full-eq", None, None)
        .await
        .expect("full refund echoing the original charge is legitimate");
    assert!(result.success);
    assert_eq!(result.phase, PaymentPhase::Confirmed);
    assert_eq!(result.amount_charged.minor_units, 50_000);
}

#[tokio::test]
async fn qris_capture_status_is_a_confirmed_success() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Mutation survivor (Agent #3, 2026-12-30): dropping `capture`
    // from the capture success predicate survived — poll_status
    // returns on capture, but only settlement success was pinned.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-capture-status/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-cap","order_id":"order-capture-status","gross_amount":"50000.00","transaction_status":"capture","currency":"IDR"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let result = processor
        .capture("order-capture-status")
        .await
        .expect("capture status is a landed payment");
    assert!(result.success);
    assert_eq!(result.phase, PaymentPhase::Confirmed);
    assert_eq!(result.amount_charged.minor_units, 50_000);
}

#[tokio::test]
async fn qris_capture_refuses_a_settled_body_in_another_currency() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Twin gap: refund (original + echo), receipt, and duplicate-sale
    // resolution all refuse a non-IDR currency, but capture hardcoded
    // IDR onto whatever gross_amount settled. A USD 50.00 settlement
    // therefore booked as a Confirmed IDR 5,000 capture.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-capture-usd/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-cap-usd","order_id":"order-capture-usd","gross_amount":"5000.00","transaction_status":"settlement","currency":"USD"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let err = processor
        .capture("order-capture-usd")
        .await
        .expect_err("a non-IDR settlement must not book as IDR");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn qris_capture_refuses_a_settled_non_qris_transaction() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Twin gap (currency shape, 22d3a2d6e): `payment_type` was parsed
    // on the status body but never checked, so a settled credit_card
    // transaction on the same merchant account -- order-id reuse
    // across channels, or a card transaction id handed to this driver
    // -- booked as a Confirmed QRIS capture. The tender, fees, and
    // chargeback exposure are the card's, not QRIS's. An absent
    // payment_type stays acceptable (older bodies omit it, as with
    // currency); a stated non-QRIS one is not this charge.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-capture-card/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-cap-card","order_id":"order-capture-card","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR","payment_type":"credit_card"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let err = processor
        .capture("order-capture-card")
        .await
        .expect_err("a settled card transaction must not book as QRIS capture");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn qris_receipt_refuses_a_settled_non_qris_transaction() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Receipt twin of the capture door: the receipt hardcodes
    // PaymentMethod::Qr, so a settled card body produced a QR receipt
    // for money that never moved over QRIS.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-receipt-card/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-rcpt-card","order_id":"order-receipt-card","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR","payment_type":"credit_card"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let err = processor
        .receipt("order-receipt-card")
        .await
        .expect_err("a settled card transaction must not yield a QRIS receipt");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn qris_refund_refuses_a_non_qris_original_without_submitting() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Refund twin: the original lookup checked linkage, currency,
    // state, and ceiling but not tender, so a QRIS refund was
    // submitted against a settled card transaction and booked as a
    // Confirmed QRIS refund. Refusal must happen before any POST.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/order-refund-card/status"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"status_code":"200","status_message":"ok","transaction_id":"tx-ref-card","order_id":"order-refund-card","gross_amount":"50000.00","transaction_status":"settlement","currency":"IDR","payment_type":"credit_card"}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/order-refund-card/refund"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"transaction_id":"tx-ref-card","order_id":"order-refund-card","refund_amount":"50000.00","currency":"IDR","status_code":"200","status_message":"ok"}"#,
        ))
        .expect(0)
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let err = processor
        .refund("order-refund-card", None, None)
        .await
        .expect_err("a card original must not be refunded as QRIS");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn a_duplicate_sale_for_a_non_qris_transaction_stays_a_duplicate() {
    // Duplicate-resolve twin: the landed transaction under this order
    // id settled by card, so resolving the duplicate as a Confirmed
    // QRIS sale books the wrong tender. The duplicate must stand.
    let addr = spawn_gateway(
        r#"{"status_code":"200","status_message":"Success","transaction_id":"tx-dup-card","order_id":"QRIS-qr-sale-card","transaction_status":"settlement","gross_amount":"50000.00","currency":"IDR","payment_type":"credit_card"}"#,
    );
    let processor =
        QrisPaymentProcessor::new_with_endpoint("server-key", &format!("http://{addr}"), true);
    let err = processor
        .sale(&sale_request("qr-sale-card"))
        .await
        .expect_err("a card settlement must not resolve a QRIS duplicate");
    assert!(matches!(err, PaymentError::Duplicate(_)), "got {err:?}");
}

#[tokio::test]
async fn qris_sale_refuses_a_charge_response_for_another_payment_type() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    // Charge door: the charge response did not even parse
    // payment_type, so a pending non-QRIS charge body carrying a QR
    // payload issued as this sale's live QR.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/charge"))
        .respond_with(ResponseTemplate::new(201).set_body_string(
            r#"{"status_code":"201","status_message":"ok","transaction_id":"tx-charge-card","order_id":"QRIS-qr-charge-card","gross_amount":"50000.00","transaction_status":"pending","currency":"IDR","payment_type":"credit_card","qr_string":"000201-not-a-qris-payload"}"#,
        ))
        .mount(&server)
        .await;
    let processor = QrisPaymentProcessor::new_with_endpoint("server-key", &server.uri(), true);
    let err = processor
        .sale(&sale_request("qr-charge-card"))
        .await
        .expect_err("a non-QRIS charge response must not issue as a QRIS sale");
    assert!(
        matches!(err, PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}
