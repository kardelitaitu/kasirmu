/*
last audited 25-07-26 by RSA-Agent (cloud-server slice A: webhooks deep read; CS-1 + CS-2 FIXED 25-07-26)
crate: cloud-server | status: SAFE | lint: CLEAN
findings: CS-1 FIXED — both webhook verifiers now decode the provided hex and verify in constant time via hmac verify_slice against the raw bytes (was: hex string equality, a timing oracle on internet-facing endpoints). CS-2 FIXED — Stripe verification now rejects timestamps with skew beyond 5 minutes, closing the replay window once idempotency rows are pruned. Remaining (unchanged): unauthenticated router verified solely via HMAC (by design), event idempotency gate, subscription lifecycle routing, 5xx metric middleware
next: none | perf: N/A
*/
//! Webhook receiver — accepts payment events from Stripe, Square, and
//! Midtrans, verifies their signatures, and routes them:
//!
//! - **Stripe subscription lifecycle events** (`customer.subscription.*`,
//!   `checkout.session.completed`, `invoice.paid`) update the tenant's
//!   sync plan via `set_tenant_plan` (ADR sync-plan-gating) — a paid
//!   subscription upgrades the tenant to `pro`, cancellation downgrades
//!   to `free`.
//! - **Paid payment events** (Stripe `payment_intent.succeeded` /
//!   `charge.captured` with matching status, amount and currency; Square
//!   `payment.updated` with a COMPLETED payment) write a `finalize_sale`
//!   action to the `offline_queue` for the local POS terminal to pick up
//!   via sync. Every other payment event is acknowledged and ignored: a
//!   valid signature authenticates an event, it does not mean "paid".
//!
//! # Endpoints
//!
//! - `POST /api/webhooks/stripe` — Stripe events (subscriptions + payments)
//! - `POST /api/webhooks/square` — Square charge/Payment events
//! - `POST /api/webhooks/midtrans` — Midtrans QRIS transaction notifications
//!   (settles via the `midtrans_transactions` ledger, NOT the
//!   `gateway_reference` JOIN — the ledger resolves the sale even when the
//!   device has not synced yet; see `midtrans_ledger.rs`)
//!
//! # Configuration
//!
//! | Variable | Required | Description |
//! |---|---|---|
//! | `STRIPE_WEBHOOK_SECRET` | For Stripe endpoint | Stripe webhook signing secret |
//! | `STRIPE_PRO_PRICE_IDS` | For Pro grants | Comma-separated Stripe price ids that entitle Pro; unset = fail-closed, subscription events grant nothing (downgrades still apply) |
//! | `SQUARE_WEBHOOK_SIGNATURE_KEY` | For Square endpoint | Square webhook signature key |
//! | `SQUARE_WEBHOOK_URL` | For Square endpoint | Public webhook URL (used in signature verification) |
//! | `MIDTRANS_SERVER_KEY` | For Midtrans endpoint | Server key; the notification signature is recomputed as SHA512(`order_id + status_code + gross_amount + server_key`) |
//!
//! # Flow
//!
//! 1. Gateway sends event → server verifies HMAC signature
//! 2. Routes by event type (subscription → plan update, else payment)
//! 3. Subscription: resolves the tenant (metadata or `stripe_customers`
//!    mapping), refuses plan-changing events older than the tenant's
//!    applied-event watermark (delivery order is not guaranteed), and
//!    calls `Store::set_tenant_plan`
//! 4. Payment: looks up matching payment record via `gateway_reference`
//!    and creates an `offline_queue` `finalize_sale` action so the next
//!    sync cycle finalizes the pending sale

mod midtrans;

use axum::{
    Router, extract::State, http::StatusCode, middleware, response::Response, routing::post,
};
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{OptionalExtension as _, params};
use sha2::Sha256;

use crate::CloudServerState;
// `midtrans_webhook_handler` moved to `webhooks::midtrans`, and with it the only
// non-test use of `LedgerDb`; the import stays here because `webhooks_tests.rs` is
// a child module of this one and builds `LedgerDb` through `use super::*;`.
#[cfg(test)]
use crate::midtrans_ledger::LedgerDb;
use midtrans::midtrans_webhook_handler;
// `midtrans_gross_to_minor` now lives in `webhooks::midtrans`. The name is reached
// only from `webhooks_tests.rs` (six assertions), through `use super::*;`; no
// non-test code in this file names it.
#[cfg(test)]
use midtrans::MidtransNotification;
#[cfg(test)]
use midtrans::midtrans_gross_to_minor;

/// HMAC-SHA256 type alias for webhook signature verification.
type HmacSha256 = Hmac<Sha256>;

/// Build the webhooks router (unauthenticated — Stripe/Square/Midtrans
/// verify themselves via signatures, not JWT).
///
/// A response-status middleware counts every 5xx into
/// `webhook_5xx_total` — webhooks are the payment-authenticity boundary,
/// so a server-side failure (misconfigured secret, DB error, bad event
/// shape) is an operator-visible signal that payment/plan state may be
/// stale.
pub fn webhooks_router(state: CloudServerState) -> Router {
    Router::new()
        .route("/api/webhooks/stripe", post(stripe_webhook_handler))
        .route("/api/webhooks/square", post(square_webhook_handler))
        .route("/api/webhooks/midtrans", post(midtrans_webhook_handler))
        .layer(middleware::from_fn(count_webhook_5xx))
        .with_state(state)
}

