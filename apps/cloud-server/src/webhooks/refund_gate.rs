//! Refund fields on paid webhook events: how much money went back.
//!
//! Stripe and Square sign the whole body, so refund fields cannot be
//! flipped onto a genuine event the way Midtrans's unsigned status
//! could — but a genuine signed event can ARRIVE carrying them. A
//! charge captured then refunded (fully or partly) before delivery
//! still reads paid with the gross amount; a Square `payment.updated`
//! re-sent on a refund keeps the payment COMPLETED with
//! `amount_money` at gross. Finalizing on gross would record a full
//! sale for money already returned, so both handlers compare the
//! issued amount against gross minus refunded. These helpers read
//! the refunded figure; unreadable money state returns `None`, which
//! the handlers treat as no amount (fail closed, mismatch arm).

/// Refunded amount on a Stripe paid-event object, in minor units.
///
/// Absent `amount_refunded` with no `refunded` flag is no refund. A
/// `refunded` flag without a positive integer `amount_refunded`, or
/// a negative/non-integer amount, is unreadable and returns `None`.
pub(super) fn stripe_refunded_amount(object: &serde_json::Value) -> Option<i64> {
    // A charge already carrying `disputed: true` has had money
    // withdrawn by the issuer; the kept amount is unreadable here,
    // so it fails closed exactly like unreadable refund state and
    // records the terminal marker in the handler's mismatch arm.
    if matches!(object.get("disputed"), Some(serde_json::Value::Bool(true))) {
        return None;
    }
    match object.get("amount_refunded") {
        None => match object.get("refunded") {
            None | Some(serde_json::Value::Bool(false)) => Some(0),
            _ => None,
        },
        Some(value) => value.as_i64().filter(|amount| {
            *amount >= 0
                && (*amount > 0
                    || !matches!(object.get("refunded"), Some(serde_json::Value::Bool(true))))
        }),
    }
}

/// Refunded amount on a Square payment object, in minor units.
///
/// Absent `refunded_money` is no refund. A present one must carry a
/// non-negative integer amount in the issued currency, else it is
/// unreadable and returns `None`. `refund_ids` naming refunds with
/// no positive `refunded_money` is the same unreadable state: the
/// payment says money went back but not how much, so the gross
/// figure cannot be trusted as kept money.
pub(super) fn square_refunded_amount(
    payment: Option<&serde_json::Value>,
    expected_currency: &str,
) -> Option<i64> {
    let refunded = match payment.and_then(|p| p.get("refunded_money")) {
        None => Some(0),
        Some(refunded_money) => refunded_money
            .get("amount")
            .and_then(|v| v.as_i64())
            .filter(|amount| *amount >= 0)
            .filter(|_| {
                refunded_money
                    .get("currency")
                    .and_then(|v| v.as_str())
                    .is_some_and(|c| c.eq_ignore_ascii_case(expected_currency))
            }),
    };
    match payment.and_then(|p| p.get("refund_ids")) {
        None => refunded,
        Some(serde_json::Value::Array(ids)) if ids.is_empty() => refunded,
        Some(serde_json::Value::Array(_)) => refunded.filter(|amount| *amount > 0),
        Some(_) => None,
    }
}

/// Synthetic `processed_webhooks` key marking one Stripe payment
/// intent as refunded. The prefix cannot collide with a real Stripe
/// event id (`evt_…`). Recorded on `charge.refunded` and on any paid
/// event carrying refund evidence; checked before a paid event may
/// finalize, because a delayed gross `payment_intent.succeeded`
/// carries no refund fields of its own. A refunded payment intent
/// cannot be paid again -- a new payment is a new intent -- so the
/// marker never needs clearing.
fn stripe_refund_terminal_key(payment_id: &str) -> String {
    format!("stripe-refunded-payment:{payment_id}")
}

pub(super) async fn record_stripe_refund_terminal(
    state: &crate::CloudServerState,
    payment_id: &str,
) -> Result<(), (axum::http::StatusCode, String)> {
    super::record_event_processed(
        state,
        &stripe_refund_terminal_key(payment_id),
        "stripe",
        Some("charge.refunded"),
    )
    .await
}

