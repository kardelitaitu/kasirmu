// P2-6: `std::env::set_var` / `remove_var` are `unsafe` as of Rust 2024.
// These calls are TEST-ONLY and serialised by `serial_test::serial`, so the
// crate-level `#![deny(unsafe_code)]` in `lib.rs` holds for every shipping
// path — the same file-scoped opt-out the repo uses at
// `kasirmu-security/src/windows.rs:13`.
#![allow(unsafe_code)]

use super::*;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const WHATSAPP_PHONE_NUMBER_ID_ENV: &str = "WHATSAPP_PHONE_NUMBER_ID";
const WHATSAPP_ACCESS_TOKEN_ENV: &str = "WHATSAPP_ACCESS_TOKEN";
const WHATSAPP_APP_SECRET_ENV: &str = "WHATSAPP_APP_SECRET";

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
    let saved_phone_id = std::env::var(WHATSAPP_PHONE_NUMBER_ID_ENV).ok();
    let saved_access_token = std::env::var(WHATSAPP_ACCESS_TOKEN_ENV).ok();
    let saved_app_secret = std::env::var(WHATSAPP_APP_SECRET_ENV).ok();

    // Clear env vars to simulate missing config
    unsafe {
        std::env::remove_var(WHATSAPP_PHONE_NUMBER_ID_ENV);
        std::env::remove_var(WHATSAPP_ACCESS_TOKEN_ENV);
        std::env::remove_var(WHATSAPP_APP_SECRET_ENV);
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
            std::env::set_var(WHATSAPP_PHONE_NUMBER_ID_ENV, val);
        }
        if let Some(val) = saved_access_token {
            std::env::set_var(WHATSAPP_ACCESS_TOKEN_ENV, val);
        }
        if let Some(val) = saved_app_secret {
            std::env::set_var(WHATSAPP_APP_SECRET_ENV, val);
        }
    }
}

