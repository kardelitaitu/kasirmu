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