/// Axum middleware that counts 5xx responses from the webhook handlers
/// into the `webhook_5xx_total` Prometheus counter.
async fn count_webhook_5xx(request: axum::extract::Request, next: middleware::Next) -> Response {
    let response = next.run(request).await;
    if response.status().is_server_error() {
        crate::metrics::WEBHOOK_5XX_TOTAL.inc();
    }
    response
}

/// Stripe webhook event payload (minimal — we only need `type` and `id`).
#[derive(serde::Deserialize, Debug)]
struct StripeEvent {
    /// Unique event identifier for idempotency (Stripe redelivers webhooks).
    id: String,
    /// Event type (e.g. `payment_intent.succeeded`, `charge.captured`).
    r#type: String,
    /// Event creation time, epoch seconds. Stripe stamps every real
    /// event; it is the ordering key for subscription lifecycle state,
    /// because delivery order is not guaranteed and failed deliveries
    /// are retried for days. Absent only in synthetic payloads, which
    /// keep the pre-ordering behaviour (apply, record no watermark).
    #[serde(default)]
    created: Option<i64>,
    /// Event data payload.
    data: StripeEventData,
}

#[derive(serde::Deserialize, Debug)]
struct StripeEventData {
    /// The object that triggered the event.
    object: serde_json::Value,
}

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

/// Extract the payment intent ID from a Stripe event object.
fn extract_stripe_payment_id(object: &serde_json::Value) -> Option<String> {
    // payment_intent.succeeded → object.id = "pi_xxx"
    // charge.captured → object.payment_intent = "pi_xxx"
    if let Some(id) = object
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|id| id.starts_with("pi_"))
    {
        return Some(id.to_owned());
    }
    // Try payment_intent field on charge objects
    if let Some(pi) = object
        .get("payment_intent")
        .and_then(|v| v.as_str())
        .filter(|pi| pi.starts_with("pi_"))
    {
        return Some(pi.to_owned());
    }
    None
}

/// Stripe event types that carry subscription lifecycle state.
///
/// These update the tenant's sync plan (ADR sync-plan-gating). Payment
/// events are allowlisted separately below — never by exclusion.
fn is_subscription_event(event_type: &str) -> bool {
    matches!(
        event_type,
        "customer.subscription.created"
            | "customer.subscription.updated"
            | "customer.subscription.deleted"
            | "checkout.session.completed"
            | "invoice.paid"
    )
}

/// The object `status` a Stripe payment event must carry to mean "paid",
/// or `None` when the event type can never finalise a sale.
///
/// Allowlist, not exclusion: `payment_intent.payment_failed`, `.created`,
/// `.canceled`, `charge.refunded` and every future event type are
/// acknowledged and ignored. A signature authenticates the event; only
/// these two type+status pairs state that money was captured.
///
/// A Charge object never carries status `"captured"`: its status enum is
/// `succeeded`/`pending`/`failed`, capture is the boolean `captured`, and
/// the money actually taken is `amount_captured`. The handler checks
/// those two fields as well, so a partial capture cannot finalise a
/// sale it did not fully pay for.
fn stripe_paid_status(event_type: &str) -> Option<&'static str> {
    match event_type {
        "payment_intent.succeeded" | "charge.captured" => Some("succeeded"),
        _ => None,
    }
}

/// The sync plan a subscription status implies, before price binding.
///
/// - `active` / `trialing` / `past_due` → `Pro` (paid or in grace)
/// - `canceled` / `unpaid` / `incomplete_expired` → `Free` (no access)
/// - anything else (e.g. `incomplete`) → `None`, meaning "leave the plan
///   unchanged" — the tenant keeps its current plan until a clearer state.
///
/// A `Pro` result here is only a candidate: [`plan_for_subscription_event`]
/// additionally requires an allowlisted Pro price on the object.
fn plan_for_subscription_status(status: Option<&str>) -> Option<kasirmu_core::TenantPlan> {
    match status {
        Some("active" | "trialing" | "past_due") => Some(kasirmu_core::TenantPlan::Pro),
        Some("canceled" | "unpaid" | "incomplete_expired") => Some(kasirmu_core::TenantPlan::Free),
        _ => None,
    }
}

/// Whether the event object carries a price id from the configured Pro
/// allowlist (`STRIPE_PRO_PRICE_IDS`). Subscription objects carry
/// `items.data[].price.id`; invoices carry `lines.data[].price.id` (older
/// API) or `lines.data[].pricing.price_details.price` (newer API).
/// Checkout sessions do not expand line items, so they never match —
/// the `customer.subscription.*` event that follows a subscription
/// checkout is the grant path. An empty allowlist matches nothing
/// (fail-closed).
fn object_has_pro_price(state: &CloudServerState, object: &serde_json::Value) -> bool {
    if state.stripe_pro_price_ids.is_empty() {
        return false;
    }
    let price_ids = ["items", "lines"].iter().flat_map(|key| {
        object
            .get(key)
            .and_then(|v| v.get("data"))
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|line| {
                line.get("price")
                    .and_then(|price| price.get("id"))
                    .and_then(|id| id.as_str())
                    .or_else(|| {
                        line.get("pricing")
                            .and_then(|pricing| pricing.get("price_details"))
                            .and_then(|details| details.get("price"))
                            .and_then(|id| id.as_str())
                    })
            })
    });
    price_ids.into_iter().any(|id| {
        state
            .stripe_pro_price_ids
            .iter()
            .any(|allowed| allowed == id)
    })
}

