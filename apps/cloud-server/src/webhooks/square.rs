//! Square webhook handler: `POST /api/webhooks/square`.
//!
//! Split out of `webhooks.rs` when refund-terminal evidence pushed
//! that file over the per-file line budget, following the
//! `webhooks::midtrans` precedent. Shared dedup/lookup/enqueue
//! helpers stay in the parent module.

use axum::{extract::State, http::StatusCode};

use super::signatures::verify_square_signature;
use super::{
    enqueue_finalize_sale, lookup_sale_by_gateway_reference, record_event_processed, refund_gate,
    square_event_already_processed,
};
use crate::CloudServerState;

/// Square webhook event payload (minimal).
#[derive(serde::Deserialize, Debug)]
struct SquareEvent {
    /// Merchant ID
    #[allow(dead_code)]
    merchant_id: String,
    /// Event type (e.g. `payment.updated`, `payment.created`).
    r#type: String,
    /// Event ID
    event_id: String,
    /// Event creation time (RFC 3339) — the freshness input. Square sends
    /// no timestamp header; `created_at` rides inside the signed body.
    #[serde(default)]
    #[allow(dead_code)]
    created_at: Option<String>,
    /// Event data
    data: SquareEventData,
}

#[derive(serde::Deserialize, Debug)]
struct SquareEventData {
    /// The object type that triggered the event.
    #[serde(rename = "type")]
    #[allow(dead_code)]
    object_type: String,
    /// Object ID (the payment/charge ID).
    id: String,
    /// The full object (`object.payment` carries status + amount_money).
    #[serde(default)]
    object: Option<serde_json::Value>,
}

