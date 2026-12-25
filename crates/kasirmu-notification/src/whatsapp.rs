/*
last audited 25-07-26 by RSA-Agent (kasirmu-notification slice A: whatsapp deep read; N-1 + N-2 FIXED 25-07-26)
crate: kasirmu-notification | status: SAFE | lint: CLEAN
findings: N-1 FIXED — the currency template arm now maps the real code and amount_1000 carried on TemplateParameter (new currency_code/amount_1000 fields; currency() converts minor units to the API 1/1000 scale) instead of the hardcoded IDR/0 stub. N-2 FIXED — 429 handling honours the Retry-After header (captured before the body consumes the response; falls back to 60s) and validate_phone's doc now matches the 7-digit minimum. Mock client and handler call sites unchanged (currency constructor keeps its signature)
next: none | perf: N/A
*/
//! WhatsApp Cloud API client implementation.
//!
//! Uses the Meta Graph API v21.0+ to send template messages, text messages,
//! and verify webhook signatures via HMAC-SHA256.
//!
//! # Environment variables
//!
//! - `WHATSAPP_PHONE_NUMBER_ID` — The WhatsApp Business phone number ID
//! - `WHATSAPP_ACCESS_TOKEN` — Permanent or temporary access token
//! - `WHATSAPP_APP_SECRET` — App secret for webhook signature verification

use async_trait::async_trait;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::{
    NotificationClient, NotificationError, NotificationResult, NotificationStatus,
    TemplateParameter,
};

type HmacSha256 = Hmac<Sha256>;

/// Build the bounded HTTP client used for every Meta Graph call.
///
/// COR-31: both constructors used a bare `reqwest::Client::new()`, which has
/// no timeout of any kind. A Meta endpoint that accepts the TCP connection
/// and then never answers parks the send forever — the caller is awaiting
/// `send()`, so the queued notification neither completes nor fails, and the
/// only symptom is a message that silently never arrives.
///
/// 10s connect / 30s total. This is a small JSON POST to a well-known API,
/// not a bulk transfer, so it follows the 30s convention already used by
/// `sync_client.rs` rather than the 120s budget the export path needs.
fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        // The builder only fails if the TLS backend cannot initialise,
        // which is fatal for any HTTPS use anyway. Falling back to
        // Client::new() would quietly restore the unbounded hang, so it is
        // logged rather than swallowed.
        .unwrap_or_else(|e| {
            tracing::error!(
                error = %e,
                "could not build bounded HTTP client for WhatsApp; requests are unbounded"
            );
            reqwest::Client::new()
        })
}

/// WhatsApp Cloud API client for sending messages via the Meta Graph API.
///
/// # Example
///
/// ```ignore
/// let client = WhatsAppClient::from_env()?;
/// client.send_template(
///     "+6281234567890",
///     "order_confirmed",
///     &[TemplateParameter::text("Order #42"), TemplateParameter::currency("IDR", 50000)],
///     Some("id"),
/// ).await?;
/// ```
pub struct WhatsAppClient {
    /// WhatsApp Business phone number ID.
    phone_number_id: String,
    /// WhatsApp Cloud API access token.
    access_token: String,
    /// App secret for webhook verification (optional).
    app_secret: Option<String>,
    /// HTTP client for API requests.
    http_client: reqwest::Client,
    /// Base URL for the WhatsApp Cloud API.
    base_url: String,
}