#[test]
fn new_client_has_correct_base_url() {
    let client = WhatsAppClient::new("123456", "token");
    assert_eq!(
        client.messages_url(),
        "https://graph.facebook.com/v21.0/123456/messages"
    );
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
        std::env::set_var(WHATSAPP_PHONE_NUMBER_ID_ENV, "  ");
        std::env::set_var(WHATSAPP_ACCESS_TOKEN_ENV, "token");
        std::env::remove_var(WHATSAPP_APP_SECRET_ENV);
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
    match err {
        NotificationError::TemplateNotFound(name) => assert_eq!(name, "order_confirmed"),
        other => panic!("{other:?}"),
    }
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

// ── Retry-After parsing matrix ───────────────────────────────────────
// `parse_retry_after` is pure, so pin it directly with a fixed `now`
// instead of through the stub (which can only assert inequalities
// against the wall clock).

#[test]
fn parse_retry_after_delta_seconds_table() {
    for (value, expected) in [
        ("0", Some(0)),
        ("7", Some(7)),
        ("  42  ", Some(42)),
        ("86400", Some(86_400)),
        // Not delta-seconds and not an HTTP-date: caller default applies.
        ("-5", None),
        ("1.5", None),
        ("", None),
        ("   ", None),
        ("soon", None),
        // Overflow of u64 is malformed, not a wrap to a small retry.
        ("18446744073709551616", None),
    ] {
        assert_eq!(
            parse_retry_after(value, 1_000),
            expected,
            "Retry-After: {value:?}"
        );
    }
}

#[test]
fn parse_retry_after_http_date_every_month() {
    // 2001-01-01T00:00:00Z is epoch 978_307_200; each row is the 1st
    // of the month at midnight GMT. A wrong month arm (or an off-by-one
    // in the civil-date conversion) shifts the retry by whole months.
    for (month, epoch) in [
        ("Jan", 978_307_200),
        ("Feb", 980_985_600),
        ("Mar", 983_404_800),
        ("Apr", 986_083_200),
        ("May", 988_675_200),
        ("Jun", 991_353_600),
        ("Jul", 993_945_600),
        ("Aug", 996_624_000),
        ("Sep", 999_302_400),
        ("Oct", 1_001_894_400),
        ("Nov", 1_004_572_800),
        ("Dec", 1_007_164_800),
    ] {
        let value = format!("Mon, 01 {month} 2001 00:00:00 GMT");
        assert_eq!(
            parse_retry_after(&value, 0),
            Some(epoch),
            "Retry-After: {value:?}"
        );
        // Relative to a `now` one hour before the date: 3600s.
        assert_eq!(
            parse_retry_after(&value, epoch - 3600),
            Some(3600),
            "Retry-After: {value:?}"
        );
    }
}

#[test]
fn parse_retry_after_http_date_time_and_past_edges() {
    // Time-of-day fields all contribute.
    assert_eq!(
        parse_retry_after("Sat, 01 Jan 2000 01:02:03 GMT", 946_684_800),
        Some(3723)
    );
    // A leap second (60) is valid IMF-fixdate grammar.
    assert_eq!(
        parse_retry_after("Sat, 01 Jan 2000 23:59:60 GMT", 946_684_800),
        Some(86_400)
    );
    // Exactly now and already past both mean retry now, never negative.
    assert_eq!(
        parse_retry_after("Sat, 01 Jan 2000 00:00:00 GMT", 946_684_800),
        Some(0)
    );
    assert_eq!(
        parse_retry_after("Sat, 01 Jan 2000 00:00:00 GMT", 946_684_801),
        Some(0)
    );
    // Pre-epoch dates clamp to 0 rather than wrapping.
    assert_eq!(
        parse_retry_after("Wed, 31 Dec 1969 00:00:00 GMT", 0),
        Some(0)
    );
    // Leap day exists in a leap year (2096).
    assert_eq!(
        parse_retry_after("Wed, 29 Feb 2096 00:00:00 GMT", 0),
        Some(3_981_312_000)
    );
}

#[test]
fn parse_retry_after_weekday_name_is_not_cross_checked() {
    // Decision, pinned deliberately: the weekday token must be a real
    // weekday name, but it is NOT cross-checked against the date.
    // 01 Jan 2098 is a Wednesday; a server that writes "Mon," still
    // communicated an unambiguous date, and rejecting it would swap a
    // precise retry time for the 60s default over a redundant field.
    // The calendar fields are authoritative (RFC 9110 recipients parse
    // the date; the weekday is redundant information).
    assert_eq!(
        parse_retry_after("Mon, 01 Jan 2098 00:00:00 GMT", 0),
        parse_retry_after("Wed, 01 Jan 2098 00:00:00 GMT", 0),
    );
    assert_eq!(
        parse_retry_after("Wed, 01 Jan 2098 00:00:00 GMT", 0),
        Some(4_039_372_800)
    );
}

#[test]
fn parse_retry_after_rejects_impossible_calendar_dates() {
    // An impossible date is malformed, not a date in the next month:
    // "31 Feb" used to roll over to 03 Mar, silently retrying days
    // later than any date the server actually sent. Malformed means
    // None, so the caller's 60s default applies.
    for value in [
        "Mon, 31 Feb 2001 00:00:00 GMT",
        "Mon, 30 Feb 2096 00:00:00 GMT", // leap year still has no Feb 30
        "Mon, 29 Feb 2099 00:00:00 GMT", // 2099 is not a leap year
        "Mon, 31 Apr 2001 00:00:00 GMT",
        "Mon, 31 Jun 2001 00:00:00 GMT",
        "Mon, 31 Sep 2001 00:00:00 GMT",
        "Mon, 31 Nov 2001 00:00:00 GMT",
        "Mon, 00 Jan 2001 00:00:00 GMT",
        "Mon, 32 Jan 2001 00:00:00 GMT",
    ] {
        assert_eq!(parse_retry_after(value, 0), None, "Retry-After: {value:?}");
    }
    // The last real day of those months still parses.
    for value in [
        "Mon, 28 Feb 2001 00:00:00 GMT",
        "Mon, 30 Apr 2001 00:00:00 GMT",
        "Mon, 31 Jan 2001 00:00:00 GMT",
    ] {
        assert!(
            parse_retry_after(value, 0).is_some(),
            "Retry-After: {value:?}"
        );
    }
}

#[test]
fn parse_retry_after_malformed_http_dates_are_none() {
    for value in [
        "Wed 01 Jan 2098 00:00:00 GMT",        // missing comma
        "Xyz, 01 Jan 2098 00:00:00 GMT",       // not a weekday
        "wed, 01 Jan 2098 00:00:00 GMT",       // case-sensitive grammar
        "Wed, 01 Foo 2098 00:00:00 GMT",       // not a month
        "Wed, 01 jan 2098 00:00:00 GMT",       // lowercase month
        "Wed, xx Jan 2098 00:00:00 GMT",       // non-numeric day
        "Wed, 01 Jan xxxx 00:00:00 GMT",       // non-numeric year
        "Wed, 01 Jan 2098 24:00:00 GMT",       // hour out of range
        "Wed, 01 Jan 2098 00:60:00 GMT",       // minute out of range
        "Wed, 01 Jan 2098 00:00:61 GMT",       // second past leap second
        "Wed, 01 Jan 2098 00:00 GMT",          // truncated time
        "Wed, 01 Jan 2098 00:00:00:00 GMT",    // extra time field
        "Wed, 01 Jan 2098 00:00:00 UTC",       // zone must be GMT
        "Wed, 01 Jan 2098 00:00:00",           // missing zone
        "Wed, 01 Jan 2098 00:00:00 GMT extra", // trailing junk
        "Wed, 01 Jan 2098",                    // truncated date
        "01 Jan 2098 00:00:00 GMT",            // missing weekday
    ] {
        assert_eq!(parse_retry_after(value, 0), None, "Retry-After: {value:?}");
    }
}

// ── parse_response status matrix ─────────────────────────────────────

#[test]
fn parse_response_non_accepted_statuses_are_rejected_not_errors() {
    // A present message_status other than the literal "accepted" is a
    // rejection that still carries the id; comparison is exact, so
    // case variants and empty strings do not sneak through as accepted.
    for status in ["rejected", "failed", "Accepted", "ACCEPTED", ""] {
        let body = serde_json::json!({
            "messages": [{"id": "wamid.9", "message_status": status}]
        });
        let parsed = WhatsAppClient::parse_response(&body).unwrap();
        assert_eq!(parsed.message_id.as_deref(), Some("wamid.9"), "{status:?}");
        assert!(!parsed.accepted, "{status:?}");
        assert_eq!(parsed.status, "rejected", "{status:?}");
    }
    // A non-string message_status carries no verdict; like an absent
    // one (the text-send shape), the id alone is the acceptance signal.
    for status in [serde_json::json!(null), serde_json::json!(42)] {
        let body = serde_json::json!({
            "messages": [{"id": "wamid.9", "message_status": status}]
        });
        let parsed = WhatsAppClient::parse_response(&body).unwrap();
        assert!(parsed.accepted, "{status}");
        assert_eq!(parsed.status, "accepted", "{status}");
    }
}

#[test]
fn parse_response_unusable_message_ids_are_errors() {
    for body in [
        serde_json::json!({"messages": [{"id": "", "message_status": "accepted"}]}),
        serde_json::json!({"messages": [{"id": 42, "message_status": "accepted"}]}),
        serde_json::json!({"messages": [{"message_status": "accepted"}]}),
        serde_json::json!({"messages": [null]}),
        serde_json::json!({"messages": "wamid.1"}),
        serde_json::json!({"messages": null}),
        serde_json::json!(null),
    ] {
        let err = WhatsAppClient::parse_response(&body).unwrap_err();
        assert!(
            matches!(err, NotificationError::Api(_)),
            "{body} -> {err:?}"
        );
    }
}

// ── handle_send_response via the stub: 429 defaults, error combos ────

#[tokio::test]
async fn rate_limit_defaults_when_header_or_message_missing() {
    // (extra headers, body, expected retry seconds, expected message)
    let cases: [(&str, &str, u64, &str); 6] = [
        // No header, no error object: both defaults.
        ("", "{}", 60, "rate limited"),
        // Malformed header falls back to 60, message still surfaces.
        (
            "retry-after: soon\r\n",
            r#"{"error":{"message":"slow down","code":130429}}"#,
            60,
            "slow down",
        ),
        // Impossible HTTP-date is malformed, so the default applies.
        (
            "retry-after: Mon, 31 Feb 2098 00:00:00 GMT\r\n",
            r#"{"error":{"message":"slow down"}}"#,
            60,
            "slow down",
        ),
        // Header honoured, missing message defaults.
        ("retry-after: 3\r\n", "{}", 3, "rate limited"),
        // Non-JSON body: defaults, still RateLimited (not Api).
        ("", "<html>too many</html>", 60, "rate limited"),
        // Whitespace-only message is no message, same as empty.
        (
            "retry-after: 3\r\n",
            r#"{"error":{"message":"   "}}"#,
            3,
            "rate limited",
        ),
    ];
    for (headers, body, retry, message) in cases {
        let (base, _rx) = stub_meta("429 Too Many Requests", headers, body).await;
        let err = stub_client(base)
            .send_text("+6281234567890", "hello")
            .await
            .unwrap_err();
        match err {
            NotificationError::RateLimited {
                retry_after_seconds,
                message: got,
            } => {
                assert_eq!(retry_after_seconds, retry, "{headers:?} {body}");
                assert_eq!(got, message, "{headers:?} {body}");
            }
            other => panic!("{headers:?} {body} -> {other:?}"),
        }
    }
}

#[tokio::test]
async fn rate_limit_wins_over_template_error_code() {
    // 429 is checked before the template-code arm: a throttled template
    // send must back off, not report a missing template.
    let (base, _rx) = stub_meta(
        "429 Too Many Requests",
        "retry-after: 9\r\n",
        r#"{"error":{"message":"Template does not exist","code":132001}}"#,
    )
    .await;
    let err = stub_client(base)
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            NotificationError::RateLimited {
                retry_after_seconds: 9,
                ..
            }
        ),
        "{err:?}"
    );
}

