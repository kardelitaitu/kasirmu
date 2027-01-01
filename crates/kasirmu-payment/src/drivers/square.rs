/*
last audited 31-08-26 by TDD-Agent (round M; PAY-2 closed for charges, still open for refunds)
crate: kasirmu-payment | status: SAFE | lint: CLEAN
findings: PAY-2 FIXED for authorize — idempotency_key_for() now honors PaymentRequest.idempotency_key verbatim and falls back to a fresh Uuid::now_v7() only when it is absent or blank. Blank must not be sent as-is: Some("") would put every caller who leaves the field empty into ONE shared idempotency key, and Square would then reject every charge after the first as a duplicate. Verbatim (no charset sanitizing, no length clamp) because a clamp maps two distinct caller keys onto one, and a collision here silently drops a legitimate charge — a loud API rejection is the better failure. authorize is the only CreatePaymentRequest site, and sale() delegates through it, so all charges are covered. PAY-2 CLOSED for refunds 09-09-26: refund() now accepts a caller-supplied idempotency_key (honoured when present; fresh Uuid fallback when absent). PAY-3 CLOSED 09-09-26: full refund (None) now resolves the original charge amount via GET /payments/{id} instead of sending zero-amount USD. COR-31 CLOSED 09-09-26: HTTP client bounded (10s connect / 30s total) — safe because charges carry keys and refunds accept a caller-supplied key. PAY-5 CLOSED 09-09-26: CreatePaymentRequest now sends autocomplete: false — authorize is a two-phase hold (APPROVED), not an immediate capture; the default sale() authorize→capture lifecycle now works against the real API. currency hard-error on unknown codes good (PA-02)
next: none | perf: N/A
*/
//! Square payment processor — implements [`PaymentProcessor`] using the
//! Square REST API directly via `reqwest`.
//!
//! # Configuration
//!
//! The processor is constructed with an API key and a location ID. In
//! production the key should be set in the OS key-ring (see
//! `kasirmu_core::Keyring`); this driver provides a `new` constructor that
//! accepts an explicit key for that use case.

use async_trait::async_trait;
use std::fmt;

use foundation::identity::trimmed_identity_ref;
use foundation::{Currency, Money};
use kasirmu_hal::types::DeviceInfo;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde::Serialize;
use uuid::Uuid;

use crate::PaymentProcessor;
use crate::error::PaymentError;
use crate::processor::require_bounded_amount;
use crate::types::{PaymentMethod, PaymentPhase, PaymentReceipt, PaymentRequest, PaymentResult};

use super::gateway_id_segment;

/// Default base URL for the Square API.
const SQUARE_API_BASE: &str = "https://connect.squareup.com/v2";

/// A [`PaymentProcessor`] implementation backed by the Square REST API.
///
/// Supports card-not-present payments via the Square Payments API.
///
/// # Example
///
/// ```no_run
/// # use kasirmu_payment::drivers::square::SquarePaymentProcessor;
/// # use kasirmu_payment::PaymentProcessor;
/// # async fn example() -> Result<(), Box<dyn std::error::Error>> {
/// # let request = unimplemented!();
/// let proc = SquarePaymentProcessor::new("api_key", "location_id");
/// proc.sale(&request).await?;
/// # Ok(())
/// # }
/// ```
pub struct SquarePaymentProcessor {
    #[allow(dead_code)]
    api_key: String,
    location_id: String,
    /// Hardened gateway client; `None` when it could not be built, in
    /// which case calls refuse instead of falling back to a plain
    /// proxy-honouring, redirect-following client.
    client: Option<reqwest::Client>,
    /// Base URL for the Square API (configurable for testing).
    api_base: String,
}

impl fmt::Debug for SquarePaymentProcessor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SquarePaymentProcessor")
            .field("api_key", &"***")
            .field("location_id", &self.location_id)
            .field("client", &self.client)
            .field("api_base", &self.api_base)
            .finish()
    }
}