/// The plan a subscription lifecycle event may set, with entitlement
/// binding: `Pro` is granted only for a paid/active state on an
/// allowlisted Pro price. Downgrades (`Free`) apply regardless of price —
/// losing entitlement must never depend on configuration. Anything else
/// leaves the plan unchanged (`None`).
///
/// - `customer.subscription.*`: status decides, Pro needs the price.
/// - `invoice.paid`: Pro only when the invoice is actually `paid`, for a
///   positive amount, tied to a subscription, on an allowlisted price.
///   A zero-amount (trial/coupon) or open invoice grants nothing.
/// - `checkout.session.completed`: never grants on its own — it also
///   fires for unpaid/async sessions and one-off payments, and carries
///   no expanded price. The subscription event that follows grants.
fn plan_for_subscription_event(
    state: &CloudServerState,
    event: &StripeEvent,
) -> Option<kasirmu_core::TenantPlan> {
    let object = &event.data.object;
    match event.r#type.as_str() {
        "customer.subscription.deleted" => Some(kasirmu_core::TenantPlan::Free),
        "checkout.session.completed" => None,
        "invoice.paid" => {
            let paid = object.get("status").and_then(|v| v.as_str()) == Some("paid");
            let positive = object
                .get("amount_paid")
                .and_then(|v| v.as_i64())
                .is_some_and(|amount| amount > 0);
            let subscription = object
                .get("subscription")
                .and_then(|v| v.as_str())
                .is_some_and(|id| !id.is_empty());
            if paid && positive && subscription && object_has_pro_price(state, object) {
                Some(kasirmu_core::TenantPlan::Pro)
            } else {
                None
            }
        }
        _ => match plan_for_subscription_status(object.get("status").and_then(|v| v.as_str())) {
            Some(kasirmu_core::TenantPlan::Pro) if !object_has_pro_price(state, object) => None,
            plan => plan,
        },
    }
}

/// Resolve the kasir.mu tenant for a subscription event.
///
/// Prefers the `tenant_id` metadata set on the Checkout Session / subscription
/// (Stripe forwards object metadata onto the subscription). Falls back to the
/// `stripe_customers` mapping for events that carry only a customer id
/// (`invoice.paid`, `customer.subscription.deleted`, …). Returns `None` when
/// the tenant cannot be determined.
async fn resolve_subscription_tenant(
    state: &CloudServerState,
    object: &serde_json::Value,
) -> Result<Option<String>, (StatusCode, String)> {
    // 1. Metadata: data.object.metadata.tenant_id. A blank tenant is
    // not an identity: it must not receive a plan or poison the
    // customer mapping, so it falls through to the mapping lookup. A
    // padded tenant is trimmed first, so the plan and the mapping land
    // on the tenant every other door names, not a padded lookalike.
    if let Some(tenant) = object
        .get("metadata")
        .and_then(|m| m.get("tenant_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|tenant| !tenant.is_empty())
    {
        // Also (re)record the customer mapping while we have it — later
        // events (invoice.paid, deleted) carry only the customer id.
        // A blank customer id records nothing.
        if let Some(customer) = object
            .get("customer")
            .and_then(|v| v.as_str())
            .filter(|customer| !customer.trim().is_empty())
        {
            if let Some(pool) = &state.pg {
                // The tenant is known here (from metadata), so the mapping
                // write runs as `oz_app` scoped to the tenant (RLS-enforced).
                let mut client = pool.get().await.map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed to record stripe customer mapping: {e}"),
                    )
                })?;
                let tx = client.transaction().await.map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed to record stripe customer mapping: {e}"),
                    )
                })?;
                // RLS: scope to the tenant (LOCAL — auto-resets on commit).
                tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
                    .await
                    .map_err(|e| {
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("failed to record stripe customer mapping: {e}"),
                        )
                    })?;
                tx.execute(
                    "INSERT INTO stripe_customers (stripe_customer_id, tenant_id, updated_at)
                     VALUES ($1, $2, $3)
                     ON CONFLICT (stripe_customer_id) DO UPDATE SET
                        tenant_id = excluded.tenant_id,
                        updated_at = excluded.updated_at",
                    &[
                        &customer,
                        &tenant,
                        &chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                    ],
                )
                .await
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed to record stripe customer mapping: {e}"),
                    )
                })?;
                tx.commit().await.map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed to record stripe customer mapping: {e}"),
                    )
                })?;
            } else {
                let conn = state.db.lock().await;
                kasirmu_core::Store::new(&conn)
                    .set_stripe_customer(customer, tenant)
                    .map_err(|e| {
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("failed to record stripe customer mapping: {e}"),
                        )
                    })?;
            }
        }
        return Ok(Some(tenant.to_owned()));
    }

    // 2. Mapping table via the customer id (blank names no customer).
    if let Some(customer) = object
        .get("customer")
        .and_then(|v| v.as_str())
        .filter(|customer| !customer.trim().is_empty())
    {
        let tenant = if let Some(pool) = &state.pg {
            let mut client = pool.get().await.map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to look up stripe customer mapping: {e}"),
                )
            })?;
            let tx = client.transaction().await.map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to look up stripe customer mapping: {e}"),
                )
            })?;
            // Pre-tenant resolution read: the tenant is the answer, so it
            // runs under the dedicated BYPASSRLS role (auto-resets on
            // commit, so the pooled connection never keeps the bypass).
            // Scope it only when the session user is actually a member
            // (post-cutover `oz_app`); pre-cutover the app connects as the
            // table owner, which is not a member and bypasses RLS until
            // FORCE is applied — the unscoped read below is exactly the
            // owner's behaviour in that window.
            let is_resolver_member: bool = tx
                .query_one(
                    "SELECT EXISTS(
                        SELECT 1 FROM pg_roles r
                        JOIN pg_auth_members m ON m.roleid = r.oid
                        WHERE r.rolname = 'oz_webhook_resolver'
                          AND m.member = (SELECT oid FROM pg_roles WHERE rolname = current_user)
                     )",
                    &[],
                )
                .await
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed to check webhook resolver membership: {e}"),
                    )
                })?
                .get(0);
            if is_resolver_member {
                tx.execute("SET LOCAL ROLE oz_webhook_resolver", &[])
                    .await
                    .map_err(|e| {
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("failed to scope webhook resolution read: {e}"),
                        )
                    })?;
            }
            let row = tx
                .query_opt(
                    "SELECT tenant_id FROM stripe_customers WHERE stripe_customer_id = $1",
                    &[&customer],
                )
                .await
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed to look up stripe customer mapping: {e}"),
                    )
                })?;
            tx.commit().await.map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to look up stripe customer mapping: {e}"),
                )
            })?;
            row.map(|r| r.get::<_, String>(0))
        } else {
            let conn = state.db.lock().await;
            kasirmu_core::Store::new(&conn)
                .get_tenant_for_stripe_customer(customer)
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed to look up stripe customer mapping: {e}"),
                    )
                })?
        };
        return Ok(tenant);
    }

    Ok(None)
}