#[tokio::test]
async fn template_error_code_on_a_text_send_is_a_plain_api_error() {
    // 132001 only means TemplateNotFound when a template was sent; on
    // the text path there is no template name to report.
    let (base, _rx) = stub_meta(
        "400 Bad Request",
        "",
        r#"{"error":{"message":"Template does not exist","code":132001}}"#,
    )
    .await;
    let err = stub_client(base)
        .send_text("+6281234567890", "hello")
        .await
        .unwrap_err();
    match &err {
        NotificationError::Api(msg) => {
            assert!(msg.contains("132001"), "{msg}");
            assert!(msg.contains("400"), "{msg}");
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn api_error_message_code_combinations() {
    // (body, substrings the Api message must carry)
    let cases: [(&str, &[&str]); 6] = [
        (
            r#"{"error":{"message":"Invalid parameter","code":100}}"#,
            &["Invalid parameter", "code 100", "400"],
        ),
        (
            r#"{"error":{"message":"Invalid parameter"}}"#,
            &["Invalid parameter", "400"],
        ),
        // Code without a message: the code is the only diagnostic the
        // operator gets, so it must not be dropped.
        (r#"{"error":{"code":131047}}"#, &["code 131047", "400"]),
        // Empty message is no message; same code-preserving shape.
        (
            r#"{"error":{"message":"","code":131047}}"#,
            &["code 131047", "400"],
        ),
        // Neither field: generic message, still names the HTTP status.
        (r#"{"error":{}}"#, &["WhatsApp API error", "400"]),
        // A stringly-typed code is not a code; message still surfaces.
        (
            r#"{"error":{"message":"Invalid parameter","code":"100"}}"#,
            &["Invalid parameter", "400"],
        ),
    ];
    for (body, needles) in cases {
        let (base, _rx) = stub_meta("400 Bad Request", "", body).await;
        let err = stub_client(base)
            .send_text("+6281234567890", "hello")
            .await
            .unwrap_err();
        match &err {
            NotificationError::Api(msg) => {
                for needle in needles {
                    assert!(msg.contains(needle), "{body} -> {msg:?} lacks {needle:?}");
                }
            }
            other => panic!("{body} -> {other:?}"),
        }
    }
}

// ── Network failure and config refusal ───────────────────────────────

#[tokio::test]
async fn closed_port_is_a_network_error_for_both_send_paths() {
    // Bind then drop: nothing listens on this port, so the connect is
    // refused. That must surface as Network (retryable by callers),
    // never as Api/Config, and must not hang.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let client = stub_client(format!("http://{addr}/v21.0"));
    let err = client
        .send_text("+6281234567890", "hello")
        .await
        .unwrap_err();
    assert!(matches!(err, NotificationError::Network(_)), "{err:?}");
    let err = client
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(matches!(err, NotificationError::Network(_)), "{err:?}");
}

#[tokio::test]
async fn validate_config_refuses_bad_routing_before_network() {
    for (phone_id, token) in [
        ("", "token"),
        ("   ", "token"),
        ("123a456", "token"), // non-numeric id would mangle the URL path
        ("123 456", "token"),
        ("+123456", "token"),
        ("\u{661}\u{662}\u{663}\u{664}\u{665}\u{666}", "token"), // Arabic-Indic digits
        ("123456", ""),                                          // blank token with a good id
        ("123456", "   "),
    ] {
        let client =
            WhatsAppClient::new(phone_id, token).with_base_url_for_test("http://127.0.0.1:1/v21.0");
        let err = client
            .send_text("+6281234567890", "hello")
            .await
            .unwrap_err();
        assert!(
            matches!(err, NotificationError::Config(_)),
            "{phone_id:?}/{token:?} -> {err:?}"
        );
    }
}

// ── from_env success path ────────────────────────────────────────────

#[test]
#[serial_test::serial]
fn from_env_success_trims_values_and_wires_secret() {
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
        std::env::set_var(WHATSAPP_PHONE_NUMBER_ID_ENV, " 123456 ");
        std::env::set_var(WHATSAPP_ACCESS_TOKEN_ENV, " env-token ");
        std::env::set_var(WHATSAPP_APP_SECRET_ENV, " env-secret ");
    }
    let client = WhatsAppClient::from_env();
    // SAFETY: serial_test::serial serializes env access in this crate.
    unsafe {
        for (k, v) in saved {
            match v {
                Some(val) => std::env::set_var(k, val),
                None => std::env::remove_var(k),
            }
        }
    }
    let client = client.unwrap();
    // Values are trimmed before they reach the URL or the auth header.
    assert_eq!(client.phone_number_id, "123456");
    assert_eq!(client.access_token, "env-token");
    assert_eq!(client.app_secret.as_deref(), Some("env-secret"));
    assert_eq!(
        client.messages_url(),
        "https://graph.facebook.com/v21.0/123456/messages"
    );
    // The trimmed secret is the live verification key.
    let payload = b"payload";
    let mut mac = HmacSha256::new_from_slice(b"env-secret").unwrap();
    mac.update(payload);
    let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
    assert!(
        client
            .verify_webhook_signature(payload, &signature)
            .unwrap()
    );
}

#[test]
#[serial_test::serial]
fn from_env_missing_token_and_blank_secret() {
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
        std::env::set_var(WHATSAPP_PHONE_NUMBER_ID_ENV, "123456");
        std::env::remove_var(WHATSAPP_ACCESS_TOKEN_ENV);
        std::env::remove_var(WHATSAPP_APP_SECRET_ENV);
    }
    let missing_token = WhatsAppClient::from_env();
    // SAFETY: serial_test::serial serializes env access in this crate.
    unsafe {
        std::env::set_var(WHATSAPP_ACCESS_TOKEN_ENV, "token");
        std::env::set_var(WHATSAPP_APP_SECRET_ENV, "   ");
    }
    let blank_secret = WhatsAppClient::from_env();
    // SAFETY: serial_test::serial serializes env access in this crate.
    unsafe {
        for (k, v) in saved {
            match v {
                Some(val) => std::env::set_var(k, val),
                None => std::env::remove_var(k),
            }
        }
    }
    let err = missing_token.unwrap_err();
    assert!(matches!(err, NotificationError::Config(_)), "{err:?}");
    assert!(err.to_string().contains("WHATSAPP_ACCESS_TOKEN"), "{err}");
    // A blank optional secret reads as "not configured", never as a key.
    let client = blank_secret.unwrap();
    assert_eq!(client.app_secret, None);
}

// ── Wire shape: what actually reaches Meta ───────────────────────────

/// Split a captured stub request into (head, parsed JSON body).
fn captured_json(request: &str) -> (String, serde_json::Value) {
    let (head, body) = request
        .split_once("\r\n\r\n")
        .expect("captured request has a head/body split");
    (
        head.to_string(),
        serde_json::from_str(body).expect("captured body is JSON"),
    )
}

#[tokio::test]
async fn template_wire_shape_empty_params_default_language_and_auth() {
    let (base, rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
    let status = stub_client(base)
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await
        .unwrap();
    assert!(status.accepted);
    let request = rx.await.unwrap();
    let (head, body) = captured_json(&request);
    assert!(head.starts_with("POST /v21.0/123456/messages "), "{head}");
    let head_lower = head.to_ascii_lowercase();
    assert!(head_lower.contains("authorization: bearer token"), "{head}");
    assert!(
        head_lower.contains("content-type: application/json"),
        "{head}"
    );
    assert_eq!(
        body,
        serde_json::json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": "+6281234567890",
            "type": "template",
            "template": {
                "name": "order_confirmed",
                // No language given: the crate default is Indonesian.
                "language": {"code": "id"},
                "components": [{"type": "body", "parameters": []}]
            }
        })
    );
}

#[tokio::test]
async fn template_wire_shape_text_and_currency_params_and_language() {
    let (base, rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
    let params = [
        TemplateParameter::text("Order #42"),
        TemplateParameter {
            param_type: "currency".into(),
            text: Some("Rp50.000".into()),
            currency_code: Some("IDR".into()),
            amount_1000: Some(50_000_000),
        },
        TemplateParameter {
            param_type: "currency".into(),
            text: Some("$12.34".into()),
            currency_code: Some("USD".into()),
            amount_1000: Some(12_340),
        },
    ];
    let status = stub_client(base)
        .send_template("+6281234567890", "payment_receipt", &params, Some("en_US"))
        .await
        .unwrap();
    assert!(status.accepted);
    let request = rx.await.unwrap();
    let (head, body) = captured_json(&request);
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer token"),
        "{head}"
    );
    // The real code/amount_1000/fallback reach the wire per parameter,
    // in order (the N-1 stub sent IDR/0 for every currency).
    assert_eq!(
        body["template"],
        serde_json::json!({
            "name": "payment_receipt",
            "language": {"code": "en_US"},
            "components": [{
                "type": "body",
                "parameters": [
                    {"type": "text", "text": "Order #42"},
                    {"type": "currency", "currency": {
                        "fallback_value": "Rp50.000",
                        "code": "IDR",
                        "amount_1000": 50_000_000
                    }},
                    {"type": "currency", "currency": {
                        "fallback_value": "$12.34",
                        "code": "USD",
                        "amount_1000": 12_340
                    }}
                ]
            }]
        })
    );
    assert_eq!(body["to"], "+6281234567890");
    assert_eq!(body["type"], "template");
}

#[tokio::test]
async fn text_wire_shape_and_auth_header() {
    let (base, rx) = stub_meta("200 OK", "", r#"{"messages":[{"id":"wamid.text"}]}"#).await;
    let status = stub_client(base)
        .send_text("+6281234567890", "hello there")
        .await
        .unwrap();
    // Text-send success shape (no message_status) is accepted end to end.
    assert!(status.accepted);
    assert_eq!(status.message_id.as_deref(), Some("wamid.text"));
    let request = rx.await.unwrap();
    let (head, body) = captured_json(&request);
    assert!(head.starts_with("POST /v21.0/123456/messages "), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer token"),
        "{head}"
    );
    assert_eq!(
        body,
        serde_json::json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": "+6281234567890",
            "type": "text",
            "text": {"preview_url": false, "body": "hello there"}
        })
    );
}

#[test]
fn debug_without_app_secret_and_custom_http_client() {
    let client = WhatsAppClient::new("123456", "token").with_http_client(reqwest::Client::new());
    let rendered = format!("{client:?}");
    assert!(rendered.contains("app_secret: None"), "{rendered}");
    assert!(
        rendered.contains("https://graph.facebook.com/v21.0"),
        "{rendered}"
    );
    assert!(rendered.contains(".."), "{rendered}");
    assert!(!rendered.contains("\"token\""), "{rendered}");
    // with_app_secret keeps a non-blank secret verbatim (only from_env
    // trims); a padded secret is a different key, pinned so a future
    // trim does not silently change verification behaviour.
    let client = WhatsAppClient::new("123456", "token").with_app_secret(" padded ");
    assert_eq!(client.app_secret.as_deref(), Some(" padded "));
}

#[test]
fn whatsapp_client_builder_is_hardened() {
    // Behavioural proxy proof would need mutating process env, which
    // races parallel tests; reqwest exposes neither proxy nor
    // redirect config at runtime. Pin the builder shape on source;
    // the redirect behaviour itself is proven live below.
    let src = include_str!("whatsapp.rs");
    assert!(
        src.contains(".no_proxy()"),
        "the WhatsApp client must not honour env/system proxies with the access token"
    );
    assert!(
        src.contains(".redirect(reqwest::redirect::Policy::none())"),
        "the WhatsApp client must not follow redirects with the access token and body"
    );
    assert_eq!(
        src.matches("reqwest::Client::builder()").count(),
        1,
        "whatsapp.rs must build clients only through the hardened http_client()"
    );
    assert!(
        src.contains(".connect_timeout(std::time::Duration::from_secs(10))"),
        "the WhatsApp client must bound connect time (COR-31)"
    );
    assert!(
        src.contains(".timeout(std::time::Duration::from_secs(30))"),
        "the WhatsApp client must bound total send time (COR-31)"
    );
    assert!(
        !src.contains("reqwest::Client::new()"),
        "no plain Client::new() fallback may return to the WhatsApp path"
    );
}

#[tokio::test]
async fn whatsapp_send_does_not_follow_redirect_to_second_origin() {
    // A 307 from the configured origin must not re-aim the send —
    // bearer access token and message body included — at a second
    // origin. The second stub would answer an accepted body, so a
    // followed redirect would read as success.
    let (second_base, mut second_rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
    let location = format!("location: {second_base}/123456/messages\r\n");
    let (first_base, first_rx) = stub_meta("307 Temporary Redirect", &location, "{}").await;
    let err = stub_client(first_base)
        .send_text("+6281234567890", "hello-redirect-marker")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("307"),
        "a redirect answer is an API error, not an accepted send: {err}"
    );
    let first = first_rx.await.unwrap().to_ascii_lowercase();
    assert!(
        first.contains("authorization: bearer token"),
        "the send must carry the token to the configured origin: {first}"
    );
    assert!(
        first.contains("hello-redirect-marker"),
        "the send must carry its body to the configured origin: {first}"
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(300), &mut second_rx)
            .await
            .is_err(),
        "the second origin must receive neither token nor body"
    );
}

