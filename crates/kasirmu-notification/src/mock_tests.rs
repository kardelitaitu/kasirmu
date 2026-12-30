use super::*;

#[tokio::test]
async fn mock_sends_and_records() {
    let client = MockNotificationClient::new();
    assert_eq!(client.sent_count(), 0);

    let status = client
        .send_template(
            "+6281234567890",
            "order_confirmed",
            &[TemplateParameter::text("Coffee")],
            Some("id"),
        )
        .await
        .unwrap();

    assert!(status.accepted);
    assert!(status.message_id.is_some());
    assert_eq!(client.sent_count(), 1);

    let msgs = client.sent_messages();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].to, "+6281234567890");
    assert_eq!(msgs[0].template_name, "order_confirmed");
    assert_eq!(msgs[0].language, Some("id".into()));
}

#[tokio::test]
async fn mock_send_text_records_as_text() {
    let client = MockNotificationClient::new();
    client
        .send_text("+6281234567890", "Your order is ready!")
        .await
        .unwrap();

    let msgs = client.sent_messages();
    assert_eq!(msgs[0].template_name, "text");
    assert!(msgs[0].parameters_json.contains("order is ready"));
}

#[tokio::test]
async fn mock_should_fail_returns_error() {
    let client = MockNotificationClient::new();
    client.set_should_fail(true);
    client.set_fail_message("invalid auth token");

    let result = client
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await;

    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.to_string().contains("invalid auth token"));
    assert_eq!(client.sent_count(), 0);
}

#[tokio::test]
async fn mock_clear_removes_messages() {
    let client = MockNotificationClient::new();
    client.send_text("+6281234567801", "msg1").await.unwrap();
    client.send_text("+6281234567802", "msg2").await.unwrap();
    assert_eq!(client.sent_count(), 2);

    client.clear();
    assert_eq!(client.sent_count(), 0);
}

#[test]
fn mock_verify_webhook_mirrors_real_client() {
    // Always-true verification let webhook handler tests pass with
    // signatures production would reject. No secret configured is a
    // Config error, exactly like the real client.
    let client = MockNotificationClient::new();
    let err = client
        .verify_webhook_signature(b"payload", "sha256=abc")
        .unwrap_err();
    assert!(matches!(err, NotificationError::Config(_)), "{err:?}");

    // With a secret, verification is the real HMAC check: valid
    // signature passes, bare hex and wrong signatures do not.
    use hmac::{KeyInit, Mac};
    let secret = "test-secret-key";
    let payload = b"payload";
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(payload);
    let hex_sig = hex::encode(mac.finalize().into_bytes());
    let client = MockNotificationClient::new().with_app_secret(secret);
    assert!(
        client
            .verify_webhook_signature(payload, &format!("sha256={hex_sig}"))
            .unwrap()
    );
    assert!(!client.verify_webhook_signature(payload, &hex_sig).unwrap());
    assert!(
        !client
            .verify_webhook_signature(b"tampered", &format!("sha256={hex_sig}"))
            .unwrap()
    );
    // Blank secret is not configured, like the real client.
    let client = MockNotificationClient::new().with_app_secret("  ");
    assert!(matches!(
        client.verify_webhook_signature(payload, &format!("sha256={hex_sig}")),
        Err(NotificationError::Config(_))
    ));
}

#[tokio::test]
async fn mock_can_fail_with_rate_limit_and_template_variants() {
    // should_fail only ever simulated Api, so handler backoff and
    // template-error paths could not be exercised through the mock.
    let client = MockNotificationClient::new();
    client.set_failure(MockFailure::RateLimited {
        retry_after_seconds: 7,
    });
    let err = client
        .send_template("+6281234567890", "order_confirmed", &[], None)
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

    client.set_failure(MockFailure::TemplateNotFound);
    let err = client
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, NotificationError::TemplateNotFound(ref name) if name == "order_confirmed"),
        "{err:?}"
    );
    assert_eq!(client.sent_count(), 0);

    // Clearing failure restores success.
    client.set_should_fail(false);
    client
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await
        .unwrap();
    assert_eq!(client.sent_count(), 1);
}

