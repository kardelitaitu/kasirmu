/*
last audited 25-07-26 by RSA-Agent (kasirmu-notification slice A: verified)
crate: kasirmu-notification | status: SAFE | lint: CLEAN
findings: clean — mock unwraps are test-support locks only. SAFETY-hygiene fix 2026-10-04 (PAY-10 class): the 13 `// SAFETY:` comments here annotated SAFE `.lock().unwrap()` calls on a Mutex, not `unsafe` blocks — `SAFETY` is the convention for `unsafe`, so they polluted the `grep SAFETY` unsafe audit. Reworded to `// INVARIANT: lock poison is the intended failure signal in a test double.` — `INVARIANT` is an accepted marker for scripts/dev/scan-unwrap-panic.py (ADR #33), so the panic inventory stays documented while `grep SAFETY` finds only real unsafe. (The sibling kasirmu-payment reword dropped the marker word entirely and reddened that gate; repaired there too.)
next: none | perf: N/A
*/
//! Mock notification client for testing.
//!
//! Records all sent messages in memory and returns configurable responses.
//! Use this in unit and integration tests to verify notification behavior
//! without hitting the real WhatsApp API.

use async_trait::async_trait;
use std::sync::Mutex;

use crate::{
    NotificationClient, NotificationError, NotificationResult, NotificationStatus,
    TemplateParameter,
};

/// A recorded notification that was "sent" through the mock client.
#[derive(Debug, Clone, PartialEq)]
pub struct MockNotification {
    /// Recipient phone number.
    pub to: String,
    /// Template name or "text" for free-form messages.
    pub template_name: String,
    /// JSON-serialized parameters.
    pub parameters_json: String,
    /// Language code (if any).
    pub language: Option<String>,
    /// Whether the send was accepted.
    pub accepted: bool,
}

/// A failure the mock can be configured to return. `should_fail`
/// alone only ever simulated `Api`, so handler retry paths for
/// rate limiting and template errors were untestable through the mock.
#[derive(Debug, Clone, PartialEq)]
pub enum MockFailure {
    /// Generic API error with this message.
    Api(String),
    /// Rate limited, retry after this many seconds.
    RateLimited {
        /// Seconds to wait before retrying.
        retry_after_seconds: u64,
    },
    /// Template not found (carries the template name at send time).
    TemplateNotFound,
    /// Configuration error with this message.
    Config(String),
}

impl MockFailure {
    fn into_error(self, template_name: Option<&str>) -> NotificationError {
        match self {
            MockFailure::Api(msg) => NotificationError::Api(msg),
            MockFailure::RateLimited {
                retry_after_seconds,
            } => NotificationError::RateLimited {
                retry_after_seconds,
                message: "mock rate limited".into(),
            },
            MockFailure::TemplateNotFound => {
                NotificationError::TemplateNotFound(template_name.unwrap_or_default().to_string())
            }
            MockFailure::Config(msg) => NotificationError::Config(msg),
        }
    }
}

/// Mock notification client that records all sends in memory.
///
/// By default all sends succeed. Call `set_should_fail(true)` to simulate
/// API failures (or `set_failure` for a specific error variant), and
/// `sent_messages()` to inspect recorded sends. Webhook verification
/// mirrors the real client: configure `with_app_secret`, or
/// verification is a `Config` error — never an unconditional pass.

pub struct MockNotificationClient {
    /// Recorded sent messages.
    messages: Mutex<Vec<MockNotification>>,
    /// Configured failure, if any.
    failure: Mutex<Option<MockFailure>>,
    /// Custom error message when `should_fail` is true.
    fail_message: Mutex<String>,
    /// App secret for webhook verification (optional, like the real client).
    app_secret: Option<String>,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for MockNotificationClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockNotificationClient")
            .field("messages", &self.messages)
            .field("failure", &self.failure)
            .field("fail_message", &self.fail_message)
            .field("app_secret", &"<redacted>")
            .finish()
    }
}

impl MockNotificationClient {
    /// Create a new mock client with all sends succeeding by default.
    pub fn new() -> Self {
        Self {
            messages: Mutex::new(Vec::new()),
            failure: Mutex::new(None),
            fail_message: Mutex::new("mock failure".into()),
            app_secret: None,
        }
    }