// ── Mutation-audit pins (2026-12-30) ─────────────────────────────────
// Each test below kills a manual mutant of whatsapp.rs that the suite
// previously let survive; see the run report for the full table.

#[test]
fn parse_retry_after_century_leap_rule() {
    // Gregorian century rule: 2100 is divisible by 4 and 100 but not
    // 400, so it has no Feb 29 (malformed -> caller default); 2000
    // and 2400 are divisible by 400, so Feb 29 exists.
    assert_eq!(parse_retry_after("Mon, 29 Feb 2100 00:00:00 GMT", 0), None);
    assert_eq!(
        parse_retry_after("Tue, 29 Feb 2000 00:00:00 GMT", 0),
        Some(951_782_400)
    );
    assert_eq!(
        parse_retry_after("Tue, 29 Feb 2400 00:00:00 GMT", 0),
        Some(13_574_563_200)
    );
}

#[test]
fn parse_retry_after_every_weekday_name_parses() {
    // All seven weekday tokens are accepted (and, per the pinned
    // decision above, not cross-checked against the date).
    for weekday in ["Mon,", "Tue,", "Wed,", "Thu,", "Fri,", "Sat,", "Sun,"] {
        let value = format!("{weekday} 01 Jan 2098 00:00:00 GMT");
        assert_eq!(
            parse_retry_after(&value, 0),
            Some(4_039_372_800),
            "Retry-After: {value:?}"
        );
    }
}