#[tokio::test]
async fn mock_multiple_templates() {
    let client = MockNotificationClient::new();
    client
        .send_template(
            "+6281234567801",
            "order_confirmed",
            &[
                TemplateParameter::text("Order #1"),
                TemplateParameter::currency("IDR", 50000),
            ],
            Some("id"),
        )
        .await
        .unwrap();

    client
        .send_template(
            "+6281234567802",
            "payment_receipt",
            &[TemplateParameter::text("Receipt #42")],
            None,
        )
        .await
        .unwrap();

    let msgs = client.sent_messages();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].template_name, "order_confirmed");
    assert_eq!(msgs[1].template_name, "payment_receipt");
}

/// The panic-inventory gate (scripts/dev/scan-unwrap-panic.py, ADR #33) treats a
/// `// INVARIANT:` comment as documentation for a mocked lock unwrap. An earlier
/// reword dropped that marker word and silently reddened the gate; this pin keeps
/// the accepted marker on every CODE lock unwrap in this mock.
#[test]
fn mock_lock_unwraps_carry_the_panic_inventory_marker() {
    let src = include_str!("mock.rs");
    // Only CODE lines matter: the module header prose mentions both tokens.
    let lines: Vec<&str> = src.lines().collect();
    let marker = "// INVARIANT: lock poison is the intended failure signal in a test double.";
    let mut checked = 0usize;
    for (i, line) in lines.iter().enumerate() {
        let code = line.trim_start();
        if code.starts_with("//") || !line.contains(".lock().unwrap()") {
            continue;
        }
        checked += 1;
        let same = line.contains(marker);
        let above = i > 0 && lines[i - 1].trim() == marker;
        assert!(
            same || above,
            "lock unwrap at mock.rs:{} lacks the accepted // INVARIANT: marker (ADR #33)",
            i + 1
        );
    }
    assert!(
        checked > 0,
        "the mock should still contain lock unwraps to document"
    );
}

#[tokio::test]
async fn mock_refuses_what_the_real_client_refuses() {
    // A mock that accepts a too-short number lets handler tests pass
    // with recipients production would refuse; several did exactly that.
    let mock = MockNotificationClient::new();
    let err = mock
        .send_template("+62", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidPhoneNumber(_)),
        "{err:?}"
    );
    let err = mock.send_text("+6281234567890", "  ").await.unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidRequest(_)),
        "{err:?}"
    );
    let err = mock
        .send_template("+6281234567890", "", &[], None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidRequest(_)),
        "{err:?}"
    );
    assert_eq!(mock.sent_count(), 0);
}

#[tokio::test]
async fn mock_config_failure_surfaces_as_config_error() {
    // Config is the failure a handler must NOT retry; it has to reach
    // the caller as the Config variant with its message intact, on
    // both send paths, recording nothing.
    let client = MockNotificationClient::new();
    client.set_failure(MockFailure::Config("WHATSAPP_ACCESS_TOKEN not set".into()));
    let err = client
        .send_template("+6281234567890", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, NotificationError::Config(msg) if msg == "WHATSAPP_ACCESS_TOKEN not set"),
        "{err:?}"
    );
    let err = client
        .send_text("+6281234567890", "Your order is ready!")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, NotificationError::Config(msg) if msg == "WHATSAPP_ACCESS_TOKEN not set"),
        "{err:?}"
    );
    assert_eq!(client.sent_count(), 0);
}

#[tokio::test]
async fn mock_default_is_a_succeeding_empty_client() {
    // Default must mean the same as new(): no recorded messages and
    // no configured failure. A Default that pre-armed a failure (or
    // shared state) would break every handler test using it.
    let client = MockNotificationClient::default();
    assert_eq!(client.sent_count(), 0);
    let status = client
        .send_text("+6281234567890", "Your order is ready!")
        .await
        .unwrap();
    assert!(status.accepted);
    assert_eq!(client.sent_count(), 1);
}

