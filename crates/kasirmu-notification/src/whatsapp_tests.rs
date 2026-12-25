// P2-6: `std::env::set_var` / `remove_var` are `unsafe` as of Rust 2024.
// These calls are TEST-ONLY and serialised by `serial_test::serial`, so the
// crate-level `#![deny(unsafe_code)]` in `lib.rs` holds for every shipping
// path — the same file-scoped opt-out the repo uses at
// `kasirmu-security/src/windows.rs:13`.
#![allow(unsafe_code)]

use super::*;

#[test]
fn validate_phone_accepts_valid_number() {
    assert!(WhatsAppClient::validate_phone("+6281234567890").is_ok());
    assert!(WhatsAppClient::validate_phone("+1234567890").is_ok());
}

#[test]
fn validate_phone_rejects_empty() {
    let err = WhatsAppClient::validate_phone("").unwrap_err();
    assert!(err.to_string().contains("international format"));
}

#[test]
fn validate_phone_rejects_no_plus() {
    let err = WhatsAppClient::validate_phone("6281234567890").unwrap_err();
    assert!(err.to_string().contains("international format"));
}

#[test]
fn validate_phone_rejects_too_short() {
    let err = WhatsAppClient::validate_phone("+123").unwrap_err();
    assert!(err.to_string().contains("too few digits"));
}

#[test]
#[serial_test::serial]
fn from_env_missing_vars_returns_config_error() {
    // Save original values so we can restore after the test.
    // SAFETY: serial_test::serial serializes access to this test,
    // preventing races with other tests that read these env vars.
    let saved_phone_id = std::env::var("WHATSAPP_PHONE_NUMBER_ID").ok();
    let saved_access_token = std::env::var("WHATSAPP_ACCESS_TOKEN").ok();
    let saved_app_secret = std::env::var("WHATSAPP_APP_SECRET").ok();

    // Clear env vars to simulate missing config
    unsafe {
        std::env::remove_var("WHATSAPP_PHONE_NUMBER_ID");
        std::env::remove_var("WHATSAPP_ACCESS_TOKEN");
        std::env::remove_var("WHATSAPP_APP_SECRET");
    }

    let result = WhatsAppClient::from_env();
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.to_string().contains("WHATSAPP_PHONE_NUMBER_ID"));

    // Restore env vars to their previous state.
    // SAFETY: serialize_test::serial ensures exclusive access;
    // restoring prevents leakage to other tests in the same process.
    unsafe {
        if let Some(val) = saved_phone_id {
            std::env::set_var("WHATSAPP_PHONE_NUMBER_ID", val);
        }
        if let Some(val) = saved_access_token {
            std::env::set_var("WHATSAPP_ACCESS_TOKEN", val);
        }
        if let Some(val) = saved_app_secret {
            std::env::set_var("WHATSAPP_APP_SECRET", val);
        }
    }
}

#[test]
fn new_client_has_correct_base_url() {
    let client = WhatsAppClient::new("123456", "token");
    assert!(client.messages_url().contains("123456"));
    assert!(client.messages_url().contains("v21.0"));
}

#[test]
fn webhook_verification_requires_app_secret() {
    let client = WhatsAppClient::new("123456", "token");
    let result = client.verify_webhook_signature(b"payload", "sha256=abc");
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("APP_SECRET"));
}

#[test]
fn webhook_verification_with_valid_signature() {
    let secret = "test-secret-key";
    let payload = b"{\"object\":\"whatsapp_business_account\"}";

    // Compute valid HMAC
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(payload);
    let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));

    let client = WhatsAppClient::new("123456", "token").with_app_secret(secret);
    assert!(
        client
            .verify_webhook_signature(payload, &signature)
            .unwrap()
    );
}

#[test]
fn webhook_verification_with_invalid_signature() {
    let client = WhatsAppClient::new("123456", "token").with_app_secret("secret");

    assert!(
        !client
            .verify_webhook_signature(b"payload", "sha256=deadbeef")
            .unwrap()
    );
}

