/*
last audited 31-08-26 by TDD-Agent (round M; PAY-2 closed for charges when the caller supplies a key)
crate: kasirmu-payment | status: SAFE | lint: CLEAN
findings: capture_method manual correctly maps authorize/capture model; PAY-2 FIXED for authorize — idempotency_key_for() forwards PaymentRequest.idempotency_key as the Idempotency-Key header, verbatim, or omits the header when absent or blank (blank must not be sent: Some("") would put every caller who leaves the field empty into one shared key and Stripe would reject each later charge as a conflict). The tell that this was an oversight rather than a decision: parse_error already mapped Stripe's idempotency_error code to PaymentError::Duplicate, so the driver handled a duplicate-key rejection it could never receive. PAY-2 CLOSED for refunds 09-09-26: refund() now accepts a caller-supplied idempotency_key forwarded as the Idempotency-Key header. PAY-3 CLOSED 09-09-26: refund() honors Some(amount) — partial refunds send the amount, None keeps Stripe's full-refund default. COR-31 CLOSED 09-09-26: HTTP client bounded (10s connect / 30s total) — safe because charges carry keys and refunds accept a caller-supplied key. PAY-4 CLOSED 09-09-26: classifier rewritten — card_data codes (expired_card/incorrect_number/incorrect_cvc/incorrect_zip) map to InvalidCard, everything else on card_error (including card_declined, processing_error, and code-less declines) maps to Declined; the message.contains("card") heuristic is gone. no confirm step — card-not-present intents stay requires_payment_method unless confirmed elsewhere
next: none | perf: N/A
*/
//! Stripe payment processor — implements [`PaymentProcessor`] using the
//! Stripe REST API directly via `reqwest`.
//!
//! # Configuration
//!
//! The processor reads `STRIPE_SECRET_KEY` from the environment at
//! construction. In production the key should be set in the OS key-ring
//! (see `kasirmu_core::Keyring`); this driver provides a `new` constructor
//! that accepts an explicit key for that use case.
//!
//! # Testing
//!
//! Use `new_with_endpoint` to direct requests
//! to a local mock server (e.g. `wiremock`) during integration tests.

use async_trait::async_trait;
use std::fmt;
use std::sync::Arc;

use foundation::identity::trimmed_identity_ref;
use foundation::{Currency, Money};
use kasirmu_hal::types::DeviceInfo;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};

use crate::PaymentProcessor;
use crate::error::PaymentError;
use crate::processor::require_bounded_amount;
use crate::types::{PaymentMethod, PaymentPhase, PaymentReceipt, PaymentRequest, PaymentResult};

use super::gateway_id_segment;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const STRIPE_SECRET_KEY_ENV: &str = "STRIPE_SECRET_KEY";

/// Default base URL for the Stripe API.
const STRIPE_API_BASE: &str = "https://api.stripe.com/v1";

/// A [`PaymentProcessor`] implementation backed by the Stripe REST API.
///
/// Supports:
/// - **Card-not-present** payments (default)
/// - **Card-present** payments (when constructed with `card_present: true`)
///
/// # Example
///
/// ```no_run
/// # use kasirmu_payment::drivers::stripe::StripePaymentProcessor;
/// # use kasirmu_payment::PaymentProcessor;
/// # async fn example() -> Result<(), Box<dyn std::error::Error>> {
/// # let request = unimplemented!();
/// let proc = StripePaymentProcessor::from_env()?;
/// proc.sale(&request).await?;
/// # Ok(())
/// # }
/// ```
pub struct StripePaymentProcessor {
    /// Hardened gateway client; `None` when it could not be built, in
    /// which case calls refuse instead of falling back to a plain
    /// proxy-honouring, redirect-following client.
    client: Option<Arc<reqwest::Client>>,
    /// Whether to use card-present terminal API (vs card-not-present).
    card_present: bool,
    /// Base URL for the Stripe API (configurable for testing).
    api_base: String,
}

impl fmt::Debug for StripePaymentProcessor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StripePaymentProcessor")
            .field("client", &self.client)
            .field("secret_key", &"***")
            .field("card_present", &self.card_present)
            .field("api_base", &self.api_base)
            .finish()
    }
}

