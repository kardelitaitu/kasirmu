//! Midtrans QRIS transaction notifications: the ledger-resolving settlement
//! path, which settles a sale from the `midtrans_transactions` ledger rather
//! than the `gateway_reference` JOIN the Stripe/Square arms use. Carries the
//! deliberately strict notification shape, its constant-time signature
//! verifier, the fail-closed amount parser and the handler itself — moved
//! verbatim out of `webhooks` by the 2026-09-15 split, which leaves the
//! router, the Stripe/Square handlers, the subscription lifecycle and the two
//! shared payment helpers in the parent.
//!
//! Only `midtrans_webhook_handler` is named by the parent, so it and
//! `midtrans_gross_to_minor` are `pub(super)` and nothing is re-exported: the
//! router reaches the handler through the parent's `use`, and the parser
//! through the parent's `#[cfg(test)]` import from `webhooks_tests.rs`.
//!
//! Invariant carried with the code: `gross_amount` stays a STRING, and a
//! settlement whose signed amount disagrees with its ledger row is recorded
//! as `amount_mismatch` and never finalized.

use axum::extract::State;
use axum::http::StatusCode;
use sha2::{Digest, Sha512};

use crate::CloudServerState;
use crate::midtrans_ledger::{LedgerDb, LedgerEntry};

use super::enqueue_finalize_sale;

/// Midtrans transaction notification (QRIS). Field shapes follow the
/// Core-API notification body; `gross_amount` is a STRING exactly as
/// Midtrans signs it ("15000.00") — deserializing it as a number would
/// re-canonicalize away the trailing zeros and break the signature, so the
/// type is deliberately strict (a numeric body fails with 400, and no
/// settlement can ride a malformed notification into `finalize_sale`).
#[derive(serde::Deserialize)]
pub(super) struct MidtransNotification {
    /// Our ledger primary key (derived by the driver from the caller's
    /// idempotency key or a UUIDv7 tail).
    order_id: String,
    /// Gateway transaction id (recorded, not needed for routing).
    #[allow(dead_code)]
    transaction_id: Option<String>,
    /// Lifecycle status: `pending`, `authorize`, `capture`, `settlement`,
    /// `expire`, `cancel`, `refund`, `partial_refund`, `chargeback`,
    /// `partial_chargeback`, `void`.
    transaction_status: String,
    /// Numeric status code as sent (part of the signed preimage). The
    /// wire name is `status_code`; this struct previously read a
    /// `transaction_status_code` field Midtrans never sends, so genuine
    /// settlements verified against an empty code and 401'd.
    #[serde(default)]
    status_code: Option<String>,
    /// Fraud screening verdict (`accept` / `challenge` / `deny`) on
    /// capture notifications. Unsigned, so it can only ever *withhold*
    /// settlement, never grant it.
    #[serde(default)]
    fraud_status: Option<String>,
    /// Signed amount string, verbatim (part of the signed preimage).
    #[serde(default)]
    gross_amount: Option<String>,
    /// Currency (QRIS: IDR).
    #[allow(dead_code)]
    #[serde(default)]
    currency: Option<String>,
    /// Hex SHA512 signature to verify.
    #[serde(default)]
    signature_key: Option<String>,
    /// Declared signature scheme; anything but `sha512` is unverifiable.
    #[allow(dead_code)]
    #[serde(default)]
    signature_type: Option<String>,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for MidtransNotification {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MidtransNotification")
            .field("order_id", &self.order_id)
            .field("transaction_id", &self.transaction_id)
            .field("transaction_status", &self.transaction_status)
            .field("status_code", &self.status_code)
            .field("fraud_status", &self.fraud_status)
            .field("gross_amount", &self.gross_amount)
            .field("currency", &self.currency)
            .field("signature_key", &"<redacted>")
            .field("signature_type", &self.signature_type)
            .finish()
    }
}