#[tokio::test]
async fn invalid_phone_refuses_before_network_on_both_send_paths() {
    // validate_phone is wired into send_text and send_template, not
    // just callable directly: a non-E.164 recipient must never reach
    // Meta on either path.
    let (base, mut rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
    let err = stub_client(base)
        .send_text("081234567890", "hello")
        .await
        .unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidPhoneNumber(_)),
        "{err:?}"
    );
    assert!(rx.try_recv().is_err(), "invalid phone reached the network");

    let (base, mut rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
    let err = stub_client(base)
        .send_template("081234567890", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidPhoneNumber(_)),
        "{err:?}"
    );
    assert!(rx.try_recv().is_err(), "invalid phone reached the network");
}

#[tokio::test]
async fn created_201_success_body_is_accepted() {
    // Acceptance is any 2xx carrying a message id, not literally 200.
    let (base, _rx) = stub_meta("201 Created", "", ACCEPTED_BODY).await;
    let status = stub_client(base)
        .send_text("+6281234567890", "hello")
        .await
        .unwrap();
    assert!(status.accepted);
    assert_eq!(status.message_id.as_deref(), Some("wamid.1"));
    assert_eq!(status.status, "accepted");
}

#[tokio::test]
async fn custom_http_client_is_actually_used_for_sends() {
    // with_http_client must install the given client; a send through
    // it succeeds instead of refusing as unbuildable.
    let (base, rx) = stub_meta("200 OK", "", ACCEPTED_BODY).await;
    let client = stub_client(base).with_http_client(reqwest::Client::new());
    let status = client.send_text("+6281234567890", "hello").await.unwrap();
    assert!(status.accepted);
    assert!(rx.await.unwrap().contains("/123456/messages"));
}

