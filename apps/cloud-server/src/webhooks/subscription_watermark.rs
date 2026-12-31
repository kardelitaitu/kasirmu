//! Stripe subscription ordering watermark: the atomic claim that
//! orders concurrent subscription deliveries, plus the plan write
//! and reconciliation that settle on the newest claimed event.
//! Split from `webhooks.rs` for the file-size budget; the handler
//! and its tests reach these through the parent module.

use axum::http::StatusCode;

use super::StripeEvent;
use crate::CloudServerState;

/// Synthetic `processed_webhooks` key holding one tenant's Stripe
/// subscription ordering watermark. The prefix cannot collide with a
/// real Stripe event id (`evt_…`). The row's `event_type` carries
/// `"<created>:<plan>"` for the newest plan-changing event applied.
pub(super) fn subscription_watermark_key(tenant_id: &str) -> String {
    format!("stripe-subscription-watermark:{tenant_id}")
}

/// The acknowledged-but-not-applied response for a stale subscription
/// event: 200 so Stripe stops retrying a delivery that will never
/// become current again.
pub(super) fn stale_subscription_response(
    event: &StripeEvent,
    tenant_id: &str,
) -> axum::Json<serde_json::Value> {
    axum::Json(serde_json::json!({
        "status": "accepted",
        "tenant_id": tenant_id,
        "plan": "unchanged",
        "reason": "stale_event",
        "event_type": event.r#type,
    }))
}

/// Parse a stored watermark `"<created>:<plan>"`. Anything else — a
/// missing stamp, a non-integer stamp, an unknown plan — is corrupt
/// and parses to `None`; callers fail closed rather than guessing an
/// order that could resurrect a cancelled tenant.
pub(super) fn parse_subscription_watermark(value: &str) -> Option<(i64, kasirmu_core::TenantPlan)> {
    let (created, plan) = value.split_once(':')?;
    let created = created.parse::<i64>().ok()?;
    let plan = match plan {
        "pro" => kasirmu_core::TenantPlan::Pro,
        "free" => kasirmu_core::TenantPlan::Free,
        _ => return None,
    };
    Some((created, plan))
}

/// Read the tenant's subscription ordering watermark: `Ok(None)` when
/// no plan-changing event has ever applied, a 500 when the stored row
/// is unreadable (Stripe retries; an operator can repair the row).
pub(super) async fn read_subscription_watermark(
    state: &CloudServerState,
    tenant_id: &str,
) -> Result<Option<(i64, kasirmu_core::TenantPlan)>, (StatusCode, String)> {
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
        return Ok(None);
    };
    stored
        .as_deref()
        .and_then(parse_subscription_watermark)
        .map(Some)
        .ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "subscription ordering watermark is unreadable".into(),
            )
        })
}

/// Whether a subscription event that does not change the plan is stale
/// for the tenant: created before the newest applied event, or in the
/// same second as it when it would grant Pro. `created` is
/// second-granular and same-second delivery order is arbitrary, so a
/// downgrade wins the tie and a grant needs a strictly newer event.
/// Plan-changing events do not use this read-then-write check — they
/// claim the watermark atomically in [`claim_subscription_watermark`].
pub(super) async fn subscription_event_is_stale(
    state: &CloudServerState,
    tenant_id: &str,
    created: i64,
    plan: kasirmu_core::TenantPlan,
) -> Result<bool, (StatusCode, String)> {
    let Some((watermark_created, _watermark_plan)) =
        read_subscription_watermark(state, tenant_id).await?
    else {
        return Ok(false);
    };
    Ok(created < watermark_created
        || (created == watermark_created && plan == kasirmu_core::TenantPlan::Pro))
}

