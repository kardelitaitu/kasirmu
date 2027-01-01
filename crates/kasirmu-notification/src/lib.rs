/*
findings: 0 production unsafe blocks — the only unsafe is test-only std::env::set_var/remove_var in whatsapp_tests.rs (serial_test-gated, SAFETY documented). Production lock().unwrap() confined to mock.rs (documented test-double pattern). Verified webhook HMAC verification (whatsapp.rs:328) and mock driver. No defects found.
next: none | perf: N/A
*/
//! WhatsApp Cloud API notification client for kasir.mu.
//!
//! Provides a notification abstraction with a mock driver for testing
//! and a real WhatsApp Cloud API client for production use.
//!
//! # Wiring status (NOT-D)
//!
//! The whole surface is currently INERT. The event-bus handlers are wired by
//! `platform/startup` behind the `whatsapp-notifications` feature, that
//! crate's `default = []`, and neither `apps/desktop-tauri` nor
//! `apps/mobile-tauri` enables it — so no shipped binary sends a notification.
//! Every handler is also opt-in per configured phone number (see the wiring):
//! an unset recipient skips its handler rather than messaging a placeholder.
//!
//! # Quick start
//!
//! ```ignore
//! use kasirmu_notification::{NotificationClient, WhatsAppClient, MockNotificationClient};
//!
//! // Production
//! let client = WhatsAppClient::new("PHONE_NUMBER_ID", "ACCESS_TOKEN");
//! client.send_template("+1234567890", "order_confirmed", &json!({...})).await?;
//!
//! // Testing
//! let mock = MockNotificationClient::new();
//! mock.send_template("+1234567890", "order_confirmed", &json!({...})).await?;
//! assert_eq!(mock.sent_count(), 1);
//! ```

// P2-6: zero production `unsafe`. The only occurrences are
// `std::env::set_var`/`remove_var` in `whatsapp_tests.rs`, which are unsafe
// since Rust 2024 and are TEST-ONLY; that file carries its own
// `#![allow(unsafe_code)]`, the file-scoped precedent at
// `kasirmu-security/src/windows.rs:13`.
#![deny(unsafe_code)]
// `async_trait` generates Box<dyn Future> decorated with #[must_use] on methods
// whose signatures already return Result, triggering Clippy's double_must_use lint.
#![allow(clippy::double_must_use)]

pub mod email_scheduler;
pub mod handlers;
pub mod mock;
pub mod whatsapp;

use async_trait::async_trait;
use serde::Serialize;
use std::fmt::Debug;

/// Error type for notification operations.
#[derive(Debug, thiserror::Error)]
pub enum NotificationError {
    /// The WhatsApp API returned an error response.
    #[error("whatsapp API error: {0}")]
    Api(String),
    /// Network-level failure (connection refused, timeout, DNS).
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    /// Invalid phone number format.
    #[error("invalid phone number: {0}")]
    InvalidPhoneNumber(String),
    /// Template name not found in the WhatsApp Business account.
    #[error("template not found: {0}")]
    TemplateNotFound(String),
    /// Rate limited by the WhatsApp API.
    #[error("rate limited (retry after {retry_after_seconds}s): {message}")]
    RateLimited {
        /// Seconds to wait before retrying.
        retry_after_seconds: u64,
        /// Human-readable message.
        message: String,
    },
    /// Configuration error (missing env vars, invalid credentials).
    #[error("configuration error: {0}")]
    Config(String),
    /// The request itself is invalid (bad template name, unsupported or
    /// incomplete parameter, empty/overlong text body) and was refused
    /// locally before any network call.
    #[error("invalid request: {0}")]
    InvalidRequest(String),
}

/// Result type alias for notification operations.
pub type NotificationResult<T> = Result<T, NotificationError>;

/// Parameters for a WhatsApp template message.
///
/// Each parameter replaces a `{{N}}` placeholder in the template body,
/// header, or buttons. The type field determines how WhatsApp renders
/// the parameter.
#[derive(Debug, Clone, Serialize)]
pub struct TemplateParameter {
    /// The parameter type: "text" or "currency" (the only types the
    /// client implements; anything else is refused at send time rather
    /// than silently coerced to text).
    #[serde(rename = "type")]
    pub param_type: String,
    /// The parameter value (for "text" type) or sub-object (for media types).
    pub text: Option<String>,
    /// ISO-4217 currency code for "currency" parameters (e.g. "IDR").
    /// `None` for other parameter types.
    pub currency_code: Option<String>,
    /// Amount in 1/1000 units for "currency" parameters, per the WhatsApp
    /// Cloud API (`amount_1000`). `None` for other parameter types.
    pub amount_1000: Option<i64>,
}

impl TemplateParameter {
    /// Create a text parameter.
    pub fn text(value: impl Into<String>) -> Self {
        Self {
            param_type: "text".into(),
            text: Some(value.into()),
            currency_code: None,
            amount_1000: None,
        }
    }

