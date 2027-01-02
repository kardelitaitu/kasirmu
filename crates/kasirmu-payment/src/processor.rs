/*
last audited 25-07-26 by RSA-Agent; PAY-2 refund key added 09-09-26 (agent-2-cargo)
crate: kasirmu-payment | status: SAFE | lint: CLEAN
findings: async_trait Send+Sync; default sale() composes authorize->capture correctly (returns declined result, propagates infra errors); lifecycle doc sound. PAY-2 CLOSED for refunds 09-09-26: refund() now takes idempotency_key: Option<&str>, giving callers a dedup handle on retries (all drivers honor it when present; fresh fallback when absent).
next: none | perf: N/A
*/
//! [`PaymentProcessor`] trait — the interface every payment gateway
//! (Stripe, Square, EMV terminal) implements.
//!
//! # Lifecycle
//!
//! ```text
//! authorize(request)
//!     │
//!     ▼
//!   success? ──no──→ void(authorization)
//!     │
//!    yes
//!     │
//!     ▼
//!   capture(transaction_id)
//!     │
//!     ▼
//!   success? ──no──→ (manual reconciliation)
//!     │
//!    yes
//!     │
//!     ▼
//!   refund(transaction_id, amount)  ←── optional later
//! ```

use async_trait::async_trait;

use crate::error::PaymentError;
use crate::types::{PaymentReceipt, PaymentRequest, PaymentResult};
use kasirmu_hal::types::DeviceInfo;

/// Refuse an amount outside `1..=MAX_MINOR_UNITS`, or carrying
/// non-canonical currency bytes, before any gateway call.
///
/// A gateway charge/refund of zero or less is never legitimate — a free
/// sale does not go through a processor at all (the one production
/// caller, the cloud QRIS endpoint, already rejects `amount_minor <= 0`
/// at its own boundary). Positivity alone let `i64::MAX` through: an
/// amount no ledger row may carry (the house ingest ceiling,
/// `foundation::money::MAX_MINOR_UNITS`) must become a local refusal,
/// not a gateway round-trip whose echo then books an
/// overflow-adjacent figure. Stripe grew this ceiling first; Square
/// and QRIS kept the positivity-only twin and sent/booked
/// over-ceiling amounts. Every driver runs this first, mock
/// included, so tests cannot mask what production refuses.
///
/// The currency must be canonical (uppercase ISO-4217 alpha-3) for
/// the same reason: `Currency` bytes are pub, so a caller can mint
/// `Currency(*b"usd")` -- or garbage -- bypassing `FromStr`, the
/// shape foundation's `Serialize` guards canonical-or-refuse. The
/// drivers send the raw bytes and cross-check the gateway echo
/// against the raw request, so a lowercase code reaches Stripe,
/// creates the intent/hold, and only then fails verify against the
/// canonical echo -- a live hold behind an error -- while garbage
/// bytes draw a gateway invalid-request that classifies `Transient`
/// and invites keyed retry / fallback advance. Refusing here is a
/// terminal `InvalidAmount` before any money moves.
pub(crate) fn require_bounded_amount(
    amount: &foundation::Money,
    operation: &str,
) -> Result<(), PaymentError> {
    let canonical = std::str::from_utf8(&amount.currency.0)
        .ok()
        .and_then(|raw| raw.parse::<foundation::Currency>().ok());
    if canonical != Some(amount.currency) {
        return Err(PaymentError::InvalidAmount(format!(
            "{operation} currency bytes {:?} are not a canonical ISO-4217 code",
            String::from_utf8_lossy(&amount.currency.0)
        )));
    }
    if amount.minor_units <= 0 || amount.minor_units > foundation::money::MAX_MINOR_UNITS {
        return Err(PaymentError::InvalidAmount(format!(
            "{operation} amount must be between 1 and {} {} minor units, got {}",
            foundation::money::MAX_MINOR_UNITS,
            amount.currency,
            amount.minor_units
        )));
    }
    Ok(())
}

/// Read a gateway key from the environment, refusing absent or blank.
///
/// A blank-but-set variable used to construct a live driver that sent an
/// empty credential and failed at the gateway as an auth error, far from
/// the misconfiguration. Every from-env door runs this so the refusal
/// names the variable at construction time.
pub(crate) fn require_env_key(name: &str, value: Option<String>) -> Result<String, PaymentError> {
    match value {
        Some(key) if !key.trim().is_empty() => Ok(key),
        _ => Err(PaymentError::Network(format!("{name} not set"))),
    }
}

/// A processor that can authorize, capture, refund, and void payments.
///
/// Every method is async so that network calls or hardware I/O never
/// block the main thread.
#[async_trait]
pub trait PaymentProcessor: Send + Sync {
    /// Authorize a payment (hold funds without capturing them yet).
    ///
    /// Returns a [`PaymentResult`] with a `transaction_id` on success.
    /// A `request.amount` outside `1..=MAX_MINOR_UNITS`, or carrying
    /// non-canonical currency bytes, is refused locally with
    /// [`PaymentError::InvalidAmount`] before any gateway call.
    async fn authorize(&self, request: &PaymentRequest) -> Result<PaymentResult, PaymentError>;