/// Request body for Square Create Payment.
#[derive(Serialize, Debug)]
struct CreatePaymentRequest {
    idempotency_key: String,
    amount_money: MoneyAmount,
    source_id: String,
    location_id: String,
    reference_id: Option<String>,
    note: Option<String>,
    /// PAY-5: `false` keeps authorize as a two-phase hold. Square defaults
    /// to `autocomplete: true` (authorize immediately captures), which
    /// would make the trait's authorize→capture model fail against the
    /// real API — capture on an already-completed payment errors. With
    /// `autocomplete: false` the payment returns APPROVED and capture's
    /// POST /payments/{id}/complete transitions it to COMPLETED.
    autocomplete: bool,
}

/// Request body for Square Refund.
#[derive(Serialize, Debug)]
struct CreateRefundRequest {
    idempotency_key: String,
    payment_id: String,
    amount_money: MoneyAmount,
}

/// Amount + currency used in Square API requests.
#[derive(Serialize, Debug)]
struct MoneyAmount {
    amount: i64,
    currency: String,
}

/// Minimal response fields we extract from the Square Payment JSON.
#[derive(serde::Deserialize, Debug, Clone)]
struct PaymentResponse {
    payment: PaymentData,
}

#[derive(serde::Deserialize, Debug, Clone)]
struct PaymentData {
    id: String,
    status: String,
    amount_money: MoneyAmountResponse,
    created_at: Option<String>,
    /// Money already returned by prior refunds, when Square echoes
    /// it; the refundable remainder is `amount_money` minus this.
    #[serde(default)]
    refunded_money: Option<MoneyAmountResponse>,
    /// Prior refund ids, when echoed. Naming refunds without a
    /// positive `refunded_money` leaves the remainder unreadable.
    #[serde(default)]
    refund_ids: Option<Vec<String>>,
}

/// Minimal refund response fields.
#[derive(serde::Deserialize, Debug, Clone)]
struct RefundResponse {
    refund: RefundData,
}

#[derive(serde::Deserialize, Debug, Clone)]
struct RefundData {
    id: String,
    status: String,
    amount_money: MoneyAmountResponse,
    /// The payment this refund belongs to, when Square echoes it;
    /// cross-checked only when present.
    #[serde(default)]
    payment_id: Option<String>,
}

#[derive(serde::Deserialize, Debug, Clone)]
struct MoneyAmountResponse {
    amount: i64,
    currency: String,
}

/// Square API error response body.
#[derive(serde::Deserialize, Debug)]
struct SquareErrorBody {
    errors: Vec<SquareErrorDetail>,
}

#[derive(serde::Deserialize, Debug)]
struct SquareErrorDetail {
    #[allow(dead_code)]
    code: Option<String>,
    detail: Option<String>,
}

/// Which operation a payment response answers — decides what counts as
/// success in [`SquarePaymentProcessor::payment_result`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaymentOp {
    Authorize,
    Capture,
    Void,
}

impl SquarePaymentProcessor {
    /// Create a new Square payment processor with the given API key and location ID.
    ///
    /// Requests are sent to the live Square API at `https://connect.squareup.com/v2`.
    pub fn new(api_key: &str, location_id: &str) -> Self {
        Self::new_with_endpoint(api_key, location_id, SQUARE_API_BASE)
    }

    /// Create a new Square payment processor with a custom API endpoint.
    ///
    /// This constructor is useful for integration tests where requests
    /// should be directed to a mock server (e.g. `wiremock`).
    pub fn new_with_endpoint(api_key: &str, location_id: &str, api_base: &str) -> Self {
        let mut headers = HeaderMap::new();
        let mut auth_value =
            HeaderValue::from_str(&format!("Bearer {api_key}")).unwrap_or_else(|e| {
                tracing::error!(error = %e, "invalid Square auth header — using placeholder");
                HeaderValue::from_static("Bearer placeholder")
            });
        auth_value.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth_value);
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        // COR-31 bounded (10s connect / 30s total; safe because
        // charges carry idempotency keys, PAY-2, and refunds accept a
        // caller-supplied key), no proxy, no redirects, fail-closed —
        // see `super::hardened_payment_client`.
        let client = super::hardened_payment_client(headers, "Square");