pub(super) async fn stripe_refund_terminal_recorded(
    state: &crate::CloudServerState,
    payment_id: &str,
) -> Result<bool, (axum::http::StatusCode, String)> {
    super::event_already_processed(state, &stripe_refund_terminal_key(payment_id)).await
}

/// Acknowledgement for a paid event whose payment intent is already
/// proved refunded: ignored, so the provider stops retrying a
/// delivery that will never finalize.
pub(super) fn refunded_ignore(event_id: &str, event_type: &str) -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({
        "status": "ignored",
        "event_id": event_id,
        "event_type": event_type,
        "reason": "refunded",
    }))
}

/// Synthetic `processed_webhooks` key marking one Square payment as
/// refunded; the Square twin of the Stripe marker above. Recorded on
/// `refund.created`/`refund.updated` (whose `data.id` is the refund
/// id -- the payment is named only in `object.refund.payment_id`)
/// and on any completed-payment event carrying refund evidence;
/// checked before a completed payment may finalize, because a
/// delayed gross `payment.updated` created before the refund carries
/// no refund fields of its own. A refunded payment cannot be paid
/// again -- a new payment is a new payment id -- so the marker never
/// needs clearing; a refund that explicitly FAILED/REJECTED moved no
/// money and records nothing.
fn square_refund_terminal_key(payment_id: &str) -> String {
    format!("square-refunded-payment:{payment_id}")
}

pub(super) async fn record_square_refund_terminal(
    state: &crate::CloudServerState,
    payment_id: &str,
) -> Result<(), (axum::http::StatusCode, String)> {
    super::record_event_processed(
        state,
        &square_refund_terminal_key(payment_id),
        "square",
        Some("refund.updated"),
    )
    .await
}

pub(super) async fn square_refund_terminal_recorded(
    state: &crate::CloudServerState,
    payment_id: &str,
) -> Result<bool, (axum::http::StatusCode, String)> {
    super::event_already_processed(state, &square_refund_terminal_key(payment_id)).await
}

/// Payment id a Square refund event proves refunded, if any.
///
/// `refund.created`/`refund.updated` name the payment only in
/// `object.refund.payment_id` (`data.id` is the refund id), and the
/// handler records the terminal marker from it before ignoring the
/// event: delivery order is not guaranteed, and a delayed gross
/// `payment.updated` created before the refund carries no refund
/// fields for the amount gate to net against. A refund that
/// explicitly FAILED/REJECTED moved no money and is not evidence;
/// every other status (PENDING included -- the money is on its way
/// back and finalizing gross in the window is the silent-books
/// failure) is, the Square twin of Stripe `charge.refunded`.
pub(super) fn square_refund_event_payment_id<'a>(
    event_type: &str,
    object: Option<&'a serde_json::Value>,
) -> Option<&'a str> {
    if !matches!(event_type, "refund.created" | "refund.updated") {
        return None;
    }
    let refund = object.and_then(|o| o.get("refund"));
    let refund_status = refund
        .and_then(|r| r.get("status"))
        .and_then(|v| v.as_str());
    if matches!(refund_status, Some("FAILED" | "REJECTED")) {
        return None;
    }
    refund
        .and_then(|r| r.get("payment_id"))
        .and_then(|v| v.as_str())
        .filter(|id| foundation::identity::classify_identity(id).is_ok())
}

/// Record refund evidence carried by a completed-payment event as
/// terminal for its payment, even though that delivery is already
/// blocked by the net gate: a delayed gross delivery carries no
/// refund fields and must not finalize what this event just proved
/// refunded. Unreadable refund state (`None`) counts as evidence;
/// an explicit zero does not.
pub(super) async fn record_square_refund_evidence(
    state: &crate::CloudServerState,
    payment_id: &str,
    refunded_amount: Option<i64>,
) -> Result<(), (axum::http::StatusCode, String)> {
    if refunded_amount != Some(0) {
        record_square_refund_terminal(state, payment_id).await?;
    }
    Ok(())
}