    /// Capture an authorized payment that was previously held.
    ///
    /// `transaction_id` is the value returned by [`authorize`](Self::authorize).
    ///
    /// # Why there is no `idempotency_key`, and what that costs a caller
    ///
    /// Unlike [`refund`](Self::refund), this method takes **no key**, so a driver
    /// has nothing the gateway could deduplicate on. The consequence is the same
    /// one `refund`'s doc names — *"a timeout+retry may double the refund"* — and
    /// here it is **a double capture**: a capture that committed server-side but
    /// timed out before the answer arrived will be applied a second time if the
    /// caller retries.
    ///
    /// Two things follow, and they are the reason this paragraph exists rather
    /// than the parameter:
    ///
    /// * **`ResilientProcessor` treats this method as single-shot**
    ///   (`resilience.rs`, `RetryPolicy::SingleShot`). It does NOT consume its
    ///   retry budget here, because retrying would risk the second capture. That
    ///   is a deliberate REDUCTION of the decorator's behaviour, not an oversight.
    /// * **A caller that must retry has to make that safe itself** — by
    ///   reconciling on a status query before re-issuing, the way the QRIS charge
    ///   path reconciles a quiet terminal. Adding a key parameter is design doc §9
    ///   item 5, an open question; until it is taken, this doc is the contract.
    async fn capture(&self, transaction_id: &str) -> Result<PaymentResult, PaymentError>;

    /// Whether this driver's [`sale`](Self::sale) reaches the gateway as ONE
    /// keyed request.
    ///
    /// The default is `false`, and the reason is the default `sale` composition:
    /// `authorize` then `capture`, where `capture` takes no key. A retry of that
    /// composition re-issues an unkeyed capture — the exact double-capture
    /// [`capture`](Self::capture) is single-shot for. `ResilientProcessor` therefore
    /// only spends the retry budget on `sale` when the driver says the whole sale
    /// travels under one idempotency key and the gateway dedupes it.
    ///
    /// Overridden by drivers whose `sale` is a single gateway call carrying the
    /// request's key (QRIS: one charge keyed by the order id).
    fn sale_is_keyed(&self) -> bool {
        false
    }

    /// Execute an immediate sale (authorize + capture in one call).
    ///
    /// The default implementation calls [`authorize`](Self::authorize) followed
    /// by [`capture`](Self::capture) with the returned transaction ID.
    async fn sale(&self, request: &PaymentRequest) -> Result<PaymentResult, PaymentError> {
        require_bounded_amount(&request.amount, "sale")?;
        let auth = self.authorize(request).await?;
        if !auth.success {
            return Ok(auth);
        }
        if let Some(ref txn_id) = auth.transaction_id {
            self.capture(txn_id).await
        } else {
            // Success without a transaction id leaves nothing to capture
            // and no handle to reconcile on. Returning the authorize
            // result would book a completed sale on a hold that may not
            // exist.
            Err(PaymentError::InvalidResponse(
                "authorize reported success without a transaction id; sale cannot capture".into(),
            ))
        }
    }

    /// Refund a previously captured payment.
    ///
    /// If `amount` is `None` the full amount is refunded. An amount
    /// outside `1..=MAX_MINOR_UNITS`, carrying non-canonical currency
    /// bytes, or one whose currency differs
    /// from the original charge, is refused with [`PaymentError::InvalidAmount`]
    /// before the refund is submitted — gateways interpret the bare
    /// minor units in the charge currency, so a mismatched currency
    /// would refund the wrong value.
    ///
    /// When `idempotency_key` is `Some`, the gateway uses it to deduplicate
    /// retries — the same key with the same body produces the same result
    /// rather than a second refund. Callers MUST supply a unique key per
    /// distinct refund operation (e.g. `"{sale_id}:{refund_counter}"`).
    /// When `None` (legacy callers), the driver generates a fresh key per
    /// call, which provides no deduplication — a timeout+retry may double
    /// the refund.
    async fn refund(
        &self,
        transaction_id: &str,
        amount: Option<foundation::Money>,
        idempotency_key: Option<&str>,
    ) -> Result<PaymentResult, PaymentError>;

    /// Void / reverse a pending authorization (before capture).
    ///
    /// Takes no key, for the same reason [`capture`](Self::capture) does not, and
    /// carries the same cost: a void that committed server-side and timed out is
    /// applied again on a retry. [`ResilientProcessor`](crate::ResilientProcessor)
    /// therefore treats it as single-shot as well.
    ///
    /// Note this is the *payment-crate* `void`. The card-terminal trait's void
    /// (`kasirmu_hal::EdcTerminal::void`) is a different method on a different
    /// device class and has its own contract.
    async fn void(&self, transaction_id: &str) -> Result<PaymentResult, PaymentError>;

    /// Return a receipt for a completed transaction.
    async fn receipt(&self, transaction_id: &str) -> Result<PaymentReceipt, PaymentError>;

    /// Static device / processor identity (used in logs and the setup wizard).
    fn device_info(&self) -> DeviceInfo;
}

#[cfg(test)]
#[path = "processor_tests.rs"]
mod tests;