/// Handle a subscription lifecycle event by setting the tenant's sync plan.
///
/// Returns `{"status":"ignored"}` (200) when the tenant cannot be resolved
/// so Stripe stops retrying, and `{"status":"accepted","plan":…}` on
/// success.
async fn handle_subscription_event(
    state: &CloudServerState,
    event: &StripeEvent,
) -> Result<axum::Json<serde_json::Value>, (StatusCode, String)> {
    let tenant_id = match resolve_subscription_tenant(state, &event.data.object).await? {
        Some(t) => t,
        None => {
            tracing::warn!(event_type = %event.r#type, "subscription event with unresolvable tenant — ignoring");
            record_event_processed(state, &event.id, "stripe", Some(&event.r#type)).await?;
            return Ok(axum::Json(serde_json::json!({
                "status": "ignored",
                "event_type": event.r#type,
            })));
        }
    };

    let plan = plan_for_subscription_event(state, event);

    // Ordering guard: a distinct older event redelivered after a newer
    // one is not a duplicate id, so the dedup gate cannot stop it from
    // resurrecting a cancelled tenant or downgrading a resubscribed
    // one. Only plan-changing events participate: an unchanged event
    // (checkout completion, incomplete, wrong price) must not advance
    // the watermark past a grant created in the same purchase flow.
    if let (Some(plan), Some(created)) = (plan, event.created) {
        if subscription_event_is_stale(state, &tenant_id, created, plan).await? {
            tracing::warn!(
                event_type = %event.r#type,
                tenant_id,
                created,
                "stale stripe subscription event — plan left unchanged"
            );
            record_event_processed(state, &event.id, "stripe", Some(&event.r#type)).await?;
            return Ok(axum::Json(serde_json::json!({
                "status": "accepted",
                "tenant_id": tenant_id,
                "plan": "unchanged",
                "reason": "stale_event",
                "event_type": event.r#type,
            })));
        }
    }

    let Some(plan) = plan else {
        tracing::debug!(event_type = %event.r#type, tenant_id, "subscription status leaves plan unchanged");
        record_event_processed(state, &event.id, "stripe", Some(&event.r#type)).await?;
        return Ok(axum::Json(serde_json::json!({
            "status": "accepted",
            "tenant_id": tenant_id,
            "plan": "unchanged",
            "event_type": event.r#type,
        })));
    };

    if let Some(pool) = &state.pg {
        kasirmu_api::pg::set_tenant_plan(pool, &tenant_id, plan)
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to set tenant plan: {e}"),
                )
            })?;
    } else {
        let conn = state.db.lock().await;
        kasirmu_core::Store::new(&conn)
            .set_tenant_plan(&tenant_id, plan)
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to set tenant plan: {e}"),
                )
            })?;
        // The conn guard drops at the end of this block, before the log line below.
    }

    if let Some(created) = event.created {
        record_subscription_watermark(state, &tenant_id, created, plan).await?;
    }
    tracing::info!(tenant_id, plan = plan.as_db_str(), event_type = %event.r#type, "stripe subscription updated tenant plan");
    record_event_processed(state, &event.id, "stripe", Some(&event.r#type)).await?;

    Ok(axum::Json(serde_json::json!({
        "status": "accepted",
        "tenant_id": tenant_id,
        "plan": plan.as_db_str(),
        "event_type": event.r#type,
    })))
}

/// Verify a Stripe webhook signature.
///
/// Stripe sends `Stripe-Signature: t=<timestamp>,v1=<signature>`.
/// The signature is HMAC-SHA256 of `<timestamp>.<payload>`.
/// See: <https://docs.stripe.com/webhooks/signatures>
fn verify_stripe_signature(payload: &[u8], signature_header: &str, secret: &str) -> bool {
    // Parse the signature header: t=...,v1=...
    let mut timestamp = None;
    let mut signature = None;
    for part in signature_header.split(',') {
        if let Some((key, value)) = part.split_once('=') {
            match key.trim() {
                "t" => timestamp = Some(value.trim()),
                "v1" => signature = Some(value.trim()),
                _ => {}
            }
        }
    }

    let (ts, sig) = match (timestamp, signature) {
        (Some(t), Some(s)) => (t, s),
        _ => return false,
    };

    // CS-2 fix: reject stale timestamps (Stripe guidance: ±5 minutes) so a
    // captured valid payload+signature cannot be replayed indefinitely once
    // its idempotency row has been pruned.
    let ts_unix: i64 = match ts.parse() {
        Ok(v) => v,
        Err(_) => return false,
    };
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    if (now_unix - ts_unix).abs() > 300 {
        return false;
    }

    // Build the signed payload: timestamp + "." + raw body
    let mut signed_bytes = Vec::with_capacity(ts.len() + 1 + payload.len());
    signed_bytes.extend_from_slice(ts.as_bytes());
    signed_bytes.push(b'.');
    signed_bytes.extend_from_slice(payload);

    // Compute expected HMAC
    let mut mac = match HmacSha256::new_from_slice(secret.as_bytes()) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(&signed_bytes);

    // CS-1 fix: verify in constant time against the RAW bytes via
    // `verify_slice` instead of comparing hex strings with `==` (a
    // short-circuiting compare is a timing oracle on internet-facing
    // endpoints). Hex decoding also validates the signature format.
    let provided = match hex::decode(sig) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };
    mac.verify_slice(&provided).is_ok()
}

/// Verify a Square webhook signature.
///
/// Square sends `x-square-hmacsha256-signature: <base64 signature>`: the
/// base64-encoded HMAC-SHA256 of `notification_url + raw_body` — no
/// separators and no timestamp in the preimage (the previous
/// `<url>.<body>.<timestamp>` hex scheme matched no Square delivery, so
/// genuine events could never verify).
/// See: <https://developer.squareup.com/docs/webhooks/step-verify>
///
/// Freshness is enforced separately against the event `created_at`
/// inside the signed body (CLOUD-SQUARE-WEBHOOK-NO-FRESHNESS-01): a
/// captured delivery must not stay valid forever.
fn verify_square_signature(
    payload: &[u8],
    signature_header: &str,
    webhook_url: &str,
    secret: &str,
    timestamp: &str,
) -> bool {
    let signed_at = match chrono::DateTime::parse_from_rfc3339(timestamp) {
        Ok(at) => at.timestamp(),
        Err(_) => return false,
    };
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    if (now_unix - signed_at).abs() > 300 {
        return false;
    }

    let mut mac = match HmacSha256::new_from_slice(secret.as_bytes()) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(webhook_url.as_bytes());
    mac.update(payload);

    // CS-1 discipline: constant-time verification against the raw bytes.
    // Hand-rolled base64 decode: cloud-server has no base64 dependency and
    // adding one would churn the shared Cargo.lock for 30 lines.
    let Some(provided) = decode_base64(signature_header.trim()) else {
        return false;
    };
    mac.verify_slice(&provided).is_ok()
}

/// Minimal standard-alphabet base64 decoder (padding required, whitespace
/// refused). Returns `None` on any malformed input.
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some(u32::from(byte - b'A')),
            b'a'..=b'z' => Some(u32::from(byte - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(byte - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let padding = bytes.iter().rev().take_while(|&&b| b == b'=').count();
    if padding > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let mut acc: u32 = 0;
        for (i, &byte) in chunk.iter().enumerate() {
            let v = if byte == b'=' {
                if i < 2 {
                    return None;
                }
                0
            } else {
                value(byte)?
            };
            acc = (acc << 6) | v;
        }
        out.push((acc >> 16) as u8);
        out.push((acc >> 8) as u8);
        out.push(acc as u8);
    }
    out.truncate(out.len() - padding);
    Some(out)
}

/// `POST /api/webhooks/stripe` — receive Stripe payment events.
async fn stripe_webhook_handler(
    State(state): State<CloudServerState>,
    headers: axum::http::HeaderMap,
    body_bytes: axum::body::Bytes,
) -> Result<axum::Json<serde_json::Value>, (StatusCode, String)> {
    // 1. Extract Stripe-Signature header
    let signature_header = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                "missing Stripe-Signature header".into(),
            )
        })?;

    // 2. Read the webhook secret from state (loaded from env at startup)
    let secret = state.stripe_webhook_secret.as_deref().ok_or_else(|| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "STRIPE_WEBHOOK_SECRET not configured".into(),
        )
    })?;

    // 3. Verify signature
    if !verify_stripe_signature(&body_bytes, signature_header, secret) {
        return Err((StatusCode::UNAUTHORIZED, "invalid webhook signature".into()));
    }

    // 4. Parse event
    let event: StripeEvent = serde_json::from_slice(&body_bytes)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("invalid event body: {e}")))?;

    // 4a. A blank event id is not an identity: dedup recorded under ""
    // would make every later blank-id delivery a false
    // already-processed, silently swallowing a paid sale or a plan
    // change. Refuse before any side effect or dedup row.
    if event.id.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "missing event id".into()));
    }

    // 4b. Idempotency: skip already-processed events.
    //     Stripe guarantees at-least-once delivery; redelivered events
    //     must not double-count a subscription upgrade or payment capture.
    if event_already_processed(&state, &event.id).await? {
        tracing::debug!(event_id = %event.id, event_type = %event.r#type, "webhook already processed — skipping");
        return Ok(axum::Json(serde_json::json!({
            "status": "already_processed",
            "event_id": event.id,
            "event_type": event.r#type,
        })));
    }

    // 5. Subscription lifecycle events update the tenant's sync plan
    //    (ADR sync-plan-gating) instead of finalising a sale.
    if is_subscription_event(&event.r#type) {
        return handle_subscription_event(&state, &event).await;
    }

    // 6. Payment allowlist: only a paid event type carrying its paid
    //    status may finalise. Everything else is recorded and ignored
    //    with 200 so Stripe stops retrying a delivery we will never act on.
    let object = &event.data.object;
    let paid_status = stripe_paid_status(&event.r#type);
    let object_status = object.get("status").and_then(|v| v.as_str());
    if paid_status.is_none() || object_status != paid_status {
        tracing::debug!(
            event_type = %event.r#type,
            object_status,
            "stripe non-payment event ignored"
        );
        record_event_processed(&state, &event.id, "stripe", Some(&event.r#type)).await?;
        return Ok(axum::Json(serde_json::json!({
            "status": "ignored",
            "event_id": event.id,
            "event_type": event.r#type,
        })));
    }

    // 7. Extract payment intent ID
    let payment_id = extract_stripe_payment_id(object).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            "could not extract payment intent ID from event".into(),
        )
    })?;

    // 8. Look up the sale (and its owner tenant) by gateway_reference,
    //    then cross-check the event amount/currency against the payment
    //    row we issued. A paid event for a different amount or currency
    //    is not payment for this sale.
    let (sale_id, tenant_id, expected_minor, expected_currency) =
        lookup_sale_by_gateway_reference(&state, &payment_id).await?;
    // The paid amount is the money actually collected, never the
    // authorised total: for a charge capture that is
    // `amount_captured`, and only when `captured` is true; for a
    // PaymentIntent it is `amount_received`. Kasirmu creates
    // manual-capture intents, so a partial capture reaches
    // `succeeded` with `amount_received` below `amount` -- reading
    // `amount` on either shape would let a partial capture finalise
    // the full sale. A missing collected-amount field reads as no
    // amount and falls into the mismatch arm below, never as the
    // authorised amount.
    let event_amount = if event.r#type == "charge.captured" {
        match object.get("captured").and_then(|v| v.as_bool()) {
            Some(true) => object.get("amount_captured").and_then(|v| v.as_i64()),
            _ => None,
        }
    } else {
        object.get("amount_received").and_then(|v| v.as_i64())
    };
    let event_currency = object.get("currency").and_then(|v| v.as_str());
    if event_amount != Some(expected_minor)
        || !event_currency.is_some_and(|c| c.eq_ignore_ascii_case(&expected_currency))
    {
        tracing::warn!(
            payment_id,
            sale_id,
            event_amount,
            expected_minor,
            event_currency,
            expected_currency,
            "stripe paid event amount/currency mismatch — not finalizing"
        );
        record_event_processed(&state, &event.id, "stripe", Some(&event.r#type)).await?;
        return Ok(axum::Json(serde_json::json!({
            "status": "ignored",
            "event_id": event.id,
            "event_type": event.r#type,
            "reason": "amount_currency_mismatch",
        })));
    }

    // 9. Queue a finalize_sale action under the sale's tenant
    enqueue_finalize_sale(&state, &sale_id, &tenant_id).await?;

    tracing::info!(payment_id, sale_id, tenant_id, event_type = %event.r#type, "stripe webhook processed");
    record_event_processed(&state, &event.id, "stripe", Some(&event.r#type)).await?;

    Ok(axum::Json(serde_json::json!({
        "status": "accepted",
        "sale_id": sale_id,
        "event_type": event.r#type,
    })))
}

/// `POST /api/webhooks/square` — receive Square payment events.
async fn square_webhook_handler(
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

    // 8. Look up the sale (and its owner tenant) by gateway_reference and
    //    cross-check amount/currency against the issued payment row.
    let (sale_id, tenant_id, expected_minor, expected_currency) =
        lookup_sale_by_gateway_reference(&state, &payment_id).await?;
    let amount_money = payment.and_then(|p| p.get("amount_money"));
    let event_amount = amount_money
        .and_then(|a| a.get("amount"))
        .and_then(|v| v.as_i64());
    let event_currency = amount_money
        .and_then(|a| a.get("currency"))
        .and_then(|v| v.as_str());
    if event_amount != Some(expected_minor)
        || !event_currency.is_some_and(|c| c.eq_ignore_ascii_case(&expected_currency))
    {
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

// ── Webhook idempotency helpers ─────────────────────────────────────
/// Check whether a webhook event has already been processed.
///
/// Pure check -- does not insert. The recording happens in
/// [`record_event_processed`] after all side effects succeed.
/// Read `processed_webhooks` dedup state, backend-aware.
///
/// Returns `Ok(true)` when the event id already has a row and `Ok(false)`
/// when it is absent. A backend failure is an `Err` and must NOT answer like
/// a missing row (WEBHOOK-DEDUP-OPEN-01): during a database fault the dedup
/// gate used to fail open, so every redelivery re-applied the side effect
/// while `record_event_processed` could not save the row either. A 5xx keeps
/// the event open at the provider and puts the read failure in the log.
///
/// # Errors
///
/// A connection-pool failure or a query failure maps to 500 naming the read
/// that failed; nothing is applied by the handler before this check passes.
async fn event_already_processed(
    state: &CloudServerState,
    event_id: &str,
) -> Result<bool, (StatusCode, String)> {
    if let Some(pool) = &state.pg {
        let client = pool.get().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to read the webhook dedup state: {e}"),
            )
        })?;
        return client
            .query_one(
                "SELECT EXISTS(SELECT 1 FROM processed_webhooks WHERE event_id = $1)",
                &[&event_id],
            )
            .await
            .map(|r| r.get::<_, bool>(0))
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to read the webhook dedup state: {e}"),
                )
            });
    }
    let conn = state.db.lock().await;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM processed_webhooks WHERE event_id = ?1",
            rusqlite::params![event_id],
            |row| row.get(0),
        )
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to read the webhook dedup state: {e}"),
            )
        })?;
    Ok(count > 0)
}