/// Atomically claim the tenant's subscription ordering watermark for a
/// plan-changing event, returning whether the claim won.
///
/// The claim is ONE conditional upsert: it inserts when no watermark
/// exists, and overwrites only a well-formed watermark that is older
/// than this event, in the same second when this event downgrades
/// (the tie goes to the downgrade), or identical to this event's own
/// stamp — the last case is a Stripe retry of an event that claimed
/// the watermark and then failed before acknowledging, which must be
/// able to re-apply. A newer watermark, a same-second cancellation
/// facing a grant, or a corrupt watermark refuses the claim, and no
/// plan or mapping write follows. Because the comparison and the
/// write are the same statement, concurrent deliveries (including
/// from another cloud instance sharing the Postgres database) cannot
/// both pass and then regress the watermark or the plan in opposite
/// orders; the loser is simply stale. A refused claim re-reads the
/// watermark only to tell stale (acknowledge) from corrupt (500).
pub(super) async fn claim_subscription_watermark(
    state: &CloudServerState,
    tenant_id: &str,
    created: i64,
    plan: kasirmu_core::TenantPlan,
) -> Result<bool, (StatusCode, String)> {
    let key = subscription_watermark_key(tenant_id);
    let value = format!("{created}:{}", plan.as_db_str());
    let claimed: Option<String> = if let Some(pool) = &state.pg {
        let client = pool.get().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to record the subscription ordering watermark: {e}"),
            )
        })?;
        client
            .query_opt(
                "INSERT INTO processed_webhooks (event_id, provider, event_type) VALUES ($1, 'stripe', $2)
                 ON CONFLICT (event_id) DO UPDATE SET event_type = EXCLUDED.event_type
                 WHERE processed_webhooks.event_type ~ '^[0-9]+:(pro|free)$'
                   AND (split_part(processed_webhooks.event_type, ':', 1)::bigint < $3
                        OR (split_part(processed_webhooks.event_type, ':', 1)::bigint = $3
                            AND ($4 = 'free' OR processed_webhooks.event_type = $2)))
                 RETURNING event_type",
                &[&key, &value, &created, &plan.as_db_str()],
            )
            .await
            .map(|row| row.map(|r| r.get::<_, String>(0)))
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to record the subscription ordering watermark: {e}"),
                )
            })?
    } else {
        let conn = state.db.lock().await;
        conn.query_row(
            "INSERT INTO processed_webhooks (event_id, provider, event_type) VALUES (?1, 'stripe', ?2)
             ON CONFLICT(event_id) DO UPDATE SET event_type = excluded.event_type
             WHERE instr(processed_webhooks.event_type, ':') > 1
               AND substr(processed_webhooks.event_type, 1, instr(processed_webhooks.event_type, ':') - 1)
                   NOT GLOB '*[^0-9]*'
               AND substr(processed_webhooks.event_type, instr(processed_webhooks.event_type, ':') + 1)
                   IN ('pro', 'free')
               AND (CAST(substr(processed_webhooks.event_type, 1, instr(processed_webhooks.event_type, ':') - 1) AS INTEGER) < ?3
                    OR (CAST(substr(processed_webhooks.event_type, 1, instr(processed_webhooks.event_type, ':') - 1) AS INTEGER) = ?3
                        AND (?4 = 'free' OR processed_webhooks.event_type = ?2)))
             RETURNING event_type",
            rusqlite::params![key, value, created, plan.as_db_str()],
            |row| row.get::<_, String>(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to record the subscription ordering watermark: {other}"),
            )),
        })?
    };
    if claimed.is_some() {
        return Ok(true);
    }
    // Refused: a readable watermark means this event is stale; a
    // missing or corrupt one is a 500, never a silent acknowledgement
    // of an event whose position cannot be proven.
    match read_subscription_watermark(state, tenant_id).await? {
        Some(_) => Ok(false),
        None => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "subscription ordering watermark is unreadable".into(),
        )),
    }
}

/// Write the tenant's plan on whichever backend is configured.
pub(super) async fn write_tenant_plan(
    state: &CloudServerState,
    tenant_id: &str,
    plan: kasirmu_core::TenantPlan,
) -> Result<(), (StatusCode, String)> {
    if let Some(pool) = &state.pg {
        kasirmu_api::pg::set_tenant_plan(pool, tenant_id, plan)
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
            .set_tenant_plan(tenant_id, plan)
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to set tenant plan: {e}"),
                )
            })?;
    }
    Ok(())
}

