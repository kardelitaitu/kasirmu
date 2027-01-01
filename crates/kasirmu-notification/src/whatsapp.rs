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
#[cfg(test)]
use hmac::{Hmac, KeyInit, Mac};
#[cfg(test)]
use sha2::Sha256;

use crate::{
    NotificationClient, NotificationError, NotificationResult, NotificationStatus,
    TemplateParameter,
};

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const WHATSAPP_PHONE_NUMBER_ID_ENV: &str = "WHATSAPP_PHONE_NUMBER_ID";
const WHATSAPP_ACCESS_TOKEN_ENV: &str = "WHATSAPP_ACCESS_TOKEN";
const WHATSAPP_APP_SECRET_ENV: &str = "WHATSAPP_APP_SECRET";

/// Cap on a send-response body. The document is tiny (a message id,
/// or an error code/message), so anything past this is not a Meta
/// answer worth trusting: reading stops at the cap instead of
/// buffering however many bytes the endpoint chose to send, and an
/// oversized error message can no longer be formatted whole into
/// the diagnostic the handlers log. Matches the 64 KiB
/// small-response cap the webhook senders use.
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

#[cfg(test)]
type HmacSha256 = Hmac<Sha256>;

/// Build the bounded HTTP client used for every Meta Graph call.
///
/// COR-31: both constructors used a bare plain client, which has
/// no timeout of any kind. A Meta endpoint that accepts the TCP connection
/// and then never answers parks the send forever — the caller is awaiting
/// `send()`, so the queued notification neither completes nor fails, and the
/// only symptom is a message that silently never arrives.
///
/// 10s connect / 30s total. This is a small JSON POST to a well-known API,
/// not a bulk transfer, so it follows the 30s convention already used by
/// `sync_client.rs` rather than the 120s budget the export path needs.
///
/// The builder also sets `no_proxy` and refuses redirects: every send
/// carries the Meta access token as a bearer header plus the message
/// body, and neither may be re-aimed by env/system proxy config or by
/// a 3xx answer (reqwest follows up to 10 hops by default and strips
/// only its known sensitive headers cross-host, so a 307 would carry
/// the body to the redirect target). The Graph origin is fixed; a
/// redirect answer surfaces as an API error instead.
fn http_client() -> Option<reqwest::Client> {
    match reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .build()
    {
        Ok(client) => Some(client),
        Err(e) => {
            // The builder only fails if the TLS backend cannot
            // initialise, which is fatal for any HTTPS use anyway.
            // Falling back to a plain client would quietly restore the
            // unbounded hang COR-31 bounded, plus proxy honouring and
            // redirect following for the access token (and may itself
            // panic on the same TLS failure), so sends refuse as Config.
            tracing::error!(
                error = %e,
                "could not build bounded HTTP client for WhatsApp; sends will refuse"
            );
            None
        }
    }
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
    /// HTTP client for API requests; `None` when the bounded client
    /// could not be built, in which case sends refuse as Config.
    http_client: Option<reqwest::Client>,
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

/// Parse `HH:MM:SS` to seconds of day (leap second 60 tolerated).
fn parse_hms_secs(value: &str) -> Option<u64> {
    let mut time = value.split(':');
    let hour: u64 = time.next()?.parse().ok()?;
    let minute: u64 = time.next()?.parse().ok()?;
    let second: u64 = time.next()?.parse().ok()?;
    if time.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    Some(hour * 3600 + minute * 60 + second)
}

/// Epoch seconds for a civil date + seconds of day (Howard Hinnant's
/// days-from-civil algorithm).
fn civil_epoch_secs(year: i64, month: i64, day: i64, secs_of_day: u64) -> Option<i64> {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days.checked_mul(86_400)?.checked_add(secs_of_day as i64)
}

/// Parse an IMF-fixdate HTTP-date to epoch seconds (may be <= 0).
fn parse_http_date_epoch(value: &str) -> Option<i64> {
    // "Wed, 01 Jan 2098 00:00:00 GMT"
    let mut parts = value.split_whitespace();
    let weekday = parts.next()?;
    if !["Mon,", "Tue,", "Wed,", "Thu,", "Fri,", "Sat,", "Sun,"].contains(&weekday) {
        return None;
    }
    let day: u32 = parts.next()?.parse().ok()?;
    let month_name = parts.next()?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|name| *name == month_name)? as i64
        + 1;
    // IMF-fixdate year is exactly 4DIGIT. Parsing it as an unbounded
    // i64 accepted 5+-digit years (a retry date millennia out) and
    // extreme years overflowed the civil-date conversion below --
    // a panic under the release profile (overflow-checks = true)
    // on a provider-controlled header. A non-4-digit year is
    // malformed, so the caller default applies; the 4-digit bound
    // also keeps every conversion below far from overflow.
    let year_token = parts.next()?;
    if year_token.len() != 4 || !year_token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i64 = year_token.parse().ok()?;
    let secs_of_day = parse_hms_secs(parts.next()?)?;
    if parts.next()? != "GMT" || parts.next().is_some() {
        return None;
    }
    // The day must exist in that month of that year: "31 Feb" used to
    // roll over into March in the civil-date conversion, silently
    // retrying days after any date the server sent. An impossible date
    // is malformed, so the caller's default applies. (The weekday name
    // is deliberately not cross-checked: it is redundant with the
    // calendar fields, which are authoritative.)
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if leap => 29,
        _ => 28,
    };
    if day < 1 || day > days_in_month {
        return None;
    }
    civil_epoch_secs(year, month, day as i64, secs_of_day)
}