/// Synthetic `processed_webhooks` key holding one tenant's Stripe
/// subscription ordering watermark. The prefix cannot collide with a
/// real Stripe event id (`evt_…`). The row's `event_type` carries
/// `"<created>:<plan>"` for the newest plan-changing event applied.
fn subscription_watermark_key(tenant_id: &str) -> String {
    format!("stripe-subscription-watermark:{tenant_id}")
}

/// Whether a plan-changing subscription event is stale for the tenant:
/// created before the newest applied event, or in the same second as
/// it when it would grant Pro. `created` is second-granular and
/// same-second delivery order is arbitrary, so a downgrade wins the
/// tie and a grant needs a strictly newer event. A corrupt watermark
/// fails closed with a 500 (Stripe retries) rather than guessing an
/// order that could resurrect a cancelled tenant.
///
/// Fully concurrent deliveries can both pass this check before either
/// writes its watermark — the same named exposure as the dedup gate
/// (CC2); sequential redelivery, the retry shape Stripe actually
/// produces, is ordered by this guard.
async fn subscription_event_is_stale(
    state: &CloudServerState,
    tenant_id: &str,
    created: i64,
    plan: kasirmu_core::TenantPlan,
) -> Result<bool, (StatusCode, String)> {
    let key = subscription_watermark_key(tenant_id);
    let stored: Option<Option<String>> = if let Some(pool) = &state.pg {
        let client = pool.get().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to read the subscription ordering watermark: {e}"),
            )
        })?;
        client
            .query_opt(
                "SELECT event_type FROM processed_webhooks WHERE event_id = $1",
                &[&key],
            )
            .await
            .map(|row| row.map(|r| r.get::<_, Option<String>>(0)))
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to read the subscription ordering watermark: {e}"),
                )
            })?
    } else {
        let conn = state.db.lock().await;
        conn.query_row(
            "SELECT event_type FROM processed_webhooks WHERE event_id = ?1",
            rusqlite::params![key],
            |row| row.get::<_, Option<String>>(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to read the subscription ordering watermark: {other}"),
            )),
        })?
    };
    let Some(stored) = stored else {
        return Ok(false);
    };
    let parsed = stored
        .as_deref()
        .and_then(|value| value.split_once(':'))
        .and_then(|(created, plan)| {
            created
                .parse::<i64>()
                .ok()
                .map(|created| (created, plan.to_owned()))
        });
    let Some((watermark_created, _watermark_plan)) = parsed else {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "subscription ordering watermark is unreadable".into(),
        ));
    };
    Ok(created < watermark_created
        || (created == watermark_created && plan == kasirmu_core::TenantPlan::Pro))
}