    /// Set whether subsequent sends should fail with an `Api` error.
    pub fn set_should_fail(&self, fail: bool) {
        // INVARIANT: lock poison is the intended failure signal in a test double.
        let message = self.fail_message.lock().unwrap().clone();
        // INVARIANT: lock poison is the intended failure signal in a test double.
        *self.failure.lock().unwrap() = fail.then_some(MockFailure::Api(message));
    }

    /// Make subsequent sends fail with a specific error variant
    /// (rate limiting, template-not-found, config), mirroring the
    /// real client's error surface.
    pub fn set_failure(&self, failure: MockFailure) {
        // INVARIANT: lock poison is the intended failure signal in a test double.
        *self.failure.lock().unwrap() = Some(failure);
    }

    /// Set the app secret for webhook signature verification. A blank
    /// secret is "not configured", exactly like the real client.
    pub fn with_app_secret(mut self, secret: impl Into<String>) -> Self {
        let secret = secret.into();
        self.app_secret = if secret.trim().is_empty() {
            None
        } else {
            Some(secret)
        };
        self
    }

    fn configured_failure(&self, template_name: Option<&str>) -> Option<NotificationError> {
        // INVARIANT: lock poison is the intended failure signal in a test double.
        self.failure
            .lock()
            .unwrap()
            .clone()
            .map(|f| f.into_error(template_name))
    }

    /// Set the error message returned when sends fail.
    pub fn set_fail_message(&self, msg: impl Into<String>) {
        let msg = msg.into();
        // INVARIANT: lock poison is the intended failure signal in a test double.
        *self.fail_message.lock().unwrap() = msg.clone();
        // INVARIANT: lock poison is the intended failure signal in a test double.
        if let Some(MockFailure::Api(current)) = &mut *self.failure.lock().unwrap() {
            *current = msg;
        }
    }

    /// Get all recorded sent messages.
    pub fn sent_messages(&self) -> Vec<MockNotification> {
        // INVARIANT: lock poison is the intended failure signal in a test double.
        self.messages.lock().unwrap().clone()
    }

    /// Get the count of sent messages.
    pub fn sent_count(&self) -> usize {
        // INVARIANT: lock poison is the intended failure signal in a test double.
        self.messages.lock().unwrap().len()
    }

    /// Clear all recorded messages.
    pub fn clear(&self) {
        // INVARIANT: lock poison is the intended failure signal in a test double.
        self.messages.lock().unwrap().clear();
    }
}

impl Default for MockNotificationClient {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl NotificationClient for MockNotificationClient {
    async fn send_template(
        &self,
        to: &str,
        template_name: &str,
        parameters: &[TemplateParameter],
        language: Option<&str>,
    ) -> NotificationResult<NotificationStatus> {
        // Mirror the real client's local refusals: a mock that accepts
        // invalid recipients/templates lets handler tests pass with
        // shapes production would refuse before any network call.
        crate::validate_phone_number(to)?;
        crate::validate_template_request(template_name, parameters, language)?;
        if let Some(err) = self.configured_failure(Some(template_name)) {
            return Err(err);
        }

        let params_json = serde_json::to_string(parameters).unwrap_or_default();

        // INVARIANT: lock poison is the intended failure signal in a test double.
        self.messages.lock().unwrap().push(MockNotification {
            to: to.to_string(),
            template_name: template_name.to_string(),
            parameters_json: params_json,
            language: language.map(|s| s.to_string()),
            accepted: true,
        });

        Ok(NotificationStatus {
            message_id: Some(format!("mock-msg-{}", self.sent_count())),
            accepted: true,
            status: "accepted".into(),
        })
    }

    async fn send_text(&self, to: &str, body: &str) -> NotificationResult<NotificationStatus> {
        crate::validate_phone_number(to)?;
        crate::validate_text_body(body)?;
        if let Some(err) = self.configured_failure(None) {
            return Err(err);
        }

        // INVARIANT: lock poison is the intended failure signal in a test double.
        self.messages.lock().unwrap().push(MockNotification {
            to: to.to_string(),
            template_name: "text".into(),
            parameters_json: body.to_string(),
            language: None,
            accepted: true,
        });

        Ok(NotificationStatus {
            message_id: Some(format!("mock-msg-{}", self.sent_count())),
            accepted: true,
            status: "accepted".into(),
        })
    }

    fn verify_webhook_signature(
        &self,
        payload: &[u8],
        signature_header: &str,
    ) -> NotificationResult<bool> {
        crate::verify_webhook_hmac(self.app_secret.as_deref(), payload, signature_header)
    }
}

#[cfg(test)]
#[path = "mock_tests.rs"]
mod tests;