/// Verify a Midtrans notification signature:
/// `SHA512(order_id + status_code + gross_amount + server_key)` hex.
///
/// NOTE the deliberate difference from Stripe/Square: the preimage is the
/// CONCATENATED FIELDS, not the raw body, and the scheme is a bare digest —
/// the server key is folded into the preimage rather than used as an HMAC
/// key. Do not copy the sibling verifiers' shape. Constant time is still
/// required (CS-1 discipline): decode the provided hex and fold-compare the
/// raw digest bytes; the hex decode doubles as format validation.
fn verify_midtrans_signature(
    order_id: &str,
    status_code: &str,
    gross_amount: &str,
    server_key: &str,
    provided_hex: &str,
) -> bool {
    let mut digest = Sha512::new();
    digest.update(order_id.as_bytes());
    digest.update(status_code.as_bytes());
    digest.update(gross_amount.as_bytes());
    digest.update(server_key.as_bytes());
    let expected = digest.finalize();

    let Ok(provided) = hex::decode(provided_hex.trim()) else {
        return false;
    };
    if provided.len() != expected.len() {
        return false;
    }
    let mut acc: u8 = 0;
    for (a, b) in expected.iter().zip(provided.iter()) {
        acc |= a ^ b;
    }
    acc == 0
}

/// Parse a Midtrans amount string into IDR minor units (exp-0, whole
/// Rupiah — the PAY-1 convention the driver settled on). Accepts `"15000"`,
/// `"15000.00"`; REJECTS non-zero fractions and malformed input rather than
/// zeroing them (the old PAY-1 bug class).
pub(super) fn midtrans_gross_to_minor(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    match raw.split_once('.') {
        Some((int, frac)) => {
            if frac != "00" {
                return None;
            }
            int.parse::<i64>().ok()
        }
        None => raw.parse::<i64>().ok(),
    }
}