/// After this event's plan write, confirm the watermark still names
/// this event; if a newer event claimed it meanwhile, this write may
/// have landed after the newer event's plan write, so re-apply the
/// watermark's plan and re-check. Each pass either settles or a
/// strictly newer claim has landed, and the newest claim's own
/// handler performs the same reconciliation, so the settled plan is
/// the newest claimed event's even when deliveries overlap. The pass
/// bound only guards a pathological claim stream: exhausting it 500s
/// and Stripe's retry re-enters through the claim, which by then
/// reads this event as stale while the newest handler settles.
pub(super) async fn reconcile_plan_with_watermark(
    state: &CloudServerState,
    tenant_id: &str,
    created: i64,
    plan: kasirmu_core::TenantPlan,
) -> Result<(), (StatusCode, String)> {
    // `applied` is the watermark stamp whose plan this handler last
    // wrote (its own, then each superseding watermark it repairs to).
    // Settled means a read after that write still names the same
    // stamp: no newer claim landed in between, and any claim that
    // lands later writes its own plan after this one.
    let mut applied = (created, plan);
    for _ in 0..16 {
        let Some(watermark) = read_subscription_watermark(state, tenant_id).await? else {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "subscription ordering watermark is unreadable".into(),
            ));
        };
        if watermark == applied {
            return Ok(());
        }
        write_tenant_plan(state, tenant_id, watermark.1).await?;
        applied = watermark;
    }
    Err((
        StatusCode::INTERNAL_SERVER_ERROR,
        "subscription plan did not settle against the ordering watermark".into(),
    ))
}

/// Synthetic `processed_webhooks` key holding one Stripe customer's
/// mapping ordering watermark. The plan watermark above is per
/// tenant, so it cannot order events for different tenants naming
/// the same customer (a reassigned customer, or an older tenant's
/// first event delivered late): without this claim the mapping
/// upsert is unconditional last-writer-wins and an older event can
/// remap the customer back, sending every later customer-only event
/// to the wrong tenant. The row's `event_type` carries
/// `"<created>:<tenant_id>"` for the newest event that named the
/// customer.
pub(super) fn customer_mapping_watermark_key(customer: &str) -> String {
    format!("stripe-customer-mapping-watermark:{customer}")
}

/// Parse a stored customer-mapping watermark `"<created>:<tenant>"`.
/// Anything else is corrupt and parses to `None`; callers fail
/// closed rather than guessing an order that could bind the
/// customer to the wrong tenant.
fn parse_customer_mapping_watermark(value: &str) -> Option<(i64, String)> {
    let (created, tenant) = value.split_once(':')?;
    if created.is_empty() || !created.bytes().all(|b| b.is_ascii_digit()) || tenant.is_empty() {
        return None;
    }
    Some((created.parse::<i64>().ok()?, tenant.to_owned()))
}

/// Read the customer's mapping ordering watermark: `Ok(None)` when
/// no metadata-carrying event has ever named the customer, a 500
/// when the stored row is unreadable.
pub(super) async fn read_customer_mapping_watermark(
    state: &CloudServerState,
    customer: &str,
) -> Result<Option<(i64, String)>, (StatusCode, String)> {
    let key = customer_mapping_watermark_key(customer);
    let stored: Option<Option<String>> = if let Some(pool) = &state.pg {
        let client = pool.get().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to read the customer mapping watermark: {e}"),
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
                    format!("failed to read the customer mapping watermark: {e}"),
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
                format!("failed to read the customer mapping watermark: {other}"),
            )),
        })?
    };
    let Some(stored) = stored else {
        return Ok(None);
    };
    stored
        .as_deref()
        .and_then(parse_customer_mapping_watermark)
        .map(Some)
        .ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "customer mapping watermark is unreadable".into(),
            )
        })
}