// ── NOT-C: vendor fixtures for the success body ──────────────────────────
//
// `parse_response` had no coverage at all until these, which is exactly what
// its own doc comment said. Every fixture below is copied from Meta's own
// Cloud API reference for the send-message response (the URL is recorded on
// `parse_response`), so these assert against the vendor's syntax rather than
// against this crate's belief about it.

/// A template send response as Meta documents it: `messages[0]` carries both
/// `id` and `message_status`, and `message_status` is the only reason such a
/// body can be read as accepted.
#[test]
fn parse_response_reads_id_and_status_from_a_template_body() {
    let body = serde_json::json!({
        "messaging_product": "whatsapp",
        "contacts": [{"input": "+6281234567890", "wa_id": "6281234567890"}],
        "messages": [{
            "id": "wamid.HBgLMTY0NjcwNDM1OTUVAgARGBI1RjQyNUE3NEYxMzAzMzQ5MkEA",
            "message_status": "accepted"
        }]
    });

    let status = WhatsAppClient::parse_response(&body).unwrap();
    assert_eq!(
        status.message_id.as_deref(),
        Some("wamid.HBgLMTY0NjcwNDM1OTUVAgARGBI1RjQyNUE3NEYxMzAzMzQ5MkEA")
    );
    assert!(status.accepted);
    assert_eq!(status.status, "accepted");
}

/// `send_text` is served by the same `parse_response`, and Meta documents
/// `message_status` as "Only included if sending a template". A text send is
/// therefore a success body that carries an `id` and NO `message_status` —
/// which a single-field comparison against `message_status` reads as a
/// refusal even though Meta accepted the send.
#[test]
fn parse_response_accepts_a_text_send_body_with_no_message_status() {
    let body = serde_json::json!({
        "messaging_product": "whatsapp",
        "contacts": [{"input": "+6281234567890", "wa_id": "6281234567890"}],
        "messages": [{"id": "wamid.HBgLMTY0NjcwNDM1OTUVAgs="}]
    });

    let status = WhatsAppClient::parse_response(&body).unwrap();
    assert_eq!(
        status.message_id.as_deref(),
        Some("wamid.HBgLMTY0NjcwNDM1OTUVAgs=")
    );
    assert!(
        status.accepted,
        "a text send Meta accepted must not be recorded as rejected"
    );
    assert_eq!(status.status, "accepted");
}

/// The whole response body is Meta's acceptance signal — "this response only
/// indicates that the API successfully accepted your request, it does not
/// indicate successful delivery" — so a body with no message at all is the
/// one case that must stay a refusal, and that is where `message_id` has to
/// carry the decision.
#[test]
fn parse_response_rejects_a_body_with_no_message() {
    let body = serde_json::json!({
        "messaging_product": "whatsapp",
        "contacts": [],
        "messages": []
    });

    // No message id = no acceptance signal = error, so handlers log a
    // failure instead of "sent (accepted=false)".
    let err = WhatsAppClient::parse_response(&body).unwrap_err();
    assert!(matches!(err, NotificationError::Api(_)), "{err:?}");
}

#[test]
fn debug_output_redacts_credentials() {
    let client = WhatsAppClient::new("123456", "super-secret-token")
        .with_app_secret("super-secret-app-secret");
    let rendered = format!("{client:?}");
    assert!(!rendered.contains("super-secret-token"), "{rendered}");
    assert!(!rendered.contains("super-secret-app-secret"), "{rendered}");
    assert!(rendered.contains("123456"), "{rendered}");
}

#[test]
fn empty_app_secret_is_not_a_verification_key() {
    // An empty secret would verify signatures anyone can compute with
    // the empty key; it must read as "not configured", not as a key.
    let client = WhatsAppClient::new("123456", "token").with_app_secret("   ");
    let err = client
        .verify_webhook_signature(b"payload", "sha256=abc")
        .unwrap_err();
    assert!(matches!(err, NotificationError::Config(_)), "{err:?}");
}