/// Manual `Debug`: the derived impl printed `access_token` and
/// `app_secret` verbatim, so any `{:?}` log of the client leaked both
/// credentials. Only the non-secret routing fields are shown.
impl std::fmt::Debug for WhatsAppClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WhatsAppClient")
            .field("phone_number_id", &self.phone_number_id)
            .field("access_token", &"<redacted>")
            .field(
                "app_secret",
                &self.app_secret.as_ref().map(|_| "<redacted>"),
            )
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl WhatsAppClient {
    /// Create a new WhatsApp client with explicit credentials.
    pub fn new(phone_number_id: impl Into<String>, access_token: impl Into<String>) -> Self {
        Self {
            phone_number_id: phone_number_id.into(),
            access_token: access_token.into(),
            app_secret: None,
            http_client: http_client(),
            base_url: "https://graph.facebook.com/v21.0".into(),
        }
    }

    /// Create a WhatsApp client from environment variables.
    ///
    /// Reads `WHATSAPP_PHONE_NUMBER_ID`, `WHATSAPP_ACCESS_TOKEN`, and
    /// optionally `WHATSAPP_APP_SECRET`.
    pub fn from_env() -> NotificationResult<Self> {
        // A set-but-blank variable is a misconfiguration, not a
        // credential: `WHATSAPP_PHONE_NUMBER_ID=" "` used to build a
        // client that failed every send at the API instead of failing
        // closed at wiring time.
        fn required_env(name: &str) -> NotificationResult<String> {
            match std::env::var(name) {
                Ok(v) if !v.trim().is_empty() => Ok(v.trim().to_owned()),
                _ => Err(NotificationError::Config(format!(
                    "{name} environment variable not set"
                ))),
            }
        }
        let phone_number_id = required_env("WHATSAPP_PHONE_NUMBER_ID")?;
        let access_token = required_env("WHATSAPP_ACCESS_TOKEN")?;
        let app_secret = std::env::var("WHATSAPP_APP_SECRET")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());

        Ok(Self {
            phone_number_id,
            access_token,
            app_secret,
            http_client: http_client(),
            base_url: "https://graph.facebook.com/v21.0".into(),
        })
    }

    /// Set the app secret for webhook signature verification.
    pub fn with_app_secret(mut self, secret: impl Into<String>) -> Self {
        // A blank secret is "not configured", never a verification key:
        // HMAC with the empty key is computable by anyone.
        let secret = secret.into();
        self.app_secret = if secret.trim().is_empty() {
            None
        } else {
            Some(secret)
        };
        self
    }

    /// Set a custom HTTP client (useful for testing with wiremock).
    #[doc(hidden)]
    pub fn with_http_client(mut self, client: reqwest::Client) -> Self {
        self.http_client = client;
        self
    }

    /// Point the client at a local stub server in tests. Without this
    /// seam no send path was testable: `with_http_client` alone cannot
    /// redirect the hardcoded graph.facebook.com base URL.
    #[cfg(test)]
    pub(crate) fn with_base_url_for_test(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Refuse to send with blank/non-numeric routing config instead of
    /// issuing a doomed (or path-mangled) API call. Meta phone-number
    /// IDs are numeric; anything else in the URL path is misconfig.
    fn validate_config(&self) -> NotificationResult<()> {
        if self.phone_number_id.trim().is_empty()
            || !self.phone_number_id.chars().all(|c| c.is_ascii_digit())
        {
            return Err(NotificationError::Config(
                "WHATSAPP_PHONE_NUMBER_ID must be the numeric phone number id".into(),
            ));
        }
        if self.access_token.trim().is_empty() {
            return Err(NotificationError::Config(
                "WHATSAPP_ACCESS_TOKEN not set".into(),
            ));
        }
        Ok(())
    }

    /// Validate that a phone number is strict E.164 (see
    /// [`crate::validate_phone_number`]).
    fn validate_phone(to: &str) -> NotificationResult<()> {
        crate::validate_phone_number(to)
    }

    /// Refuse locally-invalid template requests before any network call.
    ///
    /// Previously an empty/malformed template name, empty language,
    /// unknown parameter type (silently coerced to text), missing text,
    /// and missing currency code/amount (silently IDR/0) were all sent
    /// to Meta verbatim — a media parameter rendered as its URL in text,
    /// a currency bubble rendered Rp0. Template text parameters also
    /// cannot carry newlines/tabs per Meta's template rules.
    fn validate_template_request(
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
        if let Some(lang) = language {
            if lang.is_empty()
                || !lang
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(invalid("language code is malformed"));
            }
        }
        for param in parameters {
            match param.param_type.as_str() {
                "text" => {
                    let text = param
                        .text
                        .as_deref()
                        .ok_or_else(|| invalid("text parameter has no text"))?;
                    if text.is_empty() || text.contains(['\n', '\t']) {
                        return Err(invalid(
                            "text parameter must be non-empty without newlines/tabs",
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
                    if param.amount_1000.is_none() {
                        return Err(invalid(
                            "currency parameter has no amount (overflow or unset)",
                        ));
                    }
                    if param.text.as_deref().is_none_or(|t| t.is_empty()) {
                        return Err(invalid("currency parameter has no fallback text"));
                    }
                }
                other => {
                    return Err(NotificationError::InvalidRequest(format!(
                        "unsupported template parameter type: {other}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Refuse empty/whitespace and overlong text bodies locally; Meta
    /// caps text messages at 4096 characters.
    fn validate_text_body(body: &str) -> NotificationResult<()> {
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

    /// Build the API URL for sending messages.
    fn messages_url(&self) -> String {
        format!("{}/{}/messages", self.base_url, self.phone_number_id)
    }

    /// Parse the WhatsApp API response into a NotificationStatus.
    ///
    /// Vendor contract, captured as fixtures in `whatsapp_tests.rs` from Meta's
    /// Cloud API reference for the send-message response (see
    /// <https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/send-messages>):
    /// the response body itself is the acceptance signal — "this response only
    /// indicates that the API successfully accepted your request, it does not
    /// indicate successful delivery" — and `messages[0]` carries `id` plus
    /// `message_status`, where Meta marks `message_status` as "Only included if
    /// sending a template".
    ///
    /// That last clause is what used to be a defect. `send_text` is served by
    /// this same function, and a text send is a success body carrying an `id`
    /// and NO `message_status`; deriving acceptance from `message_status`
    /// alone therefore recorded every successful text send as rejected, which
    /// the handlers then logged as `accepted = false` for a message Meta took.
    ///
    /// What is still unverified is pinned, not guessed: the LITERAL value of
    /// `message_status`. Meta's schema documents its placeholder as
    /// `<PACING_STATUS>` — a pacing value, not an acceptance verdict — so the
    /// "accepted" comparison stays where the evidence put it, and an ABSENT
    /// `message_status` now falls back to the `id` instead of being read as a
    /// refusal. If a real body ever carries a pacing value this comparison
    /// rejects, capture that body as a fixture first and revisit the arm.
    /// (`message_id` from `messages[0].id` is the part this crate relies on.)
    fn parse_response(body: &serde_json::Value) -> NotificationResult<NotificationStatus> {
        let message = &body["messages"][0];
        let message_id = message["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(|s| s.to_string());
        // A 2xx body with no message id carries no acceptance signal.
        // Returning Ok(accepted=false) let handlers log "sent" for a
        // message Meta never took, so this is an error, not a status.
        let Some(message_id) = message_id else {
            return Err(NotificationError::Api(
                "WhatsApp API success response carried no message id".into(),
            ));
        };
        let message_status = message["message_status"].as_str();
        // Present `message_status` is the template arm's own signal; an absent
        // one means a non-template send, which is never a refusal.
        let accepted = match message_status {
            Some(status) => status == "accepted",
            None => true,
        };
        Ok(NotificationStatus {
            message_id: Some(message_id),
            accepted,
            status: if accepted { "accepted" } else { "rejected" }.into(),
        })
    }

    /// Shared send-response handling for template and text sends, which
    /// previously diverged: text 429s were plain `Api` errors (so the
    /// retry wrapper never backed off), generic code-100 errors were
    /// labelled TemplateNotFound, and non-JSON error bodies collapsed
    /// to "unknown error" with no HTTP status.
    async fn handle_send_response(
        response: reqwest::Response,
        template_name: Option<&str>,
    ) -> NotificationResult<NotificationStatus> {
        let status = response.status();
        // Capture Retry-After before the body consumes the response.
        let retry_after_header = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        let body: serde_json::Value = response.json().await.unwrap_or_default();

        if status.is_success() {
            return Self::parse_response(&body);
        }
        let error = body["error"]["message"].as_str();
        let code = body["error"]["code"].as_i64();
        if status.as_u16() == 429 {
            return Err(NotificationError::RateLimited {
                retry_after_seconds: retry_after_header.unwrap_or(60),
                message: error.unwrap_or("rate limited").to_string(),
            });
        }
        // 132001 is Meta's template-does-not-exist code; 100 is generic
        // invalid-parameter and must not send operators template-hunting.
        if code == Some(132001) {
            if let Some(name) = template_name {
                return Err(NotificationError::TemplateNotFound(name.to_string()));
            }
        }
        Err(NotificationError::Api(match (error, code) {
            (Some(msg), Some(code)) => format!("{msg} (code {code}, HTTP {status})"),
            (Some(msg), None) => format!("{msg} (HTTP {status})"),
            _ => format!("WhatsApp API error (HTTP {status})"),
        }))
    }
}

#[async_trait]
impl NotificationClient for WhatsAppClient {
    async fn send_template(
        &self,
        to: &str,
        template_name: &str,
        parameters: &[TemplateParameter],
        language: Option<&str>,
    ) -> NotificationResult<NotificationStatus> {
        self.validate_config()?;
        Self::validate_phone(to)?;
        Self::validate_template_request(template_name, parameters, language)?;

        let lang_code = language.unwrap_or("id");

        let components = if parameters.is_empty() {
            serde_json::json!([{
                "type": "body",
                "parameters": []
            }])
        } else {
            serde_json::json!([{
                "type": "body",
                "parameters": parameters.iter().map(|p| {
                    match p.param_type.as_str() {
                        "text" => serde_json::json!({
                            "type": "text",
                            "text": p.text.as_deref().unwrap_or("")
                        }),
                        // N-1 fix: map the real currency code and amount
                        // (1/1000 scale per the Cloud API) instead of the
                        // previous hardcoded "IDR"/0 stub that made Meta
                        // render the fallback text for every currency.
                        "currency" => {
                            let code = p.currency_code.as_deref().unwrap_or("IDR");
                            let amount_1000 = p.amount_1000.unwrap_or(0);
                            serde_json::json!({
                                "type": "currency",
                                "currency": {
                                    "fallback_value": p.text.as_deref().unwrap_or(""),
                                    "code": code,
                                    "amount_1000": amount_1000
                                }
                            })
                        }
                        _ => serde_json::json!({
                            "type": "text",
                            "text": p.text.as_deref().unwrap_or("")
                        })
                    }
                }).collect::<Vec<_>>()
            }])
        };

        let payload = serde_json::json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": to,
            "type": "template",
            "template": {
                "name": template_name,
                "language": {
                    "code": lang_code
                },
                "components": components
            }
        });

        let response = self
            .http_client
            .post(self.messages_url())
            .bearer_auth(&self.access_token)
            .json(&payload)
            .send()
            .await?;

        Self::handle_send_response(response, Some(template_name)).await
    }

    async fn send_text(&self, to: &str, body: &str) -> NotificationResult<NotificationStatus> {
        self.validate_config()?;
        Self::validate_phone(to)?;
        Self::validate_text_body(body)?;

        let payload = serde_json::json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": to,
            "type": "text",
            "text": {
                "preview_url": false,
                "body": body
            }
        });

        let response = self
            .http_client
            .post(self.messages_url())
            .bearer_auth(&self.access_token)
            .json(&payload)
            .send()
            .await?;

        Self::handle_send_response(response, None).await
    }

    fn verify_webhook_signature(
        &self,
        payload: &[u8],
        signature_header: &str,
    ) -> NotificationResult<bool> {
        let app_secret = self.app_secret.as_ref().ok_or_else(|| {
            NotificationError::Config(
                "WHATSAPP_APP_SECRET not configured — cannot verify webhook signatures".into(),
            )
        })?;

        // The signature header format is: "sha256=<hex-encoded-hmac>"
        let expected_sig = signature_header
            .strip_prefix("sha256=")
            .unwrap_or(signature_header);

        let mut mac = HmacSha256::new_from_slice(app_secret.as_bytes())
            .map_err(|e| NotificationError::Config(format!("HMAC init failed: {e}")))?;
        mac.update(payload);

        let expected_bytes = hex::decode(expected_sig)
            .map_err(|e| NotificationError::Api(format!("invalid hex signature: {e}")))?;

        Ok(mac.verify_slice(&expected_bytes).is_ok())
    }
}

#[cfg(test)]
#[path = "whatsapp_tests.rs"]
mod tests;