    /// Create a currency parameter.
    ///
    /// `code` is the ISO-4217 code (e.g. "IDR"); `amount` is in minor
    /// units and is converted to the API's 1/1000 scale (`amount_1000`),
    /// so `currency("IDR", 50_000)` renders a Rp50.000 currency bubble.
    /// `amount_1000` counts MAJOR units x 1000, so the multiplier from
    /// minor units is 10^(3-exponent): IDR (exponent 0) x1000, USD (2)
    /// x10, KWD (3) x1. Multiplying every currency by 1000 rendered a
    /// $500.00 sale as $50,000 in the widget. Overflow yields `None`
    /// (the send path refuses) rather than a saturated misstatement.
    /// `fallback_value` keeps a plain-text rendering for clients that do
    /// not support the currency widget — divided by the currency's
    /// ISO-4217 minor-unit exponent, because `50_000` USD minor is
    /// $500.00, not "50000 USD". An unparseable code falls back to USD's
    /// exponent, the same trade `format_amount` makes for the report
    /// email in kasirmu-core (`export/email_report.rs`).
    pub fn currency(code: &str, amount: i64) -> Self {
        // The parser normalises case ("idr" IS IDR), so a parseable
        // code is stored in its canonical spelling: storing it
        // verbatim made the constructor's own output fail the send
        // path's uppercase ISO-4217 check. An unparseable code is
        // retained verbatim (never silently relabelled USD) and the
        // send path refuses it.
        let (cur, label) = match code.parse::<kasirmu_core::Currency>() {
            Ok(currency) => (currency, currency.to_string()),
            Err(_) => (kasirmu_core::Currency(*b"USD"), code.to_owned()),
        };
        let factor: i64 = match cur.minor_unit_exponent() {
            0 => 1000,
            1 => 100,
            2 => 10,
            _ => 1,
        };
        Self {
            param_type: "currency".into(),
            text: Some(format!(
                "{} {}",
                kasirmu_core::format_minor(amount, cur),
                label
            )),
            currency_code: Some(label),
            amount_1000: amount.checked_mul(factor),
        }
    }
}

/// Notification delivery status returned after sending.
#[derive(Debug, Clone, Serialize)]
pub struct NotificationStatus {
    /// WhatsApp message ID (wa_id) if successfully queued.
    pub message_id: Option<String>,
    /// Whether the message was accepted by the WhatsApp API.
    pub accepted: bool,
    /// Human-readable status description.
    pub status: String,
}

/// Validate a recipient as strict E.164: `+`, a non-zero country-code
/// digit, then digits only, 7..=15 digits total. The previous check
/// counted digits anywhere in the string, so `+abc1234567xyz`, spaced/
/// punctuated numbers, leading-zero "country codes" and unbounded
/// lengths all reached the API as the recipient. The error never echoes
/// the number — handlers log errors, and a phone number is PII.
pub(crate) fn validate_phone_number(to: &str) -> NotificationResult<()> {
    let Some(digits) = to.strip_prefix('+') else {
        return Err(NotificationError::InvalidPhoneNumber(
            "phone number must be in international format (e.g., +6281234567890)".into(),
        ));
    };
    if digits.len() < 7 {
        return Err(NotificationError::InvalidPhoneNumber(
            "phone number has too few digits".into(),
        ));
    }
    if digits.len() > 15 || !digits.chars().all(|c| c.is_ascii_digit()) || digits.starts_with('0') {
        return Err(NotificationError::InvalidPhoneNumber(
            "phone number must be E.164 (+, non-zero country code, digits only, max 15 digits)"
                .into(),
        ));
    }
    Ok(())
}

/// Validate one template parameter by its declared type.
fn validate_template_parameter(param: &TemplateParameter) -> NotificationResult<()> {
    let invalid = |msg: &str| NotificationError::InvalidRequest(msg.to_string());
    match param.param_type.as_str() {
        "text" => {
            let text = param
                .text
                .as_deref()
                .ok_or_else(|| invalid("text parameter has no text"))?;
            // Meta refuses newlines/tabs in template parameters; a
            // carriage return is the other half of a CRLF line
            // ending and the remaining controls render as nothing
            // just the same, so refuse the whole control class.
            if text.trim().is_empty() || text.chars().any(char::is_control) {
                return Err(invalid(
                    "text parameter must be non-empty without control characters",
                ));
            }
        }
        "currency" => {
            let code = param
                .currency_code
                .as_deref()
                .ok_or_else(|| invalid("currency parameter has no code"))?;
            if code.len() != 3
                || !code.chars().all(|c| c.is_ascii_uppercase())
                || code.parse::<kasirmu_core::Currency>().is_err()
            {
                return Err(invalid("currency parameter code is not ISO-4217"));
            }
            match param.amount_1000 {
                None => {
                    return Err(invalid(
                        "currency parameter has no amount (overflow or unset)",
                    ));
                }
                Some(amount) if amount < 0 => {
                    return Err(invalid("currency parameter amount must not be negative"));
                }
                Some(_) => {}
            }
            // The fallback renders as parameter text on clients
            // without the currency widget, so it carries the same
            // rule as a text parameter: a newline/tab/control
            // character in it loses the message at Meta exactly
            // like one in a text parameter.
            if param
                .text
                .as_deref()
                .is_none_or(|t| t.trim().is_empty() || t.chars().any(char::is_control))
            {
                return Err(invalid(
                    "currency parameter fallback must be non-empty without control characters",
                ));
            }
        }
        other => {
            return Err(NotificationError::InvalidRequest(format!(
                "unsupported template parameter type: {other}"
            )));
        }
    }
    Ok(())
}