/// Parse a `Retry-After` header value: delta-seconds, or an
/// HTTP-date (IMF-fixdate, RFC 9110) converted to seconds from
/// `now_epoch_secs` (a past date is 0). Anything else is `None` and
/// the caller applies its default. The date form used to fall
/// through to the 60s default whatever it said.
fn parse_retry_after(value: &str, now_epoch_secs: u64) -> Option<u64> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(secs);
    }
    let epoch = parse_http_date_epoch(value)?;
    if epoch <= 0 {
        return Some(0);
    }
    Some((epoch as u64).saturating_sub(now_epoch_secs))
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
        let phone_number_id = required_env(WHATSAPP_PHONE_NUMBER_ID_ENV)?;
        let access_token = required_env(WHATSAPP_ACCESS_TOKEN_ENV)?;
        let app_secret = std::env::var(WHATSAPP_APP_SECRET_ENV)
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
        self.http_client = Some(client);
        self
    }

    fn http(&self) -> NotificationResult<&reqwest::Client> {
        self.http_client.as_ref().ok_or_else(|| {
            NotificationError::Config("could not build bounded HTTP client for WhatsApp".into())
        })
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
            .filter(|id| !id.trim().is_empty())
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
        mut response: reqwest::Response,
        template_name: Option<&str>,
    ) -> NotificationResult<NotificationStatus> {
        let status = response.status();
        // Capture Retry-After before the body consumes the response.
        let retry_after_header = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                parse_retry_after(s, now)
            });
        // Stream the body under MAX_RESPONSE_BYTES instead of
        // `response.json()`, which buffered it whole however large
        // it was. The first chunk crossing the cap ends the read
        // (dropping the response closes the body) and the body is
        // discarded: classification below then rests on the status
        // alone, so a 429 still retries and an error diagnostic
        // stays bounded. A mid-body read failure likewise leaves an
        // unparseable body, exactly as a failed `json()` did.
        let mut bytes: Vec<u8> = Vec::new();
        let mut over_cap = false;
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
                        over_cap = true;
                        break;
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        let body: serde_json::Value = if over_cap {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or_default()
        };

        if status.is_success() {
            if over_cap {
                // No acceptance signal can be read from a body we
                // refused to buffer, so this is an error, never a
                // quiet accepted=false (see parse_response).
                return Err(NotificationError::Api(format!(
                    "WhatsApp API success response exceeds {MAX_RESPONSE_BYTES} byte cap"
                )));
            }
            return Self::parse_response(&body);
        }
        // An empty message is no message: it used to produce
        // " (code 131047, HTTP ...)" and defeat the 429 default.
        let error = body["error"]["message"]
            .as_str()
            .filter(|msg| !msg.trim().is_empty());
        let code = body["error"]["code"].as_i64();
        if status.as_u16() == 429 {
            return Err(NotificationError::RateLimited {
                retry_after_seconds: retry_after_header.unwrap_or(60),
                message: error.unwrap_or("rate limited").to_string(),
            });
        }
        // 132001 is Meta's template-does-not-exist code; 100 is generic
        // invalid-parameter and must not send operators template-hunting.
        if code == Some(132001)
            && let Some(name) = template_name
        {
            return Err(NotificationError::TemplateNotFound(name.to_string()));
        }
        Err(NotificationError::Api(match (error, code) {
            (Some(msg), Some(code)) => format!("{msg} (code {code}, HTTP {status})"),
            (Some(msg), None) => format!("{msg} (HTTP {status})"),
            // Code without a message is still the operator's only
            // diagnostic; it used to be dropped entirely.
            (None, Some(code)) => format!("WhatsApp API error (code {code}, HTTP {status})"),
            (None, None) => format!("WhatsApp API error (HTTP {status})"),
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
        crate::validate_template_request(template_name, parameters, language)?;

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
            .http()?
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
        crate::validate_text_body(body)?;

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
            .http()?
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
        crate::verify_webhook_hmac(self.app_secret.as_deref(), payload, signature_header)
    }
}

#[cfg(test)]
#[path = "whatsapp_tests.rs"]
mod tests;