/// `POST /api/webhooks/square` — receive Square payment events.
pub(super) async fn square_webhook_handler(
    State(state): State<CloudServerState>,
    headers: axum::http::HeaderMap,
    body_bytes: axum::body::Bytes,
) -> Result<axum::Json<serde_json::Value>, (StatusCode, String)> {
    // 1. Extract Square signature header
    let signature_header = headers
        .get("x-square-hmacsha256-signature")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                "missing x-square-hmacsha256-signature header".into(),
            )
        })?;

    // 2. Peek at the event created_at for the freshness check. Square
    //    sends no timestamp header; created_at is inside the signed body,
    //    so a forged value fails the signature below.
    let created_at = serde_json::from_slice::<serde_json::Value>(&body_bytes)
        .ok()
        .and_then(|v| {
            v.get("created_at")
                .and_then(|c| c.as_str())
                .map(str::to_owned)
        })
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "missing event created_at".into()))?;

    // 3. Read the webhook signature key from state (loaded from env at startup)
    let secret = state
        .square_webhook_signature_key
        .as_deref()
        .ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "SQUARE_WEBHOOK_SIGNATURE_KEY not configured".into(),
            )
        })?;

    // 4. Read the webhook URL from state (loaded from env at startup)
    let webhook_url = state.square_webhook_url.as_deref().ok_or_else(|| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "SQUARE_WEBHOOK_URL not configured".into(),
        )
    })?;

    // 5. Verify signature
    if !verify_square_signature(
        &body_bytes,
        signature_header,
        webhook_url,
        secret,
        &created_at,
    ) {
        return Err((StatusCode::UNAUTHORIZED, "invalid webhook signature".into()));
    }

    // 6. Parse event
    let event: SquareEvent = serde_json::from_slice(&body_bytes)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("invalid event body: {e}")))?;

    // 6a. Blank identities refuse before dedup or side effects (the
    // Stripe twin above): a blank event id would burn the shared ""
    // dedup key, and a blank payment id is a malformed delivery, not
    // a missing sale the provider should keep retrying.
    if event.event_id.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "missing event id".into()));
    }
    if event.data.id.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "missing payment id".into()));
    }

    // 6b. Idempotency: skip already-processed events
    if square_event_already_processed(&state, &event.event_id).await? {
        tracing::debug!(event_id = %event.event_id, event_type = %event.r#type, "square webhook already processed — skipping");
        return Ok(axum::Json(serde_json::json!({
            "status": "already_processed",
            "event_id": event.event_id,
            "event_type": event.r#type,
        })));
    }

    // Square uses payment IDs (not pi_xxx prefix). Use the data.id directly.
    let payment_id = event.data.id.clone();

    // Refund evidence is terminal for its payment (see
    // `refund_gate::square_refund_event_payment_id`), recorded
    // before the ignore below.
    if let Some(refunded_payment_id) =
        refund_gate::square_refund_event_payment_id(&event.r#type, event.data.object.as_ref())
    {
        refund_gate::record_square_refund_terminal(&state, refunded_payment_id).await?;
    }
    // A formal dispute is the chargeback twin: money held or
    // forfeited, terminal for finalizing (see `refund_gate`).
    if let Some(disputed_payment_id) =
        refund_gate::square_dispute_event_payment_id(&event.r#type, event.data.object.as_ref())
    {
        refund_gate::record_square_refund_terminal(&state, disputed_payment_id).await?;
    }

    // 7. Paid gate: only a payment event whose payment object is COMPLETED
    //    may finalise. PENDING/FAILED/CANCELED and every other event type
    //    are recorded and ignored with 200.
    let payment = event.data.object.as_ref().and_then(|o| o.get("payment"));
    let payment_status = payment
        .and_then(|p| p.get("status"))
        .and_then(|v| v.as_str());
    let is_payment_event = matches!(event.r#type.as_str(), "payment.created" | "payment.updated");
    if !is_payment_event || payment_status != Some("COMPLETED") {
        tracing::debug!(
            event_type = %event.r#type,
            payment_status,
            "square non-completed payment event ignored"
        );
        record_event_processed(&state, &event.event_id, "square", Some(&event.r#type)).await?;
        return Ok(axum::Json(serde_json::json!({
            "status": "ignored",
            "event_id": event.event_id,
            "event_type": event.r#type,
        })));
    }

    // 8. A payment already proved refunded never finalizes.
    if let Some(ignore) = refund_gate::square_refunded_ignore_if_terminal(
        &state,
        &event.event_id,
        &event.r#type,
        &payment_id,
    )
    .await?
    {
        return Ok(ignore);
    }
    // Look up the sale (and its owner tenant) by gateway_reference and
    // cross-check amount/currency against the issued payment row.
    let (sale_id, tenant_id, expected_minor, expected_currency) =
        lookup_sale_by_gateway_reference(&state, &payment_id).await?;
    let amount_money = payment.and_then(|p| p.get("amount_money"));
    let gross_amount = amount_money
        .and_then(|a| a.get("amount"))
        .and_then(|v| v.as_i64());
    // Net of refunds (see `refund_gate`): a post-refund
    // payment.updated stays COMPLETED at gross and must not finalize.
    let refunded_amount = refund_gate::square_refunded_amount(payment, &expected_currency);
    let event_amount = gross_amount
        .zip(refunded_amount)
        .and_then(|(gross, refunded)| gross.checked_sub(refunded));
    let event_currency = amount_money
        .and_then(|a| a.get("currency"))
        .and_then(|v| v.as_str());
    if event_amount != Some(expected_minor)
        || !event_currency.is_some_and(|c| c.eq_ignore_ascii_case(&expected_currency))
    {
        refund_gate::record_square_refund_evidence(&state, &payment_id, refunded_amount).await?;
        tracing::warn!(
            payment_id,
            sale_id,
            event_amount,
            expected_minor,
            event_currency,
            expected_currency,
            "square completed payment amount/currency mismatch — not finalizing"
        );
        record_event_processed(&state, &event.event_id, "square", Some(&event.r#type)).await?;
        return Ok(axum::Json(serde_json::json!({
            "status": "ignored",
            "event_id": event.event_id,
            "event_type": event.r#type,
            "reason": "amount_currency_mismatch",
        })));
    }

    // 9. Queue a finalize_sale action under the sale's tenant
    enqueue_finalize_sale(&state, &sale_id, &tenant_id).await?;

    tracing::info!(payment_id, sale_id, tenant_id, event_type = %event.r#type, "square webhook processed");
    record_event_processed(&state, &event.event_id, "square", Some(&event.r#type)).await?;

    Ok(axum::Json(serde_json::json!({
        "status": "accepted",
        "sale_id": sale_id,
        "event_type": event.r#type,
    })))
}