/// Refuse locally-invalid template requests before any network call.
///
/// Previously an empty/malformed template name, empty language,
/// unknown parameter type (silently coerced to text), missing text,
/// and missing currency code/amount (silently IDR/0) were all sent
/// to Meta verbatim — a media parameter rendered as its URL in text,
/// a currency bubble rendered Rp0. Template text parameters also
/// cannot carry newlines/tabs per Meta's template rules.
pub(crate) fn validate_template_request(
    template_name: &str,
    parameters: &[TemplateParameter],
    language: Option<&str>,
) -> NotificationResult<()> {
    let invalid = |msg: &str| NotificationError::InvalidRequest(msg.to_string());
    if template_name.is_empty()
        || !template_name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(invalid(
            "template name must be lowercase letters, digits and underscores",
        ));
    }
    if let Some(lang) = language
        && (lang.is_empty()
            || !lang
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    {
        return Err(invalid("language code is malformed"));
    }
    for param in parameters {
        validate_template_parameter(param)?;
    }
    Ok(())
}

/// Refuse empty/whitespace and overlong text bodies locally; Meta
/// caps text messages at 4096 characters.
pub(crate) fn validate_text_body(body: &str) -> NotificationResult<()> {
    if body.trim().is_empty() {
        return Err(NotificationError::InvalidRequest(
            "text body must not be empty".into(),
        ));
    }
    if body.chars().count() > 4096 {
        return Err(NotificationError::InvalidRequest(
            "text body exceeds 4096 characters".into(),
        ));
    }
    Ok(())
}

/// Shared webhook signature verification for the real client and the
/// mock, so the mock cannot drift into accepting what production
/// rejects (it used to return `Ok(true)` unconditionally).
///
/// No secret configured is a `Config` error, never a pass. The header
/// grammar is exactly `sha256=<64 hex>`; malformed signatures are
/// simply not valid (`Ok(false)`), never a server error.
pub(crate) fn verify_webhook_hmac(
    app_secret: Option<&str>,
    payload: &[u8],
    signature_header: &str,
) -> NotificationResult<bool> {
    use hmac::{Hmac, KeyInit, Mac};
    let app_secret = app_secret.ok_or_else(|| {
        NotificationError::Config(
            "WHATSAPP_APP_SECRET not configured — cannot verify webhook signatures".into(),
        )
    })?;
    let Some(expected_sig) = signature_header.strip_prefix("sha256=") else {
        return Ok(false);
    };
    if expected_sig.len() != 64 {
        return Ok(false);
    }
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(app_secret.as_bytes())
        .map_err(|e| NotificationError::Config(format!("HMAC init failed: {e}")))?;
    mac.update(payload);
    let Ok(expected_bytes) = hex::decode(expected_sig) else {
        return Ok(false);
    };
    Ok(mac.verify_slice(&expected_bytes).is_ok())
}

/// Trait for notification clients — WhatsApp, mock, and future providers.
///
/// All methods are async and return `NotificationResult<T>`.
#[async_trait]
pub trait NotificationClient: Debug + Send + Sync {
    /// Send a WhatsApp template message to a phone number.
    ///
    /// # Arguments
    /// - `to`: Recipient phone number in international format (e.g., "+6281234567890").
    /// - `template_name`: Name of the approved WhatsApp template (e.g., "order_confirmed").
    /// - `parameters`: Template body parameters (replaces `{{1}}`, `{{2}}`, etc.).
    /// - `language`: BCP 47 language code (default: "id" for Indonesian).
    async fn send_template(
        &self,
        to: &str,
        template_name: &str,
        parameters: &[TemplateParameter],
        language: Option<&str>,
    ) -> NotificationResult<NotificationStatus>;

    /// Send a free-form text message (requires user-initiated conversation).
    async fn send_text(&self, to: &str, body: &str) -> NotificationResult<NotificationStatus>;

    /// Verify a WhatsApp webhook signature.
    ///
    /// Uses HMAC-SHA256 with the app secret to verify that the webhook
    /// payload came from Meta's servers.
    fn verify_webhook_signature(
        &self,
        payload: &[u8],
        signature_header: &str,
    ) -> NotificationResult<bool>;
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