/// Advance the tenant's subscription ordering watermark after a
/// plan-changing event has applied. Never moves backwards: a
/// same-second downgrade overwrites a grant (it won the tie), an older
/// event cannot reach this write because the stale check refused it.
async fn record_subscription_watermark(
    state: &CloudServerState,
    tenant_id: &str,
    created: i64,
    plan: kasirmu_core::TenantPlan,
) -> Result<(), (StatusCode, String)> {
    let key = subscription_watermark_key(tenant_id);
    let value = format!("{created}:{}", plan.as_db_str());
    if let Some(pool) = &state.pg {
        let client = pool.get().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to record the subscription ordering watermark: {e}"),
            )
        })?;
        client
            .execute(
                "INSERT INTO processed_webhooks (event_id, provider, event_type) VALUES ($1, 'stripe', $2)
                 ON CONFLICT (event_id) DO UPDATE SET event_type = EXCLUDED.event_type",
                &[&key, &value],
            )
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to record the subscription ordering watermark: {e}"),
                )
            })?;
        return Ok(());
    }
    let conn = state.db.lock().await;
    conn.execute(
        "INSERT INTO processed_webhooks (event_id, provider, event_type) VALUES (?1, 'stripe', ?2)
         ON CONFLICT(event_id) DO UPDATE SET event_type = excluded.event_type",
        rusqlite::params![key, value],
    )
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("failed to record the subscription ordering watermark: {e}"),
        )
    })?;
    Ok(())
}