/// `POST /api/webhooks/midtrans` — settlement notification for a QRIS
/// charge issued through `payment_api`.
///
/// Resolution goes through the `midtrans_transactions` ledger, NOT the
/// `gateway_reference` JOIN the Stripe/Square arms use: a customer can pay
/// seconds after the QR renders, long before the device's sync push lands
/// `payments`/`sales` in the cloud. The ledger was written at ISSUE time, so
/// settlement resolves even on the first notification after a fast scan.
///
/// Failure policy (deliberate, recorded in the work order): signature
/// failures answer 401 (stop retries, alert); unknown-but-genuine
/// signatures answer 200 `ignored` (verified payload for an order never
/// issued here — stale pruned row or environment leak; nothing settleable
/// exists, and 5xx would only invite notification hammering).
pub(super) async fn midtrans_webhook_handler(
    State(state): State<CloudServerState>,
    body_bytes: axum::body::Bytes,
) -> Result<axum::Json<serde_json::Value>, (StatusCode, String)> {
    let server_key = state.midtrans_server_key.as_deref().ok_or((
        StatusCode::INTERNAL_SERVER_ERROR,
        "MIDTRANS_SERVER_KEY not configured".into(),
    ))?;

    let event = parse_and_verify_midtrans_notification(server_key, &body_bytes)?;
    let status_code = event.status_code.as_deref().unwrap_or("");

    let ledger = LedgerDb {
        db: state.db.clone(),
        pg: state.pg.clone(),
    };
    let entry = ledger
        .lookup(&event.order_id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let Some(entry) = entry else {
        tracing::info!(
            order_id = %event.order_id,
            transaction_status = %event.transaction_status,
            "midtrans webhook: verified but no ledger row — ignored"
        );
        return Ok(axum::Json(serde_json::json!({
            "status": "ignored", "reason": "unmatched_order_id",
        })));
    };

    let status = event.transaction_status.to_ascii_lowercase();
    // `transaction_status` is unsigned: anyone holding one genuine
    // notification can flip it. Settlement therefore also requires the
    // SIGNED status_code to be "200" (a pending notification carries
    // "201" in the signed preimage) and no fraud hold. A settle-shaped
    // status failing either check is ignored without touching the
    // ledger, so a later genuine settlement still lands.
    let settle_like = is_settle_like(&event, &status, status_code);
    if is_settlement_status(&status) && !settle_like {
        tracing::warn!(
            order_id = %event.order_id,
            transaction_status = %status,
            status_code,
            fraud_status = ?event.fraud_status,
            "midtrans settle-shaped notification without signed 200/fraud-accept — ignored"
        );
        return Ok(axum::Json(serde_json::json!({
            "status": "ignored", "reason": "status_code_not_settled",
            "order_id": event.order_id,
        })));
    }

    // The mirror image: `refund`/`partial_refund`/`chargeback`/
    // `partial_chargeback`/`void` are TERMINAL
    // once recorded, so the unsigned status must not mint them from a
    // notification whose
    // SIGNED code says something else. A genuine pending (201) or
    // expire (203) notification flipped to `refund` would otherwise
    // poison the ledger and the later genuine settlement would be
    // answered already-processed without finalizing. Genuine
    // money-back notifications carry signed code "200"; anything else
    // is ignored without touching the ledger. (A flipped copy of the
    // settlement notification itself is indistinguishable — same
    // signed fields — and stays the named fail-closed residual.)
    if (status == "refund"
        || status == "partial_refund"
        || status == "chargeback"
        || status == "partial_chargeback"
        || status == "void")
        && status_code != "200"
    {
        tracing::warn!(
            order_id = %event.order_id,
            transaction_status = %status,
            status_code,
            "midtrans money-back status without signed 200 — ignored"
        );
        return Ok(axum::Json(serde_json::json!({
            "status": "ignored", "reason": "money_back_not_signed",
            "order_id": event.order_id,
        })));
    }

    if settle_like {
        // Amount policy (fail closed): a settlement whose signed amount
        // disagrees with what we asked to charge is an incident, not a
        // rounding debate — record it and DO NOT finalize.
        //
        // **The equality is safe against a NEGATIVE signed amount, and the reason
        // is in another file.** `midtrans_gross_to_minor` does not reject a leading
        // minus — `i64::from_str` accepts it, so `"-15000"` parses to `Some(-15000)`
        // (`webhooks_tests.rs`, `midtrans_gross_parse_edges`). It cannot match here
        // because a ledger row's `amount_minor` is always POSITIVE: the only
        // production writer rejects `amount_minor <= 0` before recording
        // (`payment_api.rs:216`). So the guarantee is the conjunction of that guard
        // and this comparison, not the parser's contract.
        //
        // Worth knowing before anyone 'simplifies' either half. Comparing absolute
        // values, or relaxing the `<= 0` check to a `== 0` check, would open a path
        // where a negative signed amount matches a positive charge and a
        // disagreement is recorded as a settlement.
        let minor_ok = signed_amount_matches_ledger(&event, &entry);
        if !minor_ok {
            tracing::error!(
                order_id = %event.order_id,
                tenant_id = %entry.tenant_id,
                sale_id = %entry.sale_id,
                expected_minor = entry.amount_minor,
                received = ?event.gross_amount,
                "MIDTRANS AMOUNT MISMATCH — settlement NOT enqueued; reconcile manually"
            );
            ledger
                .mark_status(&event.order_id, &entry.tenant_id, "amount_mismatch")
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            return Ok(axum::Json(serde_json::json!({
                "status": "recorded", "reason": "amount_mismatch",
            })));
        }
        if is_terminal_ledger_status(&entry.status) {
            if entry.status == "refund"
                || entry.status == "partial_refund"
                || entry.status == "chargeback"
                || entry.status == "partial_chargeback"
                || entry.status == "void"
            {
                // Out-of-order money-back: the payment was returned before
                // this settlement notification arrived. Never finalize;
                // the ledger row stays as the reconciliation record.
                tracing::error!(
                    order_id = %event.order_id,
                    ledger_status = %entry.status,
                    "midtrans: settlement notification after money-back — not finalizing"
                );
            }
            // Sequential duplicate (the common redelivery) — the ledger
            // status is the idempotency gate. Fully concurrent duplicates
            // (both reads before either write) may double-enqueue; the
            // device's finalize is a no-op on an already-finalized sale,
            // and a lost enqueue would be strictly worse than a duplicate.
            return Ok(axum::Json(serde_json::json!({
                "status": "already_processed", "order_id": event.order_id,
            })));
        }
        // Enqueue FIRST, then mark: an enqueue failure returns 5xx so the
        // gateway retries the notification (ledger still says `issued`, so
        // the retry re-runs this path) — whereas marking settled first and
        // losing the enqueue would silently eat a paid sale forever.
        enqueue_finalize_sale(&state, &entry.sale_id, &entry.tenant_id).await?;
        ledger
            .mark_status(&event.order_id, &entry.tenant_id, &status)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        Ok(axum::Json(serde_json::json!({
            "status": "finalization_queued",
            "order_id": event.order_id,
            "sale_id": entry.sale_id,
        })))
    } else {
        // Non-settling lifecycle updates (`expire`, `cancel`, `refund`,
        // `pending`, `authorize`, …): recorded verbatim, never finalized.
        // `mark_status` refuses to downgrade a settled row, so a late
        // `expire` after `settlement` becomes an observable anomaly instead
        // of a rewrite.
        if is_settlement_status(&entry.status) {
            tracing::error!(
                order_id = %event.order_id,
                late_status = %status,
                "midtrans: non-settling notification for an already settled order — anomaly"
            );
        }
        ledger
            .mark_status(&event.order_id, &entry.tenant_id, &status)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        Ok(axum::Json(serde_json::json!({
            "status": "recorded",
            "order_id": event.order_id,
            "transaction_status": status,
        })))
    }
}

/// Parse a notification body and verify its signature, answering the same
/// 400/401 shapes the handler always has. Split out of
/// `midtrans_webhook_handler` so the handler itself only orchestrates the
/// ledger: nothing here touches stored state, and a notification that
/// fails any check is refused before a ledger row is even read.
fn parse_and_verify_midtrans_notification(
    server_key: &str,
    body_bytes: &[u8],
) -> Result<MidtransNotification, (StatusCode, String)> {
    let event: MidtransNotification = serde_json::from_slice(body_bytes).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("invalid notification body: {e}"),
        )
    })?;

    if let Some(t) = &event.signature_type
        && !t.eq_ignore_ascii_case("sha512")
    {
        return Err((
            StatusCode::UNAUTHORIZED,
            format!("unsupported signature_type '{t}'"),
        ));
    }
    let provided = event
        .signature_key
        .as_deref()
        .ok_or((StatusCode::UNAUTHORIZED, "missing signature_key".into()))?;

    let status_code = event.status_code.as_deref().unwrap_or("");
    let gross = event.gross_amount.as_deref().unwrap_or("");
    if !verify_midtrans_signature(&event.order_id, status_code, gross, server_key, provided) {
        tracing::warn!(
            order_id = %event.order_id,
            transaction_status = %event.transaction_status,
            "midtrans webhook: signature verification failed"
        );
        return Err((StatusCode::UNAUTHORIZED, "invalid webhook signature".into()));
    }
    Ok(event)
}