        Self {
            api_key: api_key.to_owned(),
            location_id: location_id.to_owned(),
            client,
            api_base: api_base.to_owned(),
        }
    }

    /// Convert a `Money` value to Square's amount-minor-units format.
    fn to_square_amount(amount: &Money) -> i64 {
        amount.minor_units
    }

    /// Convert a Square currency code (uppercase) to a [`foundation::Currency`].
    ///
    /// PA-02: unknown codes are a hard error, not a silent USD fallback —
    /// a malformed gateway currency would otherwise mislabel the recorded
    /// amount.
    fn to_currency(code: &str) -> Result<Currency, PaymentError> {
        code.parse::<Currency>()
            .map_err(|_| PaymentError::Network(format!("unknown gateway currency code: {code}")))
    }

    /// Convert Square amount + currency code to [`Money`], refusing
    /// amounts outside `1..=MAX_MINOR_UNITS`: capture/void/receipt
    /// carry no expected amount to cross-check, so the echoed figure
    /// is the booked one — a COMPLETED body echoing `i64::MAX` (or a
    /// negative amount) must not book as captured money.
    fn to_money(minor_units: i64, currency: &str) -> Result<Money, PaymentError> {
        if minor_units <= 0 || minor_units > foundation::money::MAX_MINOR_UNITS {
            return Err(PaymentError::InvalidResponse(format!(
                "gateway amount {minor_units} is outside 1..={} minor units",
                foundation::money::MAX_MINOR_UNITS
            )));
        }
        Ok(Money {
            minor_units,
            currency: Self::to_currency(currency)?,
        })
    }

    /// The hardened client, or a refusal when it could not be built.
    fn http(&self) -> Result<&reqwest::Client, PaymentError> {
        self.client
            .as_ref()
            .ok_or_else(|| PaymentError::Network("Square HTTP client unavailable".into()))
    }

    /// Perform an HTTP POST to the Square API and return (status, body).
    async fn post<T: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &T,
    ) -> Result<(u16, String), PaymentError> {
        let url = format!("{}{}", self.api_base, path);
        let resp = self
            .http()?
            .post(&url)
            .json(body)
            .send()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;

        let status = resp.status().as_u16();
        let body_text = resp
            .text()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;
        Ok((status, body_text))
    }

    /// Perform an HTTP GET to the Square API and return (status, body).
    async fn get(&self, path: &str) -> Result<(u16, String), PaymentError> {
        let url = format!("{}{}", self.api_base, path);
        let resp = self
            .http()?
            .get(&url)
            .send()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;

        let status = resp.status().as_u16();
        let body_text = resp
            .text()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;
        Ok((status, body_text))
    }

    /// Classify a Square error code into a specific PaymentError variant.
    fn classify_square_error(code: Option<&str>, detail: Option<&str>) -> PaymentError {
        let msg = detail.unwrap_or(code.unwrap_or("unknown")).to_string();
        match code {
            Some(c)
                if c == "CARD_DECLINED"
                    || c == "VERIFY_CVV_FAILURE"
                    || c == "VERIFY_AVS_FAILURE"
                    || c == "INVALID_EXPIRATION"
                    || c == "INVALID_CARD"
                    || c == "CARD_EXPIRED"
                    || c == "INVALID_PIN"
                    || c == "INVALID_ACCOUNT"
                    || c == "CARDHOLDER_VERIFICATION_REQUIRED" =>
            {
                PaymentError::Declined(msg)
            }
            Some(c)
                if c == "INVALID_LOCATION"
                    || c == "MISSING_REQUIRED_PARAMETER"
                    || c == "UNSUPPORTED_CARD_BRAND"
                    || c == "CARD_NOT_SUPPORTED"
                    || c == "UNSUPPORTED_ENTRY_METHOD" =>
            {
                PaymentError::InvalidCard(msg)
            }
            Some(c) if c == "DUPLICATE_CARD" || c == "IDEMPOTENCY_KEY_REUSED" => {
                PaymentError::Duplicate(msg)
            }
            Some(c) if c == "TIMEOUT" || c == "GATEWAY_TIMEOUT" => PaymentError::Timeout(30000),
            _ => PaymentError::Network(msg),
        }
    }

    /// Parse a Square API error response body into a [`PaymentError`].
    fn parse_error(status: u16, body: &str) -> PaymentError {
        if let Ok(err) = serde_json::from_str::<SquareErrorBody>(body) {
            let mut errors = err.errors;
            if errors.is_empty() {
                PaymentError::Network(format!("square_error: HTTP {status}"))
            } else {
                // Classify the most specific error from Square's error list
                let first = errors.remove(0);
                Self::classify_square_error(first.code.as_deref(), first.detail.as_deref())
            }
        } else {
            PaymentError::Network(format!("HTTP {status}: {body}"))
        }
    }

    /// Parse a successful Square response body into a [`PaymentData`].
    fn parse_payment(body: &str) -> Result<PaymentData, PaymentError> {
        let resp: PaymentResponse = serde_json::from_str(body).map_err(|e| {
            PaymentError::Network(format!("failed to parse Payment: {e} — body: {body}"))
        })?;
        Ok(resp.payment)
    }

    /// Map a Square refund body to a [`PaymentResult`].
    ///
    /// Square refunds start `PENDING` and may end `FAILED`, so a PENDING body is not
    /// a completed refund (`SQUARE-PENDING-REFUND-IS-SUCCESS-01`): reporting it as
    /// `success: true` booked money the gateway could still fail to return, with no
    /// reconciliation path. Only `COMPLETED`/`APPROVED` are success; anything else is
    /// an issued-but-unconfirmed result the caller must poll, and the raw status is
    /// carried in `message`.
    fn refund_result(refund: &RefundData) -> Result<PaymentResult, PaymentError> {
        let confirmed = matches!(refund.status.as_str(), "COMPLETED" | "APPROVED");
        let refund_amount =
            Self::to_money(refund.amount_money.amount, &refund.amount_money.currency)?;
        Ok(PaymentResult {
            success: confirmed,
            phase: if confirmed {
                PaymentPhase::Confirmed
            } else {
                PaymentPhase::Issued
            },
            transaction_id: Some(refund.id.clone()),
            auth_code: None,
            amount_charged: refund_amount,
            message: Some(refund.status.clone()),
        })
    }

    /// Cross-check a refund response against the refund requested.
    ///
    /// The response used to be trusted on status alone: a body
    /// refunding a different amount or currency, naming another
    /// payment, or carrying an unrecognised status still booked as
    /// success. The requested amount is always known here — a full
    /// refund resolves the original charge amount first — so the
    /// echo must match it exactly.
    fn verify_refund(
        refund: &RefundData,
        transaction_id: &str,
        expected_amount: &Money,
    ) -> Result<(), PaymentError> {
        if refund.id.trim().is_empty() {
            return Err(PaymentError::InvalidResponse(
                "refund response carries no refund id".into(),
            ));
        }
        if let Some(payment_id) = refund.payment_id.as_deref()
            && payment_id != transaction_id
        {
            return Err(PaymentError::InvalidResponse(format!(
                "refund response is for payment {payment_id}, not {transaction_id}"
            )));
        }
        match refund.status.as_str() {
            "PENDING" | "COMPLETED" | "APPROVED" | "FAILED" | "REJECTED" => {}
            other => {
                return Err(PaymentError::InvalidResponse(format!(
                    "refund for {transaction_id} is in unexpected state {other:?}"
                )));
            }
        }
        let currency = Self::to_currency(&refund.amount_money.currency)?;
        if refund.amount_money.amount != expected_amount.minor_units
            || currency != expected_amount.currency
        {
            return Err(PaymentError::InvalidResponse(format!(
                "refund amount {} {} differs from requested {} {}",
                refund.amount_money.amount,
                currency,
                expected_amount.minor_units,
                expected_amount.currency
            )));
        }
        Ok(())
    }

    /// Parse a successful Square response body into a [`RefundData`].
    fn parse_refund(body: &str) -> Result<RefundData, PaymentError> {
        let resp: RefundResponse = serde_json::from_str(body).map_err(|e| {
            PaymentError::Network(format!("failed to parse Refund: {e} — body: {body}"))
        })?;
        Ok(resp.refund)
    }

    /// Derive the Square `idempotency_key` for a charge request.
    ///
    /// PAY-2: honor [`PaymentRequest::idempotency_key`] so that a retried
    /// charge resolves to the same Square payment instead of being taken
    /// twice. This used to mint a fresh `Uuid::now_v7()` on every call, which
    /// meant Square's own duplicate protection could never fire — the caller
    /// had supplied a key and the driver threw it away.
    ///
    /// The value is passed through verbatim. Square's key is free-form, so
    /// there is no charset to sanitize into (unlike Midtrans), and clamping
    /// the length would map two distinct caller keys onto one — a collision
    /// on this path silently drops a legitimate charge as a "duplicate",
    /// which is worse than a loud API rejection.
    fn idempotency_key_for(request: &PaymentRequest) -> String {
        match request.idempotency_key.as_deref() {
            // Blank counts as absent, not as a key. `Some("")` sent verbatim
            // would park every caller who leaves the field empty in one
            // shared idempotency key, and Square would reject every charge
            // after the first as a duplicate.
            Some(key) if !key.trim().is_empty() => key.to_owned(),
            _ => Uuid::now_v7().to_string(),
        }
    }

    /// Cross-check a payment response against the request it answers.
    ///
    /// Mirrors the QRIS charge cross-check: a response for another
    /// payment, or echoing a different amount/currency than requested,
    /// must not report success.
    fn verify_payment(
        payment: &PaymentData,
        expected_id: Option<&str>,
        expected_amount: Option<&Money>,
    ) -> Result<(), PaymentError> {
        // A response naming no payment cannot be captured, voided, or
        // reconciled — the refund cross-check already refuses this
        // shape; authorize (no expected id) reported it as success.
        if trimmed_identity_ref(Some(&payment.id)).is_none() {
            return Err(PaymentError::InvalidResponse(
                "payment response carries no payment id".into(),
            ));
        }
        if let Some(id) = expected_id
            && payment.id != id
        {
            return Err(PaymentError::InvalidResponse(format!(
                "response is for payment {}, not {id}",
                payment.id
            )));
        }
        if let Some(expected) = expected_amount {
            let currency = Self::to_currency(&payment.amount_money.currency)?;
            if payment.amount_money.amount != expected.minor_units || currency != expected.currency
            {
                return Err(PaymentError::InvalidResponse(format!(
                    "payment amount {} {} differs from requested {} {}",
                    payment.amount_money.amount, currency, expected.minor_units, expected.currency
                )));
            }
        }
        Ok(())
    }

    /// Extract success status and amount from payment data.
    ///
    /// Success is operation-specific: one shared predicate
    /// (`COMPLETED | APPROVED`) made a successful cancel (`CANCELED`)
    /// report `success: false` and a capture still `APPROVED` report
    /// `success: true` — booked as captured while only authorized.
    /// Authorize succeeds on the hold (`APPROVED`, or already
    /// `COMPLETED`); capture only on `COMPLETED`; void only on `CANCELED`.
    fn payment_result(data: &PaymentData, op: PaymentOp) -> Result<(bool, Money), PaymentError> {
        let success = match op {
            PaymentOp::Authorize => data.status == "COMPLETED" || data.status == "APPROVED",
            PaymentOp::Capture => data.status == "COMPLETED",
            PaymentOp::Void => data.status == "CANCELED",
        };
        let amount = Self::to_money(data.amount_money.amount, &data.amount_money.currency)?;
        Ok((success, amount))
    }
}