#[tokio::test]
async fn mock_set_fail_message_updates_live_api_but_not_other_failures() {
    let client = MockNotificationClient::new();
    // Live update: an already-armed Api failure takes the new message.
    client.set_failure(MockFailure::Api("old message".into()));
    client.set_fail_message("new live message");
    let err = client
        .send_text("+6281234567890", "Your order is ready!")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, NotificationError::Api(msg) if msg == "new live message"),
        "{err:?}"
    );
    // A non-Api failure is NOT converted by set_fail_message, but the
    // stored message still updates for the next should_fail arming.
    client.set_failure(MockFailure::RateLimited {
        retry_after_seconds: 7,
    });
    client.set_fail_message("stored for later");
    let err = client
        .send_template("+6281234567890", "order_confirmed", &[], None)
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
    client.set_should_fail(true);
    let err = client
        .send_text("+6281234567890", "Your order is ready!")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, NotificationError::Api(msg) if msg == "stored for later"),
        "{err:?}"
    );
    assert_eq!(client.sent_count(), 0);
}

#[tokio::test]
async fn mock_validation_refuses_before_the_configured_failure() {
    // Ordering pin: local validation runs before the configured
    // failure is consulted, exactly like the real client refusing
    // before the network. If the failure won, handler tests could
    // not distinguish "bad request" from "provider down".
    let client = MockNotificationClient::new();
    client.set_failure(MockFailure::Config("must not surface".into()));
    let err = client
        .send_template("+62", "order_confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidPhoneNumber(_)),
        "{err:?}"
    );
    let err = client
        .send_template("+6281234567890", "Order Confirmed", &[], None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidRequest(_)),
        "{err:?}"
    );
    let err = client.send_text("+62", "hello").await.unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidPhoneNumber(_)),
        "{err:?}"
    );
    let err = client.send_text("+6281234567890", "  ").await.unwrap_err();
    assert!(
        matches!(err, NotificationError::InvalidRequest(_)),
        "{err:?}"
    );
    assert_eq!(client.sent_count(), 0);
}

#[test]
fn mock_debug_redacts_app_secret() {
    // The mock carries a real webhook secret in tests; a derived
    // Debug would print it into any log that formats the client,
    // exactly the leak the real client's manual Debug prevents.
    let client = MockNotificationClient::new().with_app_secret("mock-secret-value-123");
    let rendered = format!("{client:?}");
    assert!(
        !rendered.contains("mock-secret-value-123"),
        "secret leaked in Debug output: {rendered}"
    );
    assert!(rendered.contains("<redacted>"), "{rendered}");
    assert!(rendered.contains("MockNotificationClient"), "{rendered}");
}

/// Mutation pin (2026-12-29 slice): the mock's message ids were
/// only asserted `is_some()`, so an off-by-one in the recorded
/// count survived. Ids are the 1-based send sequence, matching the
/// recorded message they identify, for both send paths.
#[tokio::test]
async fn mock_message_ids_are_the_send_sequence() {
    let client = MockNotificationClient::new();

    let first = client
        .send_template(
            "+6281234567890",
            "order_confirmed",
            &[TemplateParameter::text("Coffee")],
            Some("id"),
        )
        .await
        .unwrap();
    assert_eq!(first.message_id.as_deref(), Some("mock-msg-1"));

    let second = client.send_text("+6281234567890", "hello").await.unwrap();
    assert_eq!(second.message_id.as_deref(), Some("mock-msg-2"));
    assert_eq!(client.sent_count(), 2);
}

/// Mutation pin (2026-12-30 slice): the recorded `accepted` flag
/// was never asserted for either send path, so recording
/// `accepted: false` for a send the mock accepted survived. The
/// record must agree with the returned status: a mock that records
/// a refusal it did not make lets handler tests pass against a
/// delivery history production would never produce.
#[tokio::test]
async fn mock_recorded_messages_are_marked_accepted() {
    let client = MockNotificationClient::new();

    let template_status = client
        .send_template(
            "+6281234567890",
            "order_confirmed",
            &[TemplateParameter::text("Coffee")],
            Some("id"),
        )
        .await
        .unwrap();
    let text_status = client
        .send_text("+6281234567890", "Your order is ready!")
        .await
        .unwrap();

    assert!(template_status.accepted);
    assert!(text_status.accepted);
    let msgs = client.sent_messages();
    assert_eq!(msgs.len(), 2);
    assert!(msgs[0].accepted, "template record: {msgs:?}");
    assert!(msgs[1].accepted, "text record: {msgs:?}");
}