#[test]
fn parse_retry_after_year_must_be_four_digits_not_overflow() {
    // IMF-fixdate year is exactly 4DIGIT. The unbounded i64 parse
    // accepted 5+-digit years (retry suppressed for millennia before
    // the handler clamp) and extreme years overflowed the civil-date
    // conversion: a panic under the release profile
    // (overflow-checks = true), a wrapped epoch in dev. A non-4-digit
    // year is malformed, so the caller default applies.
    for value in [
        "Wed, 01 Jan 10000 00:00:00 GMT",
        "Wed, 01 Jan 999 00:00:00 GMT",
        "Wed, 01 Jan +2098 00:00:00 GMT",
        "Wed, 01 Jan +209 00:00:00 GMT",
        "Wed, 01 Jan -209 00:00:00 GMT",
        "Wed, 01 Jan -2098 00:00:00 GMT",
        "Wed, 01 Jan 9223372036854775807 00:00:00 GMT",
        "Wed, 01 Jan -9223372036854775808 00:00:00 GMT",
    ] {
        assert_eq!(parse_retry_after(value, 0), None, "Retry-After: {value:?}");
    }
    // The largest representable IMF-fixdate still parses exactly.
    assert_eq!(
        parse_retry_after("Fri, 31 Dec 9999 23:59:59 GMT", 0),
        Some(253_402_300_799)
    );
}