/// Atomically claim the customer's mapping ordering watermark for
/// the event naming `(customer, tenant)` at `created`, returning
/// whether the claim won. One conditional upsert, mirroring
/// [`claim_subscription_watermark`]: it overwrites only an older
/// stamp, or its own identical stamp (a retry of an event that
/// claimed and then failed before acknowledging). A newer stamp --
/// including a same-second event naming a different tenant, where
/// the first claim wins the tie -- refuses, and no mapping write
/// follows. A refused claim re-reads only to tell stale from
/// corrupt (500).
pub(super) async fn claim_customer_mapping_watermark(
    state: &CloudServerState,
    customer: &str,
    tenant: &str,
    created: i64,
) -> Result<bool, (StatusCode, String)> {
    let key = customer_mapping_watermark_key(customer);
    let value = format!("{created}:{tenant}");
    let claimed: Option<String> = if let Some(pool) = &state.pg {
        let client = pool.get().await.map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to record the customer mapping watermark: {e}"),
            )
        })?;
        client
            .query_opt(
                "INSERT INTO processed_webhooks (event_id, provider, event_type) VALUES ($1, 'stripe', $2)
                 ON CONFLICT (event_id) DO UPDATE SET event_type = EXCLUDED.event_type
                 WHERE processed_webhooks.event_type ~ '^[0-9]+:'
                   AND length(processed_webhooks.event_type)
                       > length(split_part(processed_webhooks.event_type, ':', 1)) + 1
                   AND (split_part(processed_webhooks.event_type, ':', 1)::bigint < $3
                        OR (split_part(processed_webhooks.event_type, ':', 1)::bigint = $3
                            AND processed_webhooks.event_type = $2))
                 RETURNING event_type",
                &[&key, &value, &created],
            )
            .await
            .map(|row| row.map(|r| r.get::<_, String>(0)))
            .map_err(|e| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("failed to record the customer mapping watermark: {e}"),
                )
            })?
    } else {
        let conn = state.db.lock().await;
        conn.query_row(
            "INSERT INTO processed_webhooks (event_id, provider, event_type) VALUES (?1, 'stripe', ?2)
             ON CONFLICT(event_id) DO UPDATE SET event_type = excluded.event_type
             WHERE instr(processed_webhooks.event_type, ':') > 1
               AND substr(processed_webhooks.event_type, 1, instr(processed_webhooks.event_type, ':') - 1)
                   NOT GLOB '*[^0-9]*'
               AND substr(processed_webhooks.event_type, instr(processed_webhooks.event_type, ':') + 1) <> ''
               AND (CAST(substr(processed_webhooks.event_type, 1, instr(processed_webhooks.event_type, ':') - 1) AS INTEGER) < ?3
                    OR (CAST(substr(processed_webhooks.event_type, 1, instr(processed_webhooks.event_type, ':') - 1) AS INTEGER) = ?3
                        AND processed_webhooks.event_type = ?2))
             RETURNING event_type",
            rusqlite::params![key, value, created],
            |row| row.get::<_, String>(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("failed to record the customer mapping watermark: {other}"),
            )),
        })?
    };
    if claimed.is_some() {
        return Ok(true);
    }
    match read_customer_mapping_watermark(state, customer).await? {
        Some(_) => Ok(false),
        None => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "customer mapping watermark is unreadable".into(),
        )),
    }
}

/// Record the `stripe_customers` mapping an event named, ordered
/// by the event's `created` stamp across tenants: claim the
/// per-customer watermark first, write the mapping only when the
/// claim wins, then reconcile -- a newer event may have claimed
/// while this one was writing, in which case this write may have
/// landed after the newer event's, so re-apply the watermark's
/// tenant and re-check (mirroring [`reconcile_plan_with_watermark`]).
/// A refused claim is an older event naming a customer a newer
/// event already bound: the mapping is left untouched and the
/// caller proceeds with its own tenant's plan handling.
pub(super) async fn record_customer_mapping_ordered(
    state: &CloudServerState,
    customer: &str,
    tenant: &str,
    created: i64,
) -> Result<(), (StatusCode, String)> {
    if !claim_customer_mapping_watermark(state, customer, tenant, created).await? {
        tracing::warn!(
            customer,
            tenant,
            created,
            "older stripe event named a customer a newer event already bound -- mapping left unchanged"
        );
        return Ok(());
    }
    super::record_stripe_customer_mapping(state, customer, tenant).await?;
    let mut applied = (created, tenant.to_owned());
    for _ in 0..16 {
        let Some(watermark) = read_customer_mapping_watermark(state, customer).await? else {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "customer mapping watermark is unreadable".into(),
            ));
        };
        if watermark == applied {
            return Ok(());
        }
        super::record_stripe_customer_mapping(state, customer, &watermark.1).await?;
        applied = watermark;
    }
    Err((
        StatusCode::INTERNAL_SERVER_ERROR,
        "customer mapping did not settle against its ordering watermark".into(),
    ))
}