#[test]
#[serial_test::serial]
fn from_env_blank_values_are_config_errors() {
    let saved: Vec<(&str, Option<String>)> = [
        "WHATSAPP_PHONE_NUMBER_ID",
        "WHATSAPP_ACCESS_TOKEN",
        "WHATSAPP_APP_SECRET",
    ]
    .iter()
    .map(|k| (*k, std::env::var(k).ok()))
    .collect();
    // SAFETY: serial_test::serial serializes env access in this crate.
    unsafe {
        std::env::set_var("WHATSAPP_PHONE_NUMBER_ID", "  ");
        std::env::set_var("WHATSAPP_ACCESS_TOKEN", "token");
        std::env::remove_var("WHATSAPP_APP_SECRET");
    }
    let result = WhatsAppClient::from_env();
    // SAFETY: serial_test::serial serializes env access in this crate.
    unsafe {
        for (k, v) in saved {
            match v {
                Some(val) => std::env::set_var(k, val),
                None => std::env::remove_var(k),
            }
        }
    }
    let err = result.unwrap_err();
    assert!(matches!(err, NotificationError::Config(_)), "{err:?}");
}

#[tokio::test]
async fn send_with_blank_credentials_refuses_before_network() {
    let client = WhatsAppClient::new("  ", "");
    let err = client
        .send_text("+6281234567890", "hello")
        .await
        .unwrap_err();
    assert!(matches!(err, NotificationError::Config(_)), "{err:?}");
    let client = WhatsAppClient::new("../123", "token");
    let err = client
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(matches!(err, NotificationError::Config(_)), "{err:?}");
}

#[test]
fn validate_phone_rejects_non_e164_shapes() {
    // The old check counted digits anywhere in the string, so letters,
    // spaces and punctuation rode through to the API, a leading-zero
    // "country code" passed, and length was unbounded (E.164 caps at
    // 15 digits). Every one of these reached Meta as the recipient.
    for bad in [
        "+abc1234567xyz",
        "+62 812-3456-7890",
        "+0123456789",
        "+62812345678901234567890",
        "+62.812.3456.7890",
        "++6281234567890",
        "+6281234567890 ",
    ] {
        let err = WhatsAppClient::validate_phone(bad).unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidPhoneNumber(_)),
            "{bad:?} -> {err:?}"
        );
        // The error must not echo the recipient: handlers log it.
        assert!(!err.to_string().contains("812"), "{bad:?} -> {err}");
    }
    // Boundary shapes stay valid: 7 and 15 digits.
    assert!(WhatsAppClient::validate_phone("+1234567").is_ok());
    assert!(WhatsAppClient::validate_phone("+628123456789012").is_ok());
}

// ── Local stub Meta server ───────────────────────────────────────────
// One-shot HTTP/1.1 stub on 127.0.0.1: captures the request text and
// replies with a canned status/body, so send paths are testable without
// a wiremock dev-dependency (and its Cargo.lock churn in a shared tree).

async fn stub_meta(
    status_line: &str,
    extra_headers: &str,
    body: &str,
) -> (String, tokio::sync::oneshot::Receiver<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let response = format!(
        "HTTP/1.1 {status_line}\r\ncontent-type: application/json\r\n{extra_headers}content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                match tokio::time::timeout(
                    std::time::Duration::from_millis(300),
                    sock.read(&mut chunk),
                )
                .await
                {
                    Ok(Ok(0)) | Err(_) => break,
                    Ok(Ok(n)) => {
                        buf.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&buf);
                        if let Some((head, req_body)) = text.split_once("\r\n\r\n") {
                            let want: usize = head
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .and_then(|v| v.trim().parse().ok())
                                })
                                .unwrap_or(0);
                            if req_body.len() >= want {
                                break;
                            }
                        }
                    }
                    Ok(Err(_)) => break,
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
            let _ = sock.write_all(response.as_bytes()).await;
        }
    });
    (format!("http://{addr}/v21.0"), rx)
}

fn stub_client(base_url: String) -> WhatsAppClient {
    WhatsAppClient::new("123456", "token").with_base_url_for_test(base_url)
}

const ACCEPTED_BODY: &str = r#"{"messages":[{"id":"wamid.1","message_status":"accepted"}]}"#;

