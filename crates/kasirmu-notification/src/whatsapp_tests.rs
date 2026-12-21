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

    let status = WhatsAppClient::parse_response(&body);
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

    let status = WhatsAppClient::parse_response(&body);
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

    let status = WhatsAppClient::parse_response(&body);
    assert!(status.message_id.is_none());
    assert!(!status.accepted);
    assert_eq!(status.status, "rejected");
}