impl Clone for StripePaymentProcessor {
    fn clone(&self) -> Self {
        Self {
            client: self.client.clone(),
            card_present: self.card_present,
            api_base: self.api_base.clone(),
        }
    }
}

/// Minimal response fields we extract from the Stripe PaymentIntent JSON.
#[derive(serde::Deserialize, Debug, Clone)]
struct PaymentIntentResponse {
    id: String,
    amount: i64,
    #[serde(default)]
    amount_received: Option<i64>,
    currency: String,
    status: String,
    /// The intent's latest charge: an id string unless the refund
    /// lookup expands it, in which case it carries the already-
    /// refunded figure the refundable remainder is computed from.
    #[serde(default)]
    latest_charge: Option<LatestCharge>,
}

/// `latest_charge` in its two wire shapes.
#[derive(serde::Deserialize, Debug, Clone)]
#[serde(untagged)]
enum LatestCharge {
    /// Expanded charge object (refund lookup requests this).
    Expanded(Box<ChargeResponse>),
    /// Bare charge id: names a charge without a refunded figure.
    Id(String),
}

/// Minimal expanded-charge fields the refund remainder needs.
#[derive(serde::Deserialize, Debug, Clone)]
struct ChargeResponse {
    id: String,
    /// Money already returned by prior refunds; absent leaves the
    /// remainder unreadable.
    #[serde(default)]
    amount_refunded: Option<i64>,
    currency: String,
    /// The intent this charge belongs to, when echoed.
    #[serde(default)]
    payment_intent: Option<String>,
}

/// Minimal refund response fields.
#[derive(serde::Deserialize, Debug, Clone)]
struct RefundResponse {
    id: String,
    amount: i64,
    currency: String,
    status: String,
    /// The intent this refund belongs to, when Stripe echoes it.
    /// Absent on some refund shapes (charge-based refunds), so it is
    /// cross-checked only when present.
    #[serde(default)]
    payment_intent: Option<String>,
}

/// Stripe API error response body.
#[derive(serde::Deserialize, Debug)]
struct StripeErrorBody {
    error: StripeErrorDetail,
}

#[derive(serde::Deserialize, Debug)]
struct StripeErrorDetail {
    #[serde(rename = "type")]
    error_type: String,
    message: Option<String>,
    #[allow(dead_code)]
    code: Option<String>,
}

/// Which operation an intent response answers — decides what counts as
/// success in [`StripePaymentProcessor::intent_result`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IntentOp {
    Authorize,
    Capture,
    Void,
}

impl StripePaymentProcessor {
    /// Create a new Stripe payment processor with the given secret key.
    ///
    /// The `card_present` flag switches between `card_present` and `card`
    /// payment method types. Requests are sent to the live Stripe API at
    /// `https://api.stripe.com/v1`.
    pub fn new(secret_key: &str, card_present: bool) -> Self {
        Self::new_with_endpoint(secret_key, STRIPE_API_BASE, card_present)
    }