/// Like [`event_already_processed`] but for Square events.
async fn square_event_already_processed(
    state: &CloudServerState,
    event_id: &str,
) -> Result<bool, (StatusCode, String)> {
    event_already_processed(state, event_id).await
}

/// Record a webhook event as successfully processed.
///
/// Called after all side effects (plan update, sale finalization) have
/// succeeded. If the row was already inserted by [`event_already_processed`]
/// this is a no-op.
///
/// # Errors
///
/// The write is the LAST thing that can still fail while everything else has
/// already landed, and discarding its error is how a lost dedup row becomes
/// invisible: the handler has the side effect, the row is absent, the response
/// still says `accepted`, and the provider stops retrying — so the next
/// delivery finds no row and re-applies the side effect. A 5xx keeps the
/// event open for the sender and puts the write failure in its face. The
/// redelivery's duplicate is a separate, named exposure (register CC2): the
/// side effect and its dedup row are not atomic, and this codebase has
/// already chosen duplicate-over-lost for the webhook path (see the Midtrans
/// sequential-gate note in `midtrans_webhook_handler`), so this round makes
/// the failure loud rather than silent and leaves atomicity to its own.
async fn record_event_processed(
    state: &CloudServerState,
    event_id: &str,
    provider: &str,
    event_type: Option<&str>,
) -> Result<(), (StatusCode, String)> {
    if let Some(pool) = &state.pg {
        let client = pool.get().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to acquire database connection: {e}"),
            )
        })?;
        client
            .execute(
                "INSERT INTO processed_webhooks (event_id, provider, event_type) VALUES ($1, $2, $3)
                 ON CONFLICT (event_id) DO NOTHING",
                &[&event_id, &provider, &event_type],
            )
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to record the webhook event as processed: {e}"),
                )
            })?;
        return Ok(());
    }
    let conn = state.db.lock().await;
    conn.execute(
        "INSERT OR IGNORE INTO processed_webhooks (event_id, provider, event_type) VALUES (?1, ?2, ?3)",
        rusqlite::params![event_id, provider, event_type],
    )
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("failed to record the webhook event as processed: {e}"),
        )
    })?;
    Ok(())
}