/// Acknowledgement when a completed-payment event names a payment
/// already proved refunded, however clean the delayed delivery
/// reads; `None` when no refund evidence is recorded and the
/// handler may proceed to the amount gate.
pub(super) async fn square_refunded_ignore_if_terminal(
    state: &crate::CloudServerState,
    event_id: &str,
    event_type: &str,
    payment_id: &str,
) -> Result<Option<axum::Json<serde_json::Value>>, (axum::http::StatusCode, String)> {
    if !square_refund_terminal_recorded(state, payment_id).await? {
        return Ok(None);
    }
    tracing::warn!(
        payment_id,
        "square completed payment for a refunded payment — not finalizing"
    );
    super::record_event_processed(state, event_id, "square", Some(event_type)).await?;
    Ok(Some(refunded_ignore(event_id, event_type)))
}

/// Payment intent a Stripe dispute event proves charged back, if
/// any. A formal dispute (`needs_response`/`under_review`, appeal
/// variants, `lost`) withdraws the money; `charge.dispute.created`
/// is the first notice and a delayed gross
/// `payment_intent.succeeded` created before it carries no dispute
/// fields, so the evidence is terminal for finalizing the same way
/// `charge.refunded` is, reusing its per-payment marker. An inquiry
/// (`warning_*`) withdraws nothing, and `won`/`prevented`/
/// `warning_closed` return the money, so none of those record.
/// `funds_withdrawn` is evidence whatever the status snapshot says;
/// `funds_reinstated` is not. A dispute object whose
/// `payment_intent` is null cannot be mapped to a sale here and
/// records nothing (named residual).
pub(super) fn stripe_dispute_event_payment_id(
    event_type: &str,
    object: &serde_json::Value,
) -> Option<String> {
    if !matches!(
        event_type,
        "charge.dispute.created"
            | "charge.dispute.updated"
            | "charge.dispute.closed"
            | "charge.dispute.funds_withdrawn"
    ) {
        return None;
    }
    let status = object.get("status").and_then(|v| v.as_str());
    let evidence = event_type == "charge.dispute.funds_withdrawn"
        || matches!(
            status,
            Some(
                "needs_response"
                    | "under_review"
                    | "appeal_needs_response"
                    | "appeal_under_review"
                    | "lost"
            )
        );
    if !evidence {
        return None;
    }
    super::extract_stripe_payment_id(object)
}

/// Payment id a Square dispute event proves charged back, if any.
/// `dispute.created`/`dispute.state.updated` name the payment only
/// in `object.dispute.disputed_payment.payment_id` (`data.id` is
/// the dispute id). A formal dispute state (`EVIDENCE_REQUIRED`,
/// `PROCESSING`, `LOST`, `ACCEPTED`) holds or forfeits the money,
/// so it is terminal for finalizing like refund evidence, reusing
/// its per-payment marker; inquiry states withdraw nothing and
/// `WON` returns the money, so neither records.
pub(super) fn square_dispute_event_payment_id<'a>(
    event_type: &str,
    object: Option<&'a serde_json::Value>,
) -> Option<&'a str> {
    if !matches!(
        event_type,
        "dispute.created" | "dispute.state.updated" | "dispute.state.changed"
    ) {
        return None;
    }
    let dispute = object.and_then(|o| o.get("dispute"));
    let state = dispute
        .and_then(|d| d.get("state"))
        .and_then(|v| v.as_str());
    if !matches!(
        state,
        Some("EVIDENCE_REQUIRED" | "PROCESSING" | "LOST" | "ACCEPTED")
    ) {
        return None;
    }
    dispute
        .and_then(|d| d.get("disputed_payment"))
        .and_then(|p| p.get("payment_id"))
        .and_then(|v| v.as_str())
        .filter(|id| foundation::identity::classify_identity(id).is_ok())
}