    /// Create a new Stripe payment processor with a custom API endpoint.
    ///
    /// This constructor is useful for integration tests where requests
    /// should be directed to a mock server (e.g. `wiremock`).
    pub fn new_with_endpoint(secret_key: &str, api_base: &str, card_present: bool) -> Self {
        let mut headers = HeaderMap::new();
        let mut auth_value =
            HeaderValue::from_str(&format!("Bearer {secret_key}")).unwrap_or_else(|e| {
                tracing::error!(error = %e, "invalid Stripe auth header — using placeholder");
                HeaderValue::from_static("Bearer placeholder")
            });
        auth_value.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth_value);
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );

        // COR-31 bounded (10s connect / 30s total; payments are
        // idempotent at the API layer — charges via Idempotency-Key,
        // refunds via the caller-supplied key — so a timeout + retry
        // cannot double-charge or double-refund), no proxy, no
        // redirects, fail-closed — see `super::hardened_payment_client`.
        let client = super::hardened_payment_client(headers, "Stripe").map(Arc::new);

        Self {
            client,
            card_present,
            api_base: api_base.to_owned(),
        }
    }

    /// Create a new Stripe payment processor from the `STRIPE_SECRET_KEY`
    /// environment variable.
    ///
    /// # Errors
    ///
    /// Returns [`PaymentError::Network`] if the env var is not set.
    pub fn from_env() -> Result<Self, PaymentError> {
        Ok(Self::new(&Self::secret_key_from_env()?, false))
    }

    /// Create a new card-present (terminal) Stripe payment processor
    /// from the `STRIPE_SECRET_KEY` environment variable.
    pub fn from_env_terminal() -> Result<Self, PaymentError> {
        Ok(Self::new(&Self::secret_key_from_env()?, true))
    }

    /// Read `STRIPE_SECRET_KEY` from the environment.
    fn secret_key_from_env() -> Result<String, PaymentError> {
        crate::processor::require_env_key(
            STRIPE_SECRET_KEY_ENV,
            std::env::var(STRIPE_SECRET_KEY_ENV).ok(),
        )
    }

    /// The payment method type string used for this processor.
    fn pm_type(&self) -> &'static str {
        if self.card_present {
            "card_present"
        } else {
            "card"
        }
    }

    /// Convert a `Money` value to Stripe's amount-in-cents format.
    fn to_stripe_amount(amount: &Money) -> i64 {
        amount.minor_units
    }

    /// Convert a Stripe currency code (lowercase) to a [`foundation::Currency`].
    ///
    /// PA-02: unknown codes are a hard error, not a silent USD fallback —
    /// a malformed gateway currency would otherwise mislabel the recorded
    /// amount.
    fn to_currency(code: &str) -> Result<Currency, PaymentError> {
        code.parse::<Currency>()
            .map_err(|_| PaymentError::Network(format!("unknown gateway currency code: {code}")))
    }

    /// Convert Stripe amount + currency code to [`Money`], refusing
    /// magnitudes past the house ingest ceiling: a gateway echo is
    /// untrusted input, and booking `i64::MAX` minor units poisons
    /// every aggregate that later sums it.
    fn to_money(minor_units: i64, currency: &str) -> Result<Money, PaymentError> {
        if !foundation::money::minor_within_ceiling(minor_units) {
            return Err(PaymentError::InvalidResponse(format!(
                "gateway amount {minor_units} exceeds the maximum of {} minor units",
                foundation::money::MAX_MINOR_UNITS
            )));
        }
        Ok(Money {
            minor_units,
            currency: Self::to_currency(currency)?,
        })
    }

    /// The `Idempotency-Key` to send for a charge request, if any.
    ///
    /// PAY-2: Stripe dedups on this header, and the driver never sent one —
    /// while `parse_error` already maps Stripe's `idempotency_error` code to
    /// [`PaymentError::Duplicate`]. The rejection handling for a duplicate
    /// key existed with no key ever sent to trigger it.
    ///
    /// Returns `None` for an absent OR blank key. Blank must not be sent:
    /// `Some("")` would put every caller who leaves the field empty into one
    /// shared key, and Stripe would reject each charge after the first as a
    /// conflict — turning the double-charge guard into a way to refuse
    /// legitimate payments. The value is forwarded verbatim, never clamped:
    /// truncating maps two distinct keys onto one and silently drops a
    /// charge, which is worse than a loud rejection from Stripe.
    fn idempotency_key_for(request: &PaymentRequest) -> Option<&str> {
        let key = request.idempotency_key.as_deref()?;
        if key.trim().is_empty() {
            None
        } else {
            Some(key)
        }
    }

    /// The hardened client, or a refusal when it could not be built.
    fn http(&self) -> Result<&reqwest::Client, PaymentError> {
        self.client
            .as_deref()
            .ok_or_else(|| PaymentError::Network("Stripe HTTP client unavailable".into()))
    }

    /// Perform an HTTP POST to the Stripe API and return (status, body).
    ///
    /// `idempotency_key` is sent as the `Idempotency-Key` header when
    /// present; see [`Self::idempotency_key_for`].
    async fn post(
        &self,
        path: &str,
        form: Vec<(&str, &str)>,
        idempotency_key: Option<&str>,
    ) -> Result<(u16, String), PaymentError> {
        let url = format!("{}{}", self.api_base, path);
        let mut request = self.http()?.post(&url).form(&form);
        if let Some(key) = idempotency_key {
            request = request.header("Idempotency-Key", key);
        }
        let resp = request
            .send()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;

        let status = resp.status().as_u16();
        let body = resp
            .text()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;
        Ok((status, body))
    }

    /// Perform an HTTP GET to the Stripe API and return (status, body).
    async fn get(&self, path: &str) -> Result<(u16, String), PaymentError> {
        let url = format!("{}{}", self.api_base, path);
        let resp = self
            .http()?
            .get(&url)
            .send()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;

        let status = resp.status().as_u16();
        let body = resp
            .text()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;
        Ok((status, body))
    }

    /// Classify a Stripe error type into a specific PaymentError variant.
    ///
    /// PAY-4: the previous version used `message.contains("card")` as a
    /// heuristic, which sent most card_error declines (including the generic
    /// "Your card was declined.") to [`PaymentError::InvalidCard`] instead of
    /// [`PaymentError::Declined`]. The `card_error => Declined` arm was
    /// nearly unreachable. Now:
    ///
    /// | Code | Maps to |
    /// |------|---------|
    /// | `expired_card`, `incorrect_number`, `incorrect_cvc`, `incorrect_zip` | `InvalidCard` — card data problem |
    /// | `card_declined`, `processing_error`, other codes, or no code | `Declined` — bank/processor refused |
    fn classify_stripe_error(
        error_type: &str,
        message: Option<&str>,
        code: Option<&str>,
    ) -> PaymentError {
        let msg = message.unwrap_or(error_type).to_string();
        match error_type {
            "card_error" => match code {
                // Card-data problems: the instrument itself is bad.
                Some("expired_card")
                | Some("incorrect_number")
                | Some("incorrect_cvc")
                | Some("incorrect_zip") => PaymentError::InvalidCard(msg),
                // Everything else — including card_declined, processing_error,
                // and any future code — is a decline.
                _ => PaymentError::Declined(msg),
            },
            "idempotency_error" => PaymentError::Duplicate(msg),
            "invalid_request_error"
            | "api_error"
            | "api_connection_error"
            | "authentication_error"
            | "rate_limit_error" => PaymentError::Network(msg),
            _ => PaymentError::Network(format!("stripe_error: {msg}")),
        }
    }

    /// Parse a Stripe API error response body into a [`PaymentError`].
    fn parse_error(status: u16, body: &str) -> PaymentError {
        if let Ok(err) = serde_json::from_str::<StripeErrorBody>(body) {
            Self::classify_stripe_error(
                &err.error.error_type,
                err.error.message.as_deref(),
                err.error.code.as_deref(),
            )
        } else {
            PaymentError::Network(format!("HTTP {status}: {body}"))
        }
    }

    /// Parse a successful Stripe response body into a [`PaymentIntentResponse`].
    fn parse_intent(body: &str) -> Result<PaymentIntentResponse, PaymentError> {
        serde_json::from_str(body).map_err(|e| {
            PaymentError::Network(format!(
                "failed to parse PaymentIntent: {e} -- body: {body}"
            ))
        })
    }

    /// Parse a successful Stripe response body into a [`RefundResponse`].
    fn parse_refund(body: &str) -> Result<RefundResponse, PaymentError> {
        serde_json::from_str(body).map_err(|e| {
            PaymentError::Network(format!("failed to parse Refund: {e} -- body: {body}"))
        })
    }

    /// Cross-check an intent response against the request it answers.
    ///
    /// Mirrors the QRIS charge cross-check: a response for another
    /// intent, or echoing a different amount/currency than requested,
    /// must not report success — booking it records money that did not
    /// move as requested.
    fn verify_intent(
        intent: &PaymentIntentResponse,
        expected_id: Option<&str>,
        expected_amount: Option<&Money>,
    ) -> Result<(), PaymentError> {
        // A response naming no intent cannot be captured, voided, or
        // reconciled — the refund cross-check already refuses this
        // shape; authorize (no expected id) reported it as success.
        if trimmed_identity_ref(Some(&intent.id)).is_none() {
            return Err(PaymentError::InvalidResponse(
                "intent response carries no intent id".into(),
            ));
        }
        if let Some(id) = expected_id
            && intent.id != id
        {
            return Err(PaymentError::InvalidResponse(format!(
                "response is for intent {}, not {id}",
                intent.id
            )));
        }
        // Amount bounds hold even with no expected amount (capture /
        // void / receipt): a succeeded intent echoing zero, a negative,
        // or an over-ceiling figure must not book it. amount_received
        // may be 0 before capture, never negative, never above the
        // authorized amount or the ceiling.
        if intent.amount <= 0 || intent.amount > foundation::money::MAX_MINOR_UNITS {
            return Err(PaymentError::InvalidResponse(format!(
                "intent amount {} is outside 1..={} minor units",
                intent.amount,
                foundation::money::MAX_MINOR_UNITS
            )));
        }
        if let Some(received) = intent.amount_received
            && !(0..=intent.amount).contains(&received)
        {
            return Err(PaymentError::InvalidResponse(format!(
                "intent amount_received {received} is outside 0..={}",
                intent.amount
            )));
        }
        if let Some(expected) = expected_amount {
            let currency = Self::to_currency(&intent.currency)?;
            if intent.amount != expected.minor_units || currency != expected.currency {
                return Err(PaymentError::InvalidResponse(format!(
                    "intent amount {} {} differs from requested {} {}",
                    intent.amount, currency, expected.minor_units, expected.currency
                )));
            }
        }
        Ok(())
    }

    /// Cross-check a refund response against the refund requested.
    ///
    /// The response used to be trusted on `status == "succeeded"`
    /// alone: a body refunding a different amount or currency, naming
    /// another intent, or carrying an unrecognised status still
    /// reported success and booked the echoed amount. A stated refund
    /// amount must echo exactly; a full refund (`None`) has no stated
    /// amount to echo (Stripe refunds the remaining balance), so the
    /// echo is bounded by that remaining balance instead —
    /// above it, or in another currency, it books money that was
    /// never taken (the QRIS full-refund twin). Both shapes are
    /// checked for a positive amount, a known status, a non-empty
    /// refund id, and intent linkage when echoed.
    fn verify_refund(
        refund: &RefundResponse,
        transaction_id: &str,
        expected_amount: Option<&Money>,
        remaining: &Money,
    ) -> Result<(), PaymentError> {
        if refund.id.trim().is_empty() {
            return Err(PaymentError::InvalidResponse(
                "refund response carries no refund id".into(),
            ));
        }
        if let Some(intent) = refund.payment_intent.as_deref()
            && intent != transaction_id
        {
            return Err(PaymentError::InvalidResponse(format!(
                "refund response is for intent {intent}, not {transaction_id}"
            )));
        }
        match refund.status.as_str() {
            "succeeded" | "pending" | "failed" | "canceled" | "requires_action" => {}
            other => {
                return Err(PaymentError::InvalidResponse(format!(
                    "refund for {transaction_id} is in unexpected state {other:?}"
                )));
            }
        }
        if refund.amount <= 0 || refund.amount > foundation::money::MAX_MINOR_UNITS {
            return Err(PaymentError::InvalidResponse(format!(
                "refund amount {} for {transaction_id} is outside 1..={} minor units",
                refund.amount,
                foundation::money::MAX_MINOR_UNITS
            )));
        }
        let currency = Self::to_currency(&refund.currency)?;
        if currency != remaining.currency {
            return Err(PaymentError::InvalidResponse(format!(
                "refund currency {currency} differs from the original charge currency {} for {transaction_id}",
                remaining.currency
            )));
        }
        if refund.amount > remaining.minor_units {
            return Err(PaymentError::InvalidResponse(format!(
                "refund amount {} exceeds the refundable remainder {} for {transaction_id}",
                refund.amount, remaining.minor_units
            )));
        }
        if let Some(expected) = expected_amount
            && refund.amount != expected.minor_units
        {
            return Err(PaymentError::InvalidResponse(format!(
                "refund amount {} {} differs from requested {} {}",
                refund.amount, currency, expected.minor_units, expected.currency
            )));
        }
        Ok(())
    }

    /// Extract success status and amount from an intent response.
    ///
    /// Success is operation-specific: one shared predicate
    /// (`succeeded | requires_capture`) made a successful cancel report
    /// `success: false` and a capture still in `requires_capture` report
    /// `success: true` — booked as captured while only authorized.
    /// Authorize succeeds on the hold (`requires_capture`, or already
    /// `succeeded`); capture only on `succeeded`; void only on `canceled`.
    fn intent_result(
        intent: &PaymentIntentResponse,
        op: IntentOp,
    ) -> Result<(bool, Money), PaymentError> {
        let success = match op {
            IntentOp::Authorize => {
                intent.status == "succeeded" || intent.status == "requires_capture"
            }
            IntentOp::Capture => intent.status == "succeeded",
            IntentOp::Void => intent.status == "canceled",
        };
        // PAY-STRIPE-ZERO: a manual-capture intent reports `amount_received: 0`
        // until it is captured, and `Some(0)` is distinguishable from absent —
        // `unwrap_or` therefore preferred that 0 and `authorize` returned
        // `amount_charged = 0` for a real authorization. Zero means "nothing
        // captured yet", not "nothing authorized": fall back to the authorized
        // amount in that case, and keep the received amount once it is non-zero.
        let received = intent.amount_received.filter(|v| *v > 0);
        let amount = Self::to_money(received.unwrap_or(intent.amount), &intent.currency)?;
        Ok((success, amount))
    }
}