#[tokio::test]
async fn invalid_template_requests_refuse_before_network() {
    // Each of these used to be sent to Meta verbatim (or silently
    // coerced: unknown param types became text, missing currency
    // fields became IDR/0) and recorded as accepted by the stub.
    let cases: Vec<(&str, Vec<TemplateParameter>, Option<&str>)> = vec![
        ("", vec![], None),
        ("Order Confirmed!", vec![], None),
        ("order_confirmed", vec![], Some("")),
        (
            "order_confirmed",
            vec![TemplateParameter {
                param_type: "image".into(),
                text: Some("https://example.com/x.png".into()),
                currency_code: None,
                amount_1000: None,
            }],
            None,
        ),
        (
            "order_confirmed",
            vec![TemplateParameter {
                param_type: "text".into(),
                text: None,
                currency_code: None,
                amount_1000: None,
            }],
            None,
        ),
        (
            "order_confirmed",
            vec![TemplateParameter::text("line one\nline two")],
            None,
        ),
        (
            "order_confirmed",
            vec![TemplateParameter {
                param_type: "currency".into(),
                text: Some("50000 IDR".into()),
                currency_code: None,
                amount_1000: None,
            }],
            None,
        ),
        (
            "order_confirmed",
            vec![TemplateParameter {
                param_type: "currency".into(),
                text: Some("50000 XXX".into()),
                currency_code: Some("XX".into()),
                amount_1000: Some(50_000_000),
            }],
            None,
        ),
    ];
    for (template, params, language) in cases {
        let (base, mut rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
        let client = stub_client(base);
        let err = client
            .send_template("+6281234567890", template, &params, language)
            .await
            .unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "{template:?} {params:?} -> {err:?}"
        );
        assert!(
            rx.try_recv().is_err(),
            "invalid request reached the network: {template:?}"
        );
    }
}

#[tokio::test]
async fn invalid_text_bodies_refuse_before_network() {
    for body in ["".to_string(), "   ".to_string(), "x".repeat(4097)] {
        let (base, mut rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
        let client = stub_client(base);
        let err = client.send_text("+6281234567890", &body).await.unwrap_err();
        assert!(
            matches!(err, NotificationError::InvalidRequest(_)),
            "body len {} -> {err:?}",
            body.len()
        );
        assert!(rx.try_recv().is_err(), "invalid body reached network");
    }
    // Boundary: exactly 4096 chars is Meta's text limit and sends.
    let (base, rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
    let client = stub_client(base);
    let status = client
        .send_text("+6281234567890", &"x".repeat(4096))
        .await
        .unwrap();
    assert!(status.accepted);
    assert!(rx.await.unwrap().contains("/123456/messages"));
}

#[tokio::test]
async fn success_without_message_id_is_an_error_not_a_quiet_rejection() {
    // A 2xx body with no message id carries no acceptance signal.
    // Returning Ok(accepted=false) let handlers log "sent" for a
    // message Meta never took.
    for body in [r#"{"messages":[]}"#, r#"{}"#, "not json"] {
        let (base, _rx) = stub_meta("200 OK", "", body).await;
        let client = stub_client(base);
        let err = client
            .send_text("+6281234567890", "hello")
            .await
            .unwrap_err();
        assert!(
            matches!(err, NotificationError::Api(_)),
            "{body} -> {err:?}"
        );
    }
}

#[tokio::test]
async fn text_rate_limit_is_rate_limited_with_retry_after() {
    let (base, _rx) = stub_meta(
        "429 Too Many Requests",
        "retry-after: 7\r\n",
        r#"{"error":{"message":"rate limited","code":130429}}"#,
    )
    .await;
    let client = stub_client(base);
    let err = client
        .send_text("+6281234567890", "hello")
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            NotificationError::RateLimited {
                retry_after_seconds: 7,
                ..
            }
        ),
        "{err:?}"
    );
}