#[test]
fn parse_response_whitespace_message_id_is_no_id() {
    // A whitespace-only id carries no acceptance signal, exactly like
    // the empty id already refused: accepting it disarms the dedupe
    // claim for a message Meta never identified.
    for id in [" ", "  \t "] {
        let body = serde_json::json!({
            "messages": [{"id": id, "message_status": "accepted"}]
        });
        let err = WhatsAppClient::parse_response(&body).unwrap_err();
        assert!(
            matches!(err, NotificationError::Api(_)),
            "{id:?} -> {err:?}"
        );
    }
}

#[tokio::test]
async fn oversized_response_bodies_are_capped_not_buffered_whole() {
    // The send response is a tiny JSON document (an id, or an error
    // code/message). Reading it with `response.json()` buffered
    // however many bytes the endpoint chose to send before any
    // classification: a multi-megabyte error body was held whole in
    // memory and then formatted whole into the Api error the
    // handlers log. Bodies past the 64 KiB cap must stop being read
    // at the cap, while status classification (429 retry above all)
    // survives losing the body.
    let huge_message = "x".repeat(200_000);
    let error_body = format!(r#"{{"error":{{"message":"{huge_message}","code":100}}}}"#);

    let (base, _rx) = stub_meta("400 Bad Request", "", &error_body).await;
    let err = stub_client(base)
        .send_text("+6281234567890", "hello")
        .await
        .unwrap_err();
    assert!(matches!(err, NotificationError::Api(_)));
    assert!(
        err.to_string().len() < 70_000,
        "error diagnostic must stay bounded, got {} bytes",
        err.to_string().len()
    );

    // A rate-limit answer keeps its retry classification even when
    // its body is past the cap: the status and Retry-After header
    // decide, never the body.
    let (base, _rx) = stub_meta("429 Too Many Requests", "retry-after: 7\r\n", &error_body).await;
    let err = stub_client(base)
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
        "oversized 429 body must still classify as rate limited"
    );

    // Success arm: a body at exactly the cap still parses and is
    // accepted; one byte past it is refused as an Api error rather
    // than buffered and trusted.
    for (target_len, accepted) in [(64 * 1024, true), (64 * 1024 + 1, false)] {
        let prefix = r#"{"messages":[{"id":"wamid.1"}],"pad":""#;
        let suffix = r#""}"#;
        let body = format!(
            "{prefix}{}{suffix}",
            "p".repeat(target_len - prefix.len() - suffix.len())
        );
        assert_eq!(body.len(), target_len);
        let (base, _rx) = stub_meta("200 OK", "", &body).await;
        let result = stub_client(base).send_text("+6281234567890", "hello").await;
        if accepted {
            let status = result.expect("body at the cap must be accepted");
            assert!(status.accepted);
            assert_eq!(status.message_id.as_deref(), Some("wamid.1"));
        } else {
            let err = result.unwrap_err();
            assert!(
                matches!(err, NotificationError::Api(_)),
                "body past the cap must be refused"
            );
        }
    }
}