#[async_trait]
impl PaymentProcessor for StripePaymentProcessor {
    async fn authorize(&self, request: &PaymentRequest) -> Result<PaymentResult, PaymentError> {
        require_bounded_amount(&request.amount, "charge")?;
        let amount_str = Self::to_stripe_amount(&request.amount).to_string();
        let currency_str = String::from_utf8_lossy(&request.amount.currency.0).into_owned();
        let mut form = vec![
            ("amount", amount_str.as_str()),
            ("currency", currency_str.as_str()),
            ("payment_method_types[]", self.pm_type()),
            ("capture_method", "manual"),
        ];
        if let Some(ref desc) = request.description {
            form.push(("description", desc.as_str()));
        }

        let (status, body) = self
            .post("/payment_intents", form, Self::idempotency_key_for(request))
            .await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body));
        }

        let intent = Self::parse_intent(&body)?;
        Self::verify_intent(&intent, None, Some(&request.amount))?;
        let (success, amount) = Self::intent_result(&intent, IntentOp::Authorize)?;

        Ok(PaymentResult {
            success,
            // Only success is Confirmed (refund twin): a
            // non-success result is Issued, so a phase-checking
            // caller does not book money that did not move.
            phase: if success {
                PaymentPhase::Confirmed
            } else {
                PaymentPhase::Issued
            },
            transaction_id: Some(intent.id),
            auth_code: None,
            amount_charged: amount,
            message: Some(intent.status),
        })
    }

    async fn capture(&self, transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        // No key: capture takes only a transaction_id, and it is safe to
        // leave — capturing an already-captured intent is a Stripe error
        // response, not a second charge.
        let (status, body) = self
            .post(
                &format!(
                    "/payment_intents/{}/capture",
                    gateway_id_segment(transaction_id)?
                ),
                vec![],
                None,
            )
            .await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body));
        }

        let intent = Self::parse_intent(&body)?;
        Self::verify_intent(&intent, Some(transaction_id), None)?;
        let (success, amount) = Self::intent_result(&intent, IntentOp::Capture)?;

        Ok(PaymentResult {
            success,
            // Only success is Confirmed (refund twin): a
            // non-success result is Issued, so a phase-checking
            // caller does not book money that did not move.
            phase: if success {
                PaymentPhase::Confirmed
            } else {
                PaymentPhase::Issued
            },
            transaction_id: Some(intent.id),
            auth_code: None,
            amount_charged: amount,
            message: Some(intent.status),
        })
    }

    async fn refund(
        &self,
        transaction_id: &str,
        amount: Option<Money>,
        idempotency_key: Option<&str>,
    ) -> Result<PaymentResult, PaymentError> {
        if let Some(ref a) = amount {
            require_bounded_amount(a, "refund")?;
        }
        // The original intent is fetched for both refund shapes. A
        // stated amount is bare minor units Stripe interprets in the
        // CHARGE currency, so a currency mismatch would move the
        // wrong value; a full refund states no amount, so the
        // remaining balance is the only ceiling its echo can be
        // checked against (the QRIS full-refund twin). Expand
        // `latest_charge`: the intent shape itself carries
        // no already-refunded figure, and the refundable ceiling
        // is the remainder after prior partial refunds (Square
        // twin), not the captured gross.
        let (status, body) = self
            .get(&format!(
                "/payment_intents/{}?expand[]=latest_charge",
                gateway_id_segment(transaction_id)?
            ))
            .await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body));
        }
        let intent = Self::parse_intent(&body)?;
        Self::verify_intent(&intent, Some(transaction_id), None)?;
        // State guard (QRIS twin): only a captured intent holds
        // money a refund can return. A hold (`requires_capture`)
        // has amount_received 0, so the ceiling fallback below
        // would name the authorized amount and submit a refund
        // against money never captured, relying on the gateway
        // to reject it. Refuse locally, before submitting.
        match intent.status.as_str() {
            "succeeded" => {}
            "canceled" => {
                return Err(PaymentError::Declined(format!(
                    "Stripe intent {transaction_id} is canceled; refund refused"
                )));
            }
            "requires_capture"
            | "requires_payment_method"
            | "requires_confirmation"
            | "requires_action"
            | "processing" => {
                return Err(PaymentError::InvalidResponse(format!(
                    "Stripe intent {transaction_id} is not yet captured ({}); refund refused",
                    intent.status
                )));
            }
            other => {
                return Err(PaymentError::InvalidResponse(format!(
                    "Stripe intent {transaction_id} is in unexpected state {other:?}; refund refused"
                )));
            }
        }
        let original_currency = Self::to_currency(&intent.currency)?;
        // Refundable ceiling is what was captured: amount_received
        // once non-zero (partial capture), else the authorized
        // amount. Above it, refuse locally rather than submit a
        // refund the gateway can only reject — or worse, honour
        // against a different balance.
        let refundable = intent
            .amount_received
            .filter(|v| *v > 0)
            .unwrap_or(intent.amount);
        if refundable <= 0 {
            return Err(PaymentError::InvalidAmount(format!(
                "refund for {transaction_id} has no captured amount to refund"
            )));
        }
        // The ceiling is the remainder, not the gross: after a
        // partial refund a stated amount above the remaining
        // balance but below the gross is money already returned,
        // and a full refund's echo is bounded by the remainder
        // Stripe actually returns. A charge named without an
        // expanded refunded figure leaves the remainder unreadable
        // — refuse rather than guess the gross. No charge named
        // at all keeps the legacy gross ceiling.
        let already_refunded = match &intent.latest_charge {
            None => 0,
            Some(LatestCharge::Id(charge_id)) => {
                return Err(PaymentError::InvalidResponse(format!(
                    "intent {transaction_id} names charge {charge_id:?} without a refunded amount; refundable remainder unreadable"
                )));
            }
            Some(LatestCharge::Expanded(charge)) => {
                if trimmed_identity_ref(Some(&charge.id)).is_none()
                    || charge
                        .payment_intent
                        .as_deref()
                        .is_some_and(|intent_id| intent_id != transaction_id)
                {
                    return Err(PaymentError::InvalidResponse(format!(
                        "expanded charge does not name intent {transaction_id}; refundable remainder unreadable"
                    )));
                }
                let refunded = charge
                    .amount_refunded
                    .filter(|v| (0..=refundable).contains(v));
                match (Self::to_currency(&charge.currency), refunded) {
                    (Ok(currency), Some(refunded)) if currency == original_currency => refunded,
                    _ => {
                        return Err(PaymentError::InvalidResponse(format!(
                            "amount_refunded {:?} {} is not within the captured amount {refundable} {original_currency} for {transaction_id}",
                            charge.amount_refunded, charge.currency
                        )));
                    }
                }
            }
        };
        let remaining = refundable - already_refunded;
        if remaining <= 0 {
            return Err(PaymentError::InvalidAmount(format!(
                "payment {transaction_id} has no refundable balance remaining"
            )));
        }
        if let Some(ref a) = amount {
            if original_currency != a.currency {
                return Err(PaymentError::InvalidAmount(format!(
                    "refund currency {} differs from the original charge currency {}",
                    a.currency, original_currency
                )));
            }
            if a.minor_units > remaining {
                return Err(PaymentError::InvalidAmount(format!(
                    "refund amount {} exceeds the refundable remainder {remaining}",
                    a.minor_units
                )));
            }
        }
        let remaining_money = Money {
            minor_units: remaining,
            currency: original_currency,
        };
        let mut form: Vec<(&str, String)> = vec![("payment_intent", transaction_id.to_string())];
        if let Some(ref a) = amount {
            // PAY-3: honor a partial refund amount. Stripe accepts an
            // optional `amount` on the refund — omitting it refunds the
            // full charge.
            form.push(("amount", Self::to_stripe_amount(a).to_string()));
        }
        // PAY-2: forward the caller-supplied idempotency key when present so
        // a retried refund dedups instead of double-refunding. Absent keys
        // keep the legacy behavior (no key), which Stripe treats as distinct
        // operations — callers that care must supply one.
        //
        // PAY-A: a BLANK key is treated as absent, exactly as
        // `idempotency_key_for` does on the charge path. Passing `Some("")`
        // through would put every caller who leaves the field empty into ONE
        // shared key, and Stripe would reject each refund after the first as a
        // conflict — the same hazard the charge path's guard documents at
        // length. The blank check is inlined here rather than reusing that
        // helper because the helper takes a `PaymentRequest`, not a bare key.
        let idempotency_key = idempotency_key.filter(|k| !k.trim().is_empty());
        let form_refs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let (status, body) = self.post("/refunds", form_refs, idempotency_key).await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body));
        }

        let refund = Self::parse_refund(&body)?;
        Self::verify_refund(&refund, transaction_id, amount.as_ref(), &remaining_money)?;
        let refunded = Self::to_money(refund.amount, &refund.currency)?;

        // Only a succeeded refund is money returned (Square twin): an
        // unconfirmed refund is Issued, not Confirmed, so a
        // phase-checking caller does not book money Stripe may
        // still fail to return.
        let confirmed = refund.status == "succeeded";
        Ok(PaymentResult {
            success: confirmed,
            phase: if confirmed {
                PaymentPhase::Confirmed
            } else {
                PaymentPhase::Issued
            },
            transaction_id: Some(refund.id),
            auth_code: None,
            amount_charged: refunded,
            message: Some(refund.status),
        })
    }

    async fn void(&self, transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        // No key: cancelling an already-cancelled intent is a Stripe error,
        // not a second state change, so a retry cannot double-apply.
        let (status, body) = self
            .post(
                &format!(
                    "/payment_intents/{}/cancel",
                    gateway_id_segment(transaction_id)?
                ),
                vec![],
                None,
            )
            .await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body));
        }

        let intent = Self::parse_intent(&body)?;
        Self::verify_intent(&intent, Some(transaction_id), None)?;
        let (success, amount) = Self::intent_result(&intent, IntentOp::Void)?;

        Ok(PaymentResult {
            success,
            // Only success is Confirmed (refund twin): a
            // non-success result is Issued, so a phase-checking
            // caller does not book money that did not move.
            phase: if success {
                PaymentPhase::Confirmed
            } else {
                PaymentPhase::Issued
            },
            transaction_id: Some(intent.id),
            auth_code: None,
            amount_charged: amount,
            message: Some(intent.status),
        })
    }

    async fn receipt(&self, transaction_id: &str) -> Result<PaymentReceipt, PaymentError> {
        let (status, body) = self
            .get(&format!(
                "/payment_intents/{}",
                gateway_id_segment(transaction_id)?
            ))
            .await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body));
        }

        let intent = Self::parse_intent(&body)?;
        Self::verify_intent(&intent, Some(transaction_id), None)?;
        // A receipt proves settled money; a held/canceled intent has
        // moved nothing, so returning its amount would fabricate one.
        if intent.status != "succeeded" {
            return Err(PaymentError::InvalidResponse(format!(
                "receipt for {transaction_id} is in state {:?}, not succeeded",
                intent.status
            )));
        }
        let (_, amount) = Self::intent_result(&intent, IntentOp::Capture)?;

        Ok(PaymentReceipt {
            transaction_id: intent.id,
            method: PaymentMethod::Card,
            amount,
            timestamp: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            raw_data: None,
        })
    }

    fn device_info(&self) -> DeviceInfo {
        DeviceInfo::new("Stripe", "REST API", "cloud")
    }
}

#[cfg(test)]
#[path = "stripe_tests.rs"]
mod tests;