#[async_trait]
impl PaymentProcessor for SquarePaymentProcessor {
    async fn authorize(&self, request: &PaymentRequest) -> Result<PaymentResult, PaymentError> {
        require_bounded_amount(&request.amount, "charge")?;
        let currency_str = String::from_utf8_lossy(&request.amount.currency.0).into_owned();
        let body = CreatePaymentRequest {
            idempotency_key: Self::idempotency_key_for(request),
            amount_money: MoneyAmount {
                amount: Self::to_square_amount(&request.amount),
                currency: currency_str,
            },
            source_id: "EXTERNAL".to_string(),
            location_id: self.location_id.clone(),
            reference_id: request.reference.clone(),
            note: request.description.clone(),
            // PAY-5: two-phase authorize — hold only, capture later.
            autocomplete: false,
        };

        let (status, body_text) = self.post("/payments", &body).await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body_text));
        }

        let payment = Self::parse_payment(&body_text)?;
        Self::verify_payment(&payment, None, Some(&request.amount))?;
        let (success, amount) = Self::payment_result(&payment, PaymentOp::Authorize)?;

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
            transaction_id: Some(payment.id),
            auth_code: None,
            amount_charged: amount,
            message: Some(payment.status),
        })
    }

    async fn capture(&self, transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        let path = format!("/payments/{}/complete", gateway_id_segment(transaction_id)?);
        let (status, body_text) = self.post(&path, &serde_json::json!({})).await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body_text));
        }

        let payment = Self::parse_payment(&body_text)?;
        Self::verify_payment(&payment, Some(transaction_id), None)?;
        let (success, amount) = Self::payment_result(&payment, PaymentOp::Capture)?;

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
            transaction_id: Some(payment.id),
            auth_code: None,
            amount_charged: amount,
            message: Some(payment.status),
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
        // PAY-3: Square's Refund API requires an amount_money, so a full
        // refund (None) must resolve the original charge amount from the
        // payment record instead of sending a zero-amount refund. The
        // original is now fetched for partial refunds too: the refund
        // amount is bare minor units, so a currency differing from the
        // charge would refund the wrong value — refuse the mismatch
        // before submitting.
        let (status, body_text) = self
            .get(&format!(
                "/payments/{}",
                gateway_id_segment(transaction_id)?
            ))
            .await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body_text));
        }
        let payment = Self::parse_payment(&body_text)?;
        if payment.id != transaction_id {
            return Err(PaymentError::InvalidResponse(format!(
                "refund lookup returned payment {} for {transaction_id}",
                payment.id
            )));
        }
        // State guard (QRIS twin): only a COMPLETED payment holds
        // captured money a refund can return. An APPROVED hold (or
        // a CANCELED / FAILED payment) submitted for refund relies
        // on the gateway to reject money that was never captured.
        // Refuse locally, before submitting.
        match payment.status.as_str() {
            "COMPLETED" => {}
            "CANCELED" | "FAILED" => {
                return Err(PaymentError::Declined(format!(
                    "Square payment {transaction_id} is {}; refund refused",
                    payment.status
                )));
            }
            "APPROVED" | "PENDING" => {
                return Err(PaymentError::InvalidResponse(format!(
                    "Square payment {transaction_id} is not yet captured ({}); refund refused",
                    payment.status
                )));
            }
            other => {
                return Err(PaymentError::InvalidResponse(format!(
                    "Square payment {transaction_id} is in unexpected state {other:?}; refund refused"
                )));
            }
        }
        let original = Self::to_money(payment.amount_money.amount, &payment.amount_money.currency)?;
        // The refundable ceiling is the remainder, not the gross:
        // after a partial refund a full refund (None) must submit
        // gross minus `refunded_money` (the Stripe twin refunds the
        // remaining balance), and a stated amount above the
        // remainder but below the gross is money already returned.
        // Refund ids without a positive refunded figure leave the
        // remainder unreadable — refuse rather than guess gross.
        let refunded = match &payment.refunded_money {
            Some(r) => {
                let currency = Self::to_currency(&r.currency)?;
                if currency != original.currency || !(0..=original.minor_units).contains(&r.amount)
                {
                    return Err(PaymentError::InvalidResponse(format!(
                        "refunded_money {} {} is not within the original charge {} {} for {transaction_id}",
                        r.amount, currency, original.minor_units, original.currency
                    )));
                }
                r.amount
            }
            None => 0,
        };
        if payment
            .refund_ids
            .as_deref()
            .is_some_and(|ids| !ids.is_empty())
            && refunded == 0
        {
            return Err(PaymentError::InvalidResponse(format!(
                "payment {transaction_id} names prior refunds without a refunded amount; refundable remainder unreadable"
            )));
        }
        let remaining = original.minor_units - refunded;
        if remaining <= 0 {
            return Err(PaymentError::InvalidAmount(format!(
                "payment {transaction_id} has no refundable balance remaining"
            )));
        }
        let charged_amount = match amount {
            Some(a) => {
                if a.currency != original.currency {
                    return Err(PaymentError::InvalidAmount(format!(
                        "refund currency {} differs from the original charge currency {}",
                        a.currency, original.currency
                    )));
                }
                if a.minor_units > remaining {
                    return Err(PaymentError::InvalidAmount(format!(
                        "refund amount {} exceeds the refundable remainder {remaining}",
                        a.minor_units
                    )));
                }
                a
            }
            None => Money {
                minor_units: remaining,
                currency: original.currency,
            },
        };
        require_bounded_amount(&charged_amount, "refund")?;
        let currency_str = String::from_utf8_lossy(&charged_amount.currency.0).into_owned();
        // PAY-2: honor the caller-supplied idempotency key so a retried
        // refund resolves to the same Square refund instead of refunding
        // twice. Fresh UUID fallback for legacy callers (no dedup).
        let key = match idempotency_key {
            Some(k) if !k.trim().is_empty() => k.to_owned(),
            _ => Uuid::now_v7().to_string(),
        };
        let body = CreateRefundRequest {
            idempotency_key: key,
            payment_id: transaction_id.to_string(),
            amount_money: MoneyAmount {
                amount: Self::to_square_amount(&charged_amount),
                currency: currency_str,
            },
        };

        let (status, body_text) = self.post("/refunds", &body).await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body_text));
        }

        let refund = Self::parse_refund(&body_text)?;
        Self::verify_refund(&refund, transaction_id, &charged_amount)?;
        Self::refund_result(&refund)
    }

    async fn void(&self, transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        let path = format!("/payments/{}/cancel", gateway_id_segment(transaction_id)?);
        let (status, body_text) = self.post(&path, &serde_json::json!({})).await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body_text));
        }

        let payment = Self::parse_payment(&body_text)?;
        Self::verify_payment(&payment, Some(transaction_id), None)?;
        let (success, amount) = Self::payment_result(&payment, PaymentOp::Void)?;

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
            transaction_id: Some(payment.id),
            auth_code: None,
            amount_charged: amount,
            message: Some(payment.status),
        })
    }

    async fn receipt(&self, transaction_id: &str) -> Result<PaymentReceipt, PaymentError> {
        let path = format!("/payments/{}", gateway_id_segment(transaction_id)?);
        let (status, body_text) = self.get(&path).await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &body_text));
        }

        let payment = Self::parse_payment(&body_text)?;
        Self::verify_payment(&payment, Some(transaction_id), None)?;
        // A receipt proves settled money; an APPROVED hold has moved
        // nothing, so returning its amount would fabricate one.
        if payment.status != "COMPLETED" {
            return Err(PaymentError::InvalidResponse(format!(
                "receipt for {transaction_id} is in state {:?}, not COMPLETED",
                payment.status
            )));
        }
        let (_, amount) = Self::payment_result(&payment, PaymentOp::Capture)?;

        Ok(PaymentReceipt {
            transaction_id: payment.id,
            method: PaymentMethod::Card,
            amount,
            timestamp: payment.created_at.unwrap_or_else(|| {
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
            }),
            raw_data: None,
        })
    }

    fn device_info(&self) -> DeviceInfo {
        DeviceInfo::new("Square", "Square API", "cloud")
    }
}

#[cfg(test)]
#[path = "square_tests.rs"]
mod tests;