/// The two statuses that mean the money settled, whether they arrive as a
/// notification's `transaction_status` or sit on a ledger row.
fn is_settlement_status(status: &str) -> bool {
    status == "settlement" || status == "capture"
}

/// Whether a notification may settle: a settlement-shaped status, the
/// SIGNED `status_code` at `"200"`, and no fraud hold. See the unsigned-
/// status note at the call site for why all three are required.
fn is_settle_like(event: &MidtransNotification, status: &str, status_code: &str) -> bool {
    let fraud_ok = match event.fraud_status.as_deref() {
        None => true,
        Some(f) => f.eq_ignore_ascii_case("accept"),
    };
    is_settlement_status(status) && status_code == "200" && fraud_ok
}

/// Whether the signed amount equals the ledger row's charged amount. A
/// missing amount and a malformed one (bad fraction/garbage in a signed
/// field) both fail closed as `false`, never as a match.
fn signed_amount_matches_ledger(event: &MidtransNotification, entry: &LedgerEntry) -> bool {
    event
        .gross_amount
        .as_deref()
        .and_then(midtrans_gross_to_minor)
        == Some(entry.amount_minor)
}

/// The terminal ledger statuses a redelivery must not move a row out of:
/// the two settled statuses, `amount_mismatch` (the incident record that
/// must survive for manual reconciliation), and
/// `refund`/`partial_refund`/`chargeback`/`partial_chargeback`/
/// `void` (money went back to the customer). Notifications can
/// arrive out of order, so a money-back
/// status recorded before the delayed `settlement` notification must
/// win: finalizing on that settlement would complete the sale at
/// the full gross and deduct full stock even though some or all of
/// the payment was returned — the same net-kept rule the
/// Stripe/Square refund gates apply to a partial refund. Neither
/// `expire`/`cancel`/`pending` are terminal, where a later signed
/// settlement is late-paid money that did arrive. This is one of the
/// two places that set lives; `mark_status`'s SQL guard is the other, and they must
/// agree (see `midtrans_ledger`).
fn is_terminal_ledger_status(status: &str) -> bool {
    is_settlement_status(status)
        || status == "amount_mismatch"
        || status == "refund"
        || status == "partial_refund"
        || status == "chargeback"
        || status == "partial_chargeback"
        || status == "void"
}