#[tokio::test]
async fn template_not_found_only_for_the_template_error_code() {
    // Meta code 100 is generic "invalid parameter"; 132001 is the
    // template-does-not-exist code. Labelling every 100 as
    // TemplateNotFound sent operators hunting for a missing template
    // when the request itself was malformed.
    let (base, _rx) = stub_meta(
        "400 Bad Request",
        "",
        r#"{"error":{"message":"Invalid parameter","code":100}}"#,
    )
    .await;
    let err = stub_client(base)
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(matches!(err, NotificationError::Api(_)), "{err:?}");

    let (base, _rx) = stub_meta(
        "400 Bad Request",
        "",
        r#"{"error":{"message":"Template does not exist","code":132001}}"#,
    )
    .await;
    let err = stub_client(base)
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, NotificationError::TemplateNotFound(_)),
        "{err:?}"
    );
}

#[tokio::test]
async fn non_json_error_body_still_names_the_http_status() {
    let (base, _rx) = stub_meta("502 Bad Gateway", "", "<html>bad gateway</html>").await;
    let err = stub_client(base)
        .send_text("+6281234567890", "hello")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("502"), "{err}");
}

#[test]
fn webhook_signature_requires_sha256_prefix_and_exact_length() {
    // Meta sends "sha256=<64 hex>". Accepting bare hex (or any length)
    // widens the accepted grammar beyond the vendor contract for no
    // caller: nothing in the repo strips the prefix before calling.
    let secret = "test-secret-key";
    let payload = b"payload";
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(payload);
    let hex_sig = hex::encode(mac.finalize().into_bytes());
    let client = WhatsAppClient::new("123456", "token").with_app_secret(secret);
    assert!(
        !client.verify_webhook_signature(payload, &hex_sig).unwrap(),
        "bare hex without sha256= prefix must not verify"
    );
    assert!(
        !client
            .verify_webhook_signature(payload, "sha256=abcd")
            .unwrap(),
        "short signature must not verify"
    );
    assert!(
        client
            .verify_webhook_signature(payload, &format!("sha256={hex_sig}"))
            .unwrap()
    );
}

#[tokio::test]
async fn negative_currency_amount_refuses_before_network() {
    let (base, mut rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
    let client = stub_client(base);
    let err = client
        .send_template(
            "+6281234567890",
            "payment_receipt",
            &[TemplateParameter::currency("IDR", -50_000)],
            None,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidRequest(_)),
        "{err:?}"
    );
    assert!(rx.try_recv().is_err(), "negative amount reached network");
}

#[tokio::test]
async fn retry_after_http_date_is_parsed_not_defaulted() {
    // Retry-After may be an HTTP-date (RFC 9110); it used to fall
    // through to the 60s default whatever the date said.
    let (base, _rx) = stub_meta(
        "429 Too Many Requests",
        "retry-after: Wed, 01 Jan 2098 00:00:00 GMT\r\n",
        r#"{"error":{"message":"rate limited","code":130429}}"#,
    )
    .await;
    let err = stub_client(base)
        .send_text("+6281234567890", "hello")
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            NotificationError::RateLimited {
                retry_after_seconds,
                ..
            } if retry_after_seconds > 60
        ),
        "{err:?}"
    );

    // A date already past means retry now (0); the handler's backoff
    // floor keeps that from becoming an immediate hammer.
    let (base, _rx) = stub_meta(
        "429 Too Many Requests",
        "retry-after: Sat, 01 Jan 2000 00:00:00 GMT\r\n",
        r#"{"error":{"message":"rate limited","code":130429}}"#,
    )
    .await;
    let err = stub_client(base)
        .send_text("+6281234567890", "hello")
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            NotificationError::RateLimited {
                retry_after_seconds: 0,
                ..
            }
        ),
        "{err:?}"
    );
}

#[tokio::test]
async fn unbuildable_http_client_refuses_instead_of_unbounded_fallback() {
    // Builder failure used to fall back to reqwest::Client::new() —
    // no timeouts, the exact hang COR-31 bounded — with only a log
    // line. Sends must refuse as Config instead.
    let mut client = stub_client("http://127.0.0.1:1/v21.0".into());
    client.http_client = None;
    let err = client
        .send_text("+6281234567890", "hello")
        .await
        .unwrap_err();
    assert!(matches!(err, NotificationError::Config(_)), "{err:?}");
}
