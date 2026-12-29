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
/// unreadable and returns `None`.
pub(super) fn square_refunded_amount(
    payment: Option<&serde_json::Value>,
    expected_currency: &str,
) -> Option<i64> {
    match payment.and_then(|p| p.get("refunded_money")) {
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