/// Look up a sale by its `gateway_reference` in the payments table.
async fn lookup_sale_by_gateway_reference(
    state: &CloudServerState,
    gateway_ref: &str,
) -> Result<(String, String, i64, String), (StatusCode, String)> {
    // Returns `(sale_id, tenant_id, amount_minor, currency)` so the caller
    // can enqueue the finalize action under the sale's owner and cross-check
    // the gateway event against the payment row that was issued.
    let row: Option<(String, String, i64, String)> = if let Some(pool) = &state.pg {
        let Ok(mut client) = pool.get().await else {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "failed to acquire database connection".into(),
            ));
        };
        let Ok(tx) = client.transaction().await else {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "failed to acquire database transaction".into(),
            ));
        };
        // Pre-tenant resolution read (same reasoning as
        // `resolve_subscription_tenant`): scope to the dedicated BYPASSRLS
        // role only when the session user is a member (post-cutover
        // `oz_app`); the owner window runs unscoped.
        let is_resolver_member: bool = tx
            .query_one(
                "SELECT EXISTS(
                    SELECT 1 FROM pg_roles r
                    JOIN pg_auth_members m ON m.roleid = r.oid
                    WHERE r.rolname = 'oz_webhook_resolver'
                      AND m.member = (SELECT oid FROM pg_roles WHERE rolname = current_user)
                 )",
                &[],
            )
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to check webhook resolver membership: {e}"),
                )
            })?
            .get(0);
        if is_resolver_member {
            tx.execute("SET LOCAL ROLE oz_webhook_resolver", &[])
                .await
                .map_err(|e| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("failed to scope webhook resolution read: {e}"),
                    )
                })?;
        }
        let row = tx
            .query_opt(
                "SELECT p.sale_id, s.tenant_id, p.amount_minor, p.currency FROM payments p\n                 JOIN sales s ON p.sale_id = s.id\n                 WHERE p.gateway_reference = $1 LIMIT 1",
                &[&gateway_ref],
            )
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to read the gateway reference mapping: {e}"),
                )
            })?
            .map(|r| {
                (
                    r.get::<_, String>(0),
                    r.get::<_, String>(1),
                    r.get::<_, i64>(2),
                    r.get::<_, String>(3),
                )
            });
        let _ = tx.commit().await;
        row
    } else {
        let conn = state.db.lock().await;
        // `optional()`, not `.ok()`. Only a MISSING row may become the 404 below;
        // a failed read is a 500, because the 404 says "no sale found for gateway
        // reference" to Stripe or Square and the real reason may be a broken
        // table, a column mismatch or a locked database. Telling the sender the
        // payment is unknown when we merely could not read is how a paid-for sale
        // never gets finalised and nobody is paged. The Postgres arm above and
        // `LedgerDb::lookup` in midtrans_ledger.rs already propagate the same
        // failure, so this SQLite arm was the odd one out.
        conn.query_row(
            "SELECT p.sale_id, s.tenant_id, p.amount_minor, p.currency FROM payments p\n             JOIN sales s ON p.sale_id = s.id\n             WHERE p.gateway_reference = ?1 LIMIT 1",
            params![gateway_ref],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to read the gateway reference mapping: {e}"),
            )
        })?
    };

    row.ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            format!("no sale found for gateway reference: {gateway_ref}"),
        )
    })
}

/// Enqueue a `finalize_sale` action into the offline_queue so the local
/// terminal can complete the pending sale via sync.
async fn enqueue_finalize_sale(
    state: &CloudServerState,
    sale_id: &str,
    tenant_id: &str,
) -> Result<(), (StatusCode, String)> {
    let id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let payload = serde_json::json!({
        "sale_id": sale_id,
    })
    .to_string();

    if let Some(pool) = &state.pg {
        // The tenant is known here (from the sale lookup), so the write runs
        // as `oz_app` scoped to the tenant (RLS-enforced).
        let mut client = pool.get().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to enqueue finalize_sale: {e}"),
            )
        })?;
        let tx = client.transaction().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to enqueue finalize_sale: {e}"),
            )
        })?;
        // RLS: scope to the tenant (LOCAL — auto-resets on commit).
        tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
            .await
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to enqueue finalize_sale: {e}"),
                )
            })?;
        tx.execute(
            "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
             VALUES ($1, $2, $3, 'pending', $4, $5)",
            &[&id, &"finalize_sale", &payload, &now, &tenant_id],
        )
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to enqueue finalize_sale: {e}"),
            )
        })?;
        tx.commit().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to enqueue finalize_sale: {e}"),
            )
        })?;
        return Ok(());
    }

    let conn = state.db.lock().await;
    conn.execute(
        "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id)
         VALUES (?1, ?2, ?3, 'pending', ?4, ?5)",
        params![id, "finalize_sale", payload, now, tenant_id],
    )
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("failed to enqueue finalize_sale: {e}"),
        )
    })?;

    Ok(())
}

#[cfg(test)]
#[path = "webhooks_tests.rs"]
mod tests;
