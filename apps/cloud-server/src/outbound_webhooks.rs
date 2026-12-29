//! Outbound webhooks (cloud surface only): endpoint registry, sync-push
//! fan-out, and signed delivery through the transactional outbox
//! (ADR #43 D7).
//!
//! Flow: `push_handler` accepts a batch of offline-queue items →
//! [`fanout`] enqueues one `webhook` outbox entry per (item, matching
//! endpoint) pair → the outbox drainer delivers each via
//! [`deliver_webhook`] (HMAC-SHA256-signed POST, retry/backoff/
//! dead-letter inherited from the outbox). Merchants manage endpoints
//! through the admin-key-gated `/api/webhooks` router ([`outbound_router`]).
//!
//! The desktop local API deliberately does NOT embed this module: a
//! loopback POS must not gain unsolicited outbound network paths.
//! Scripts against the desktop surface poll (guide §7.4).
//!
//! Invariant (SSRF): a webhook POST only ever reaches a public unicast
//! address. Every send goes through [`validate_destination`], which parses the
//! URL, refuses userinfo and non-http(s) schemes, resolves the host, and
//! rejects the request when ANY answer is private, loopback, link-local,
//! CGNAT, ULA, multicast or a documentation/broadcast range. The validated
//! addresses are then pinned into a per-request client (no re-resolution), and
//! that client follows no redirects — a 302 is a delivery failure, so a
//! public host cannot bounce a request onto an internal one.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{delete, get};
use axum::{Json, Router};
use foundation::identity::classify_identity;
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use tokio::sync::Mutex;

use crate::outbox::DeliverFuture;

/// Outbox topic distinguishing webhook entries from `email_report`.
pub const TOPIC: &str = "webhook";

/// Queue actions that generate webhook events (v1 vocabulary). The
/// event `type` is the action string itself — one contract, no aliasing.
pub const EVENT_ACTIONS: &[&str] = &[
    "complete_sale",
    "void_sale",
    "refund_sale",
    "product.created",
    "stock.adjusted",
    "stock.movement",
];

/// Wildcard subscription: an endpoint whose `events` list contains this
/// entry receives every [`EVENT_ACTIONS`] event.
pub const WILDCARD: &str = "*";

/// True when `action` is part of the webhook event vocabulary.
pub fn is_event_action(action: &str) -> bool {
    EVENT_ACTIONS.contains(&action)
}

// ── Registry types ────────────────────────────────────────────────────

/// A registered webhook endpoint. The signing `secret` is returned only
/// at creation time; listings omit it entirely rather than returning a
/// redacted copy (there is no `WebhookEndpoint::redacted` — the list
/// handlers simply do not select the column).
#[derive(Debug, Clone, Serialize)]
pub struct WebhookEndpoint {
    pub id: String,
    pub tenant_id: String,
    pub url: String,
    /// Subscribed event actions, or `[WILDCARD]`.
    pub events: Vec<String>,
    pub active: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// One row decoded from `webhook_endpoints` (secret included — internal
/// fan-out use only; never serialize this shape).
struct EndpointRow {
    id: String,
    tenant_id: String,
    url: String,
    secret: String,
    events: Vec<String>,
    active: bool,
    created_at: String,
    updated_at: String,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for EndpointRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EndpointRow")
            .field("id", &self.id)
            .field("tenant_id", &self.tenant_id)
            .field("url", &self.url)
            .field("secret", &"<redacted>")
            .field("events", &self.events)
            .field("active", &self.active)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

impl EndpointRow {
    fn public(&self) -> WebhookEndpoint {
        WebhookEndpoint {
            id: self.id.clone(),
            tenant_id: self.tenant_id.clone(),
            url: self.url.clone(),
            events: self.events.clone(),
            active: self.active,
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
        }
    }
}

/// Validate a webhook target URL shape: http(s) only, non-empty host, no
/// embedded whitespace, bounded length. This is the registration-time check
/// so a typo fails at create time — it is NOT the SSRF gate.
///
/// Whether the destination may actually be contacted is decided per send by
/// [`validate_destination`], which resolves the host and refuses private,
/// loopback, link-local, CGNAT, ULA, multicast and metadata addresses. A
/// private literal therefore registers but every delivery is refused (loudly,
/// as a blocked outbox row) — shape checks alone cannot make that call, since
/// a public name can resolve to a private address later.
pub fn validate_url(url: &str) -> Result<(), String> {
    if url.len() > 2048 {
        return Err("url too long (max 2048 chars)".into());
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or("url must start with http:// or https://")?;
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .ok_or("url has no host")?;
    if host.is_empty() {
        return Err("url has no host".into());
    }
    if url.chars().any(char::is_whitespace) {
        return Err("url must not contain whitespace".into());
    }
    Ok(())
}

/// Validate an event list: non-empty, each entry `*` or a known action.
pub fn validate_events(events: &[String]) -> Result<(), String> {
    if events.is_empty() {
        return Err("events must not be empty (use [\"*\"] for all)".into());
    }
    for e in events {
        if e != WILDCARD && !is_event_action(e) {
            return Err(format!(
                "unknown event: {e} (vocabulary: {EVENT_ACTIONS:?}, \"*\"))"
            ));
        }
    }
    Ok(())
}

/// Validate a tenant identity for the registry verbs.
///
/// A blank tenant is not an identity: an endpoint registered under ""
/// (or whitespace) can never match a fan-out for a real tenant, so the
/// 201 + one-time secret would certify a silently dead subscription.
/// A padded tenant (" t-1 ") is the same orphan under a look-alike
/// key, and so is one carrying interior whitespace or a control
/// character: no producer mints such a tenant id. All refuse loudly
/// instead of being trimmed into a tenant the caller did not name.
/// The classification is the foundation identity seam's; only the
/// error wording is this module's.
pub fn validate_tenant_id(tenant_id: &str) -> Result<(), String> {
    classify_identity(tenant_id).map_err(|_fault| {
        "tenant_id must be a non-blank identity without surrounding whitespace".to_string()
    })
}

/// Generate a per-endpoint signing secret (32 hex chars from a v4 UUID;
/// 122 CSPRNG bits — HMAC key material, never reused across endpoints).
fn new_secret() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// True when `endpoint` subscribes to `event`.
fn endpoint_matches(endpoint: &EndpointRow, event: &str) -> bool {
    endpoint.active
        && (endpoint.events.iter().any(|e| e == WILDCARD)
            || endpoint.events.iter().any(|e| e == event))
}

// ── Registry CRUD — SQLite ────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn row_to_endpoint(
    id: String,
    tenant_id: String,
    url: String,
    secret: String,
    events_json: String,
    active: i64,
    created_at: String,
    updated_at: String,
) -> EndpointRow {
    // A corrupt `events_json` must NOT become the WILDCARD. `endpoint_matches`
    // (:147-151) reads `*` as "this endpoint subscribes to every event", so
    // defaulting to it turns a data-integrity failure into the BROADEST possible
    // subscription: a customer who deliberately subscribed to one action silently
    // starts receiving every event, including ones from other domains.
    //
    // An empty list is the conservative direction — it delivers nothing, which is
    // the failure the endpoint's owner can SEE and fix, rather than one they cannot.
    // The write path already validates (`validate_events`, :126) and serialises with
    // `?` (:194), so reaching this needs external tampering or a schema change, and
    // the warn is what makes that visible instead of silently widening delivery.
    let events = match serde_json::from_str::<Vec<String>>(&events_json) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                endpoint_id = %id,
                error = %e,
                "endpoint events_json is unreadable; subscribing to no events until it is repaired"
            );
            Vec::new()
        }
    };
    // Exact boolean, fail-closed: the CHECK refuses a corrupt
    // `active` at write, so one here is tampered material; warn
    // and deliver nothing rather than project 2/-1 as subscribed.
    let active = foundation::boolean::exact("active", active).unwrap_or_else(|e| {
        tracing::warn!(endpoint_id = %id, error = %e,
            "endpoint active flag is corrupt; treating as inactive until repaired");
        false
    });
    EndpointRow {
        id,
        tenant_id,
        url,
        secret,
        events,
        active,
        created_at,
        updated_at,
    }
}

const ENDPOINT_COLUMNS: &str = "id, tenant_id, url, secret, events, active, created_at, updated_at";

/// Register an endpoint (SQLite backend). Returns the row plus the
/// plaintext secret (shown exactly once).
pub fn create_endpoint_sqlite(
    conn: &rusqlite::Connection,
    tenant_id: &str,
    url: &str,
    events: &[String],
) -> Result<(WebhookEndpoint, String), String> {
    validate_tenant_id(tenant_id)?;
    validate_url(url)?;
    validate_events(events)?;
    let id = uuid::Uuid::now_v7().to_string();
    let secret = new_secret();
    let now = chrono::Utc::now().to_rfc3339();
    let events_json = serde_json::to_string(events).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO webhook_endpoints (id, tenant_id, url, secret, events, active, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?6)",
        params![id, tenant_id, url, secret, events_json, now],
    )
    .map_err(|e| format!("webhook endpoint insert failed: {e}"))?;
    Ok((
        WebhookEndpoint {
            id,
            tenant_id: tenant_id.to_string(),
            url: url.to_string(),
            events: events.to_vec(),
            active: true,
            created_at: now.clone(),
            updated_at: now,
        },
        secret,
    ))
}

/// List a tenant's endpoints, secrets redacted (SQLite backend).
pub fn list_endpoints_sqlite(
    conn: &rusqlite::Connection,
    tenant_id: &str,
) -> Result<Vec<WebhookEndpoint>, String> {
    validate_tenant_id(tenant_id)?;
    let sql = format!(
        "SELECT {ENDPOINT_COLUMNS} FROM webhook_endpoints WHERE tenant_id = ?1 ORDER BY created_at"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("webhook list prepare failed: {e}"))?;
    let rows = stmt
        .query_map(params![tenant_id], |r| {
            Ok(row_to_endpoint(
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })
        .map_err(|e| format!("webhook list query failed: {e}"))?;
    rows.map(|r| r.map_err(|e| e.to_string()).map(|row| row.public()))
        .collect()
}

/// Delete an endpoint by (tenant, id). Returns false when not found.
pub fn delete_endpoint_sqlite(
    conn: &rusqlite::Connection,
    tenant_id: &str,
    id: &str,
) -> Result<bool, String> {
    validate_tenant_id(tenant_id)?;
    let n = conn
        .execute(
            "DELETE FROM webhook_endpoints WHERE tenant_id = ?1 AND id = ?2",
            params![tenant_id, id],
        )
        .map_err(|e| format!("webhook delete failed: {e}"))?;
    Ok(n > 0)
}

fn active_endpoints_sqlite(
    conn: &rusqlite::Connection,
    tenant_id: &str,
) -> Result<Vec<EndpointRow>, String> {
    let sql = format!(
        "SELECT {ENDPOINT_COLUMNS} FROM webhook_endpoints WHERE tenant_id = ?1 AND active = 1"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("webhook fanout prepare failed: {e}"))?;
    let rows = stmt
        .query_map(params![tenant_id], |r| {
            Ok(row_to_endpoint(
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })
        .map_err(|e| format!("webhook fanout query failed: {e}"))?;
    rows.map(|r| r.map_err(|e| e.to_string())).collect()
}

// ── Registry CRUD — PostgreSQL ────────────────────────────────────────

/// Register an endpoint (Postgres backend).
pub async fn create_endpoint_pg(
    pool: &deadpool_postgres::Pool,
    tenant_id: &str,
    url: &str,
    events: &[String],
) -> Result<(WebhookEndpoint, String), String> {
    validate_tenant_id(tenant_id)?;
    validate_url(url)?;
    validate_events(events)?;
    let id = uuid::Uuid::now_v7().to_string();
    let secret = new_secret();
    let now = chrono::Utc::now().to_rfc3339();
    let events_json = serde_json::to_string(events).map_err(|e| e.to_string())?;
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    // webhook_endpoints is RLS-protected: the policy's WITH CHECK needs the
    // tenant GUC set in THIS transaction, or a FORCEd cutover rejects the row.
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| format!("webhook tenant scope failed: {e}"))?;
    tx.execute(
        "INSERT INTO webhook_endpoints (id, tenant_id, url, secret, events, active, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, 1, $6, $6)",
        &[&id, &tenant_id, &url, &secret, &events_json, &now],
    )
    .await
    .map_err(|e| format!("webhook endpoint insert failed: {e}"))?;
    tx.commit()
        .await
        .map_err(|e| format!("webhook endpoint commit failed: {e}"))?;
    Ok((
        WebhookEndpoint {
            id,
            tenant_id: tenant_id.to_string(),
            url: url.to_string(),
            events: events.to_vec(),
            active: true,
            created_at: now.clone(),
            updated_at: now,
        },
        secret,
    ))
}

/// List a tenant's endpoints (Postgres backend), secrets redacted.
pub async fn list_endpoints_pg(
    pool: &deadpool_postgres::Pool,
    tenant_id: &str,
) -> Result<Vec<WebhookEndpoint>, String> {
    validate_tenant_id(tenant_id)?;
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| format!("webhook tenant scope failed: {e}"))?;
    let sql = format!(
        "SELECT {ENDPOINT_COLUMNS} FROM webhook_endpoints WHERE tenant_id = $1 ORDER BY created_at"
    );
    let out: Vec<WebhookEndpoint> = {
        let rows = tx
            .query(&sql, &[&tenant_id])
            .await
            .map_err(|e| format!("webhook list query failed: {e}"))?;
        rows.iter()
            .map(|r| {
                row_to_endpoint(
                    r.get(0),
                    r.get(1),
                    r.get(2),
                    r.get(3),
                    r.get(4),
                    r.get::<_, i64>(5),
                    r.get(6),
                    r.get(7),
                )
                .public()
            })
            .collect()
    };
    tx.commit()
        .await
        .map_err(|e| format!("webhook list commit failed: {e}"))?;
    Ok(out)
}

/// Delete an endpoint (Postgres backend). Returns false when not found.
pub async fn delete_endpoint_pg(
    pool: &deadpool_postgres::Pool,
    tenant_id: &str,
    id: &str,
) -> Result<bool, String> {
    validate_tenant_id(tenant_id)?;
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| format!("webhook tenant scope failed: {e}"))?;
    let n = tx
        .execute(
            "DELETE FROM webhook_endpoints WHERE tenant_id = $1 AND id = $2",
            &[&tenant_id, &id],
        )
        .await
        .map_err(|e| format!("webhook delete failed: {e}"))?;
    tx.commit()
        .await
        .map_err(|e| format!("webhook delete commit failed: {e}"))?;
    Ok(n > 0)
}

async fn active_endpoints_pg(
    pool: &deadpool_postgres::Pool,
    tenant_id: &str,
) -> Result<Vec<EndpointRow>, String> {
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| format!("webhook tenant scope failed: {e}"))?;
    let sql = format!(
        "SELECT {ENDPOINT_COLUMNS} FROM webhook_endpoints WHERE tenant_id = $1 AND active = 1"
    );
    let out: Vec<EndpointRow> = {
        let rows = tx
            .query(&sql, &[&tenant_id])
            .await
            .map_err(|e| format!("webhook fanout query failed: {e}"))?;
        rows.iter()
            .map(|r| {
                row_to_endpoint(
                    r.get(0),
                    r.get(1),
                    r.get(2),
                    r.get(3),
                    r.get(4),
                    r.get::<_, i64>(5),
                    r.get(6),
                    r.get(7),
                )
            })
            .collect()
    };
    tx.commit()
        .await
        .map_err(|e| format!("webhook fanout commit failed: {e}"))?;
    Ok(out)
}

// ── Fan-out ───────────────────────────────────────────────────────────

/// One accepted sync-push item, pre-filtered to event actions.
pub struct AcceptedItem<'a> {
    pub item_id: &'a str,
    pub action: &'a str,
    pub payload: &'a str,
    pub created_at: &'a str,
}

/// Enqueue one `webhook` outbox entry per (item, matching endpoint)
/// pair, dispatching on the active data backend.
///
/// Atomicity note (v1): this runs in its own transaction immediately
/// AFTER the push batch committed — a crash in the window between loses
/// the fan-out for that batch (the items themselves are durable and
/// visible via pull). Same-transaction enqueue would require threading
/// the endpoint lookup into `push_batch`'s fast/fallback paths; not
/// worth the coupling until delivery proves loss-sensitive.
///
/// Returns the number of outbox entries enqueued.
pub async fn fanout(
    db: &Arc<Mutex<rusqlite::Connection>>,
    pg: &Option<deadpool_postgres::Pool>,
    tenant_id: &str,
    items: &[AcceptedItem<'_>],
) -> Result<usize, String> {
    if items.is_empty() {
        return Ok(0);
    }
    match pg {
        Some(pool) => {
            let endpoints = active_endpoints_pg(pool, tenant_id).await?;
            fanout_inner(items, &endpoints, |payload| {
                let pool = pool.clone();
                Box::pin(async move {
                    let mut client = pool.get().await.map_err(|e| e.to_string())?;
                    let tx = client.transaction().await.map_err(|e| e.to_string())?;
                    crate::outbox::enqueue_pg(&tx, TOPIC, &payload, 5, 0).await?;
                    tx.commit().await.map_err(|e| e.to_string())?;
                    Ok(())
                })
            })
            .await
        }
        None => {
            let endpoints = {
                let conn = db.lock().await;
                active_endpoints_sqlite(&conn, tenant_id)?
            };
            fanout_inner(items, &endpoints, |payload| {
                let db = db.clone();
                Box::pin(async move {
                    let conn = db.lock().await;
                    crate::outbox::enqueue_sqlite(&conn, TOPIC, &payload, 5, 0)?;
                    Ok(())
                })
            })
            .await
        }
    }
}

/// Backend-agnostic fan-out core: build payloads, call `enqueue` per match.
async fn fanout_inner<F, Fut>(
    items: &[AcceptedItem<'_>],
    endpoints: &[EndpointRow],
    enqueue: F,
) -> Result<usize, String>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let mut count = 0usize;
    for item in items {
        if !is_event_action(item.action) {
            continue;
        }
        // Parse the queue payload as JSON; malformed payloads still fan
        // out with the raw string under `data_raw` so receivers never
        // lose an event to a serialization accident.
        let data: serde_json::Value = serde_json::from_str(item.payload)
            .unwrap_or_else(|_| serde_json::json!({ "data_raw": item.payload }));
        for ep in endpoints {
            if !endpoint_matches(ep, item.action) {
                continue;
            }
            let payload = serde_json::json!({
                "url": ep.url,
                "secret": ep.secret,
                "event": item.action,
                "event_id": uuid::Uuid::now_v7().to_string(),
                "item_id": item.item_id,
                "occurred_at": item.created_at,
                "tenant_id": ep.tenant_id,
                "data": data,
            })
            .to_string();
            enqueue(payload).await?;
            count += 1;
        }
    }
    Ok(count)
}

// ── Delivery ──────────────────────────────────────────────────────────

/// Compute the `X-OZ-Signature` value for a delivery body:
/// `sha256=<hex HMAC-SHA256(key = secret, msg = body)>`.
pub fn signature(secret: &str, body: &[u8]) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length"); // INVARIANT: HMAC keys are any-length
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

/// Constant-time signature check (receiver-side reference implementation
/// for tests and docs).
#[allow(dead_code)] // exercised by tests; documents what receivers should do
pub fn verify_signature(secret: &str, body: &[u8], header: &str) -> bool {
    let expected = signature(secret, body);
    constant_time_eq(expected.as_bytes(), header.as_bytes())
}

#[allow(dead_code)] // companion of verify_signature
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut acc = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        acc |= x ^ y;
    }
    acc == 0
}

/// One signed POST, parsed from an outbox payload but not yet addressed to a
/// vetted destination. Split out so the wire path can be tested without
/// weakening validate_destination.
struct DeliveryPlan {
    url: String,
    event: String,
    event_id: String,
    body: String,
    signature: String,
}

/// Parse an outbox payload into the request that will be signed and sent.
fn plan_delivery(payload: &str) -> Result<DeliveryPlan, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(payload).map_err(|e| format!("webhook payload parse: {e}"))?;
    let url = parsed["url"]
        .as_str()
        .ok_or("webhook payload missing url")?;
    let secret = parsed["secret"]
        .as_str()
        .ok_or("webhook payload missing secret")?;
    let event = parsed["event"]
        .as_str()
        .ok_or("webhook payload missing event")?;
    // The producer (fanout_inner) always embeds these fields, so a
    // payload without them is corrupt. Refuse by name, like url/secret/
    // event above, rather than signing a body with a null id/tenant:
    // that would destroy the receiver's dedupe key and tenant
    // attribution while the outbox marks the event sent.
    let event_id = parsed["event_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or("webhook payload missing event_id")?;
    let occurred_at = parsed["occurred_at"]
        .as_str()
        .ok_or("webhook payload missing occurred_at")?;
    let tenant_id = parsed["tenant_id"]
        .as_str()
        .ok_or("webhook payload missing tenant_id")?;
    // `data` may legitimately be JSON null (a queue payload of `null`
    // fans out as data:null), so presence of the key is the contract.
    let data = parsed
        .get("data")
        .ok_or("webhook payload missing data")?
        .clone();

    let body = serde_json::json!({
        "id": event_id,
        "type": event,
        "occurred_at": occurred_at,
        "tenant_id": tenant_id,
        "data": data,
    })
    .to_string();
    let signature = signature(secret, body.as_bytes());

    Ok(DeliveryPlan {
        url: url.to_owned(),
        event: event.to_owned(),
        event_id: event_id.to_owned(),
        body,
        signature,
    })
}

// -- Destination policy (SSRF) -----------------------------------------

/// Response bytes read (and discarded) from a receiver. Delivery is decided by
/// the status alone: the body is never logged, stored, or echoed, because for a
/// tenant-chosen endpoint it is at best an oracle and may carry internal data.
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// A fresh resolution of host:port into raw addresses.
type ResolveFuture =
    Pin<Box<dyn std::future::Future<Output = std::io::Result<Vec<IpAddr>>> + Send>>;

/// Production resolver: the system one. Unit tests inject a fake through the
/// same seam so no real DNS is touched.
fn resolve_system(host: &str, port: u16) -> ResolveFuture {
    let host = host.to_owned();
    Box::pin(async move {
        Ok(tokio::net::lookup_host((host.as_str(), port))
            .await?
            .map(|sa| sa.ip())
            .collect())
    })
}

/// Where a vetted request may connect: the URL host plus the exact addresses
/// that passed is_public_unicast. The client is pinned to these so a DNS answer
/// that changes between validation and connect cannot swap in a private target.
#[derive(Debug)]
struct Destination {
    host: String,
    addrs: Vec<SocketAddr>,
}

/// Why an outbound webhook destination was refused.
///
/// Deliberately carries no address and no resolved value: this string becomes
/// the outbox last_error and the delivery log line, and neither may echo an
/// internal IP back. The code is the whole message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockedDestination {
    /// The URL did not parse, or has no usable port.
    UnparseableUrl,
    /// Scheme is not http/https.
    Scheme,
    /// The URL embeds credentials (userinfo).
    UserInfo,
    /// The URL has no host component.
    MissingHost,
    /// The hostname did not resolve at all.
    Unresolvable,
    /// At least one resolved address is not public unicast.
    NonPublicAddress,
}

impl BlockedDestination {
    /// Stable machine-readable code (safe to log and to store).
    fn code(self) -> &'static str {
        match self {
            Self::UnparseableUrl => "unparseable_url",
            Self::Scheme => "scheme_not_http",
            Self::UserInfo => "userinfo_present",
            Self::MissingHost => "missing_host",
            Self::Unresolvable => "unresolvable_host",
            Self::NonPublicAddress => "non_public_address",
        }
    }
}

impl std::fmt::Display for BlockedDestination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "webhook destination blocked: {}", self.code())
    }
}

/// True when the request may leave the server: a global unicast address.
///
/// The check is on the parsed IpAddr, never on a host string: the URL parser
/// normalises numeric forms (http://2130706433/ is 127.0.0.1) and a prefix test
/// on text is spoofable. IPv4-mapped IPv6 (::ffff:a.b.c.d) is judged as the
/// embedded IPv4, and the IPv4-embedding transition prefixes (6to4, NAT64) are
/// judged by the target they encode.
fn is_public_unicast(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_public_v4(v4),
            None => is_public_v6(v6),
        },
    }
}

/// Non-public IPv4 ranges as `(network, prefix length)`: this-host, private,
/// CGNAT, loopback, link-local, documentation, benchmark, multicast and
/// reserved space. The last entry is 224.0.0.0/3, covering both the
/// 224.0.0.0/4 multicast block and 240.0.0.0/4 reserved (incl. broadcast).
const NON_PUBLIC_V4_RANGES: &[(u32, u8)] = &[
    (0x0000_0000, 8),  // 0.0.0.0/8 "this network"
    (0x0a00_0000, 8),  // 10.0.0.0/8
    (0x6440_0000, 10), // 100.64.0.0/10 CGNAT
    (0x7f00_0000, 8),  // 127.0.0.0/8 loopback
    (0xa9fe_0000, 16), // 169.254.0.0/16 link-local (cloud metadata)
    (0xac10_0000, 12), // 172.16.0.0/12
    (0xc000_0000, 24), // 192.0.0.0/24 IETF protocol assignments
    (0xc000_0200, 24), // 192.0.2.0/24 TEST-NET-1
    (0xc0a8_0000, 16), // 192.168.0.0/16
    (0xc612_0000, 15), // 198.18.0.0/15 benchmark
    (0xc633_6400, 24), // 198.51.100.0/24 TEST-NET-2
    (0xcb00_7100, 24), // 203.0.113.0/24 TEST-NET-3
    (0xe000_0000, 3),  // 224.0.0.0/3 multicast + reserved
];

/// True unless `ip` falls in one of [`NON_PUBLIC_V4_RANGES`].
fn is_public_v4(ip: Ipv4Addr) -> bool {
    let addr = u32::from(ip);
    !NON_PUBLIC_V4_RANGES.iter().any(|&(network, prefix)| {
        let mask = u32::MAX << (32 - u32::from(prefix));
        addr & mask == network
    })
}

/// Non-public IPv6: unspecified, loopback, ULA, link-local, multicast and the
/// documentation prefix, plus transition prefixes whose embedded IPv4 target is
/// non-public.
fn is_public_v6(ip: Ipv6Addr) -> bool {
    if ip.is_unspecified() || ip.is_loopback() {
        return false;
    }
    let s = ip.segments();
    if v6_non_public_prefix(&s) {
        return false;
    }
    if let Some(v4) = v6_embedded_v4(&s) {
        return is_public_v4(v4);
    }
    true
}

/// Prefixes that are never a public webhook destination: ULA, link-local,
/// multicast, documentation, local-use NAT64, IPv4-compatible, Teredo.
fn v6_non_public_prefix(s: &[u16; 8]) -> bool {
    (s[0] & 0xfe00) == 0xfc00 // fc00::/7 unique local
        || (s[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
        || (s[0] & 0xff00) == 0xff00 // ff00::/8 multicast
        || (s[0] == 0x2001 && s[1] == 0x0db8) // 2001:db8::/32 documentation
        // 64:ff9b:1::/48 local-use NAT64 (RFC 8215): embedding format
        // depends on the translator, so no address in it can be vetted.
        || (s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 1)
        // ::/96 deprecated IPv4-compatible range.
        || (s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0)
        // Teredo 2001:0000::/32 tunnelling prefix.
        || (s[0] == 0x2001 && s[1] == 0)
}

/// Transition prefixes carrying an embedded IPv4 target: 6to4
/// (2002::/16, target in bits 16..48) and NAT64 (64:ff9b::/96, target
/// in the last 32 bits).
fn v6_embedded_v4(s: &[u16; 8]) -> Option<Ipv4Addr> {
    if s[0] == 0x2002 {
        return Some(Ipv4Addr::new(
            (s[1] >> 8) as u8,
            s[1] as u8,
            (s[2] >> 8) as u8,
            s[2] as u8,
        ));
    }
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0 {
        return Some(Ipv4Addr::new(
            (s[6] >> 8) as u8,
            s[6] as u8,
            (s[7] >> 8) as u8,
            s[7] as u8,
        ));
    }
    None
}

/// True when host is an IP literal (no DNS involved, so nothing to pin).
fn host_is_literal(host: &str) -> bool {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .is_ok()
}

/// Parse, vet and resolve one webhook URL.
///
/// Order matters: shape first (cheap, no I/O), then DNS, then address
/// classification. The resolver is a parameter so tests never touch real DNS.
async fn validate_destination<F>(
    raw_url: &str,
    resolve: F,
) -> Result<Destination, BlockedDestination>
where
    F: Fn(&str, u16) -> ResolveFuture,
{
    let url = reqwest::Url::parse(raw_url).map_err(|_| BlockedDestination::UnparseableUrl)?;
    match url.scheme() {
        "http" | "https" => {}
        _ => return Err(BlockedDestination::Scheme),
    }
    // Credentials in the URL would be forwarded to the target and are never
    // part of the webhook contract.
    if !url.username().is_empty() || url.password().is_some() {
        return Err(BlockedDestination::UserInfo);
    }
    let host = url
        .host_str()
        .ok_or(BlockedDestination::MissingHost)?
        .to_owned();
    if host.is_empty() {
        return Err(BlockedDestination::MissingHost);
    }
    // Any port is allowed: merchants legitimately receive on non-default ports.
    // The address checks, not the port, are the boundary.
    let port = url
        .port_or_known_default()
        .ok_or(BlockedDestination::UnparseableUrl)?;

    // A literal host needs no DNS: classify it directly. The URL parser has
    // already normalised numeric IPv4 forms, so this sees 127.0.0.1 for
    // http://2130706433/.
    let literal: Option<IpAddr> = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .ok();
    let ips: Vec<IpAddr> = match literal {
        Some(ip) => vec![ip],
        None => resolve(&host, port)
            .await
            .map_err(|_| BlockedDestination::Unresolvable)?,
    };
    if ips.is_empty() {
        return Err(BlockedDestination::Unresolvable);
    }
    // ANY non-public answer fails the send: a mixed answer set is exactly how a
    // rebind hides a private target behind a first-address-only check.
    if ips.iter().any(|ip| !is_public_unicast(*ip)) {
        return Err(BlockedDestination::NonPublicAddress);
    }
    let mut addrs: Vec<SocketAddr> = ips.iter().map(|ip| SocketAddr::new(*ip, port)).collect();
    addrs.sort();
    addrs.dedup();
    Ok(Destination { host, addrs })
}

/// Send a plan to an already-vetted target: no redirects, pinned addresses,
/// bounded and unlogged response body.
async fn send_pinned(plan: &DeliveryPlan, target: &Destination) -> Result<(), String> {
    let mut builder = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        // No automatic redirects. A 302 is re-issued by the client to a target
        // that never passed validate_destination, which is exactly the
        // public-to-private bounce this policy exists to stop.
        .redirect(reqwest::redirect::Policy::none())
        // A proxy would resolve the host outside our pin, restoring the rebind
        // window. Webhook delivery resolves and connects directly.
        .no_proxy();
    if !host_is_literal(&target.host) {
        // Pin every vetted address for this host; the client must not resolve
        // again.
        builder = builder.resolve_to_addrs(&target.host, &target.addrs);
    }
    let client = builder
        .build()
        .map_err(|e| format!("webhook client build: {e}"))?;

    let mut resp = client
        .post(&plan.url)
        .header("Content-Type", "application/json")
        .header("X-OZ-Event", &plan.event)
        .header("X-OZ-Event-Id", &plan.event_id)
        .header("X-OZ-Signature", &plan.signature)
        .body(plan.body.clone())
        .send()
        .await
        .map_err(|e| format!("webhook POST {} failed: {e}", plan.url))?;

    let status = resp.status();
    if status.is_redirection() {
        return Err(format!(
            "webhook {} responded {status} (redirects are not followed)",
            plan.url
        ));
    }
    if !status.is_success() {
        return Err(format!("webhook {} responded {status}", plan.url));
    }
    // Read at most MAX_RESPONSE_BYTES and discard it. Success is decided by the
    // status; the body is neither logged nor stored, and a read error after a
    // 2xx must not retry an already-delivered event.
    let mut total = 0usize;
    while let Ok(Some(chunk)) = resp.chunk().await {
        total += chunk.len();
        if total >= MAX_RESPONSE_BYTES {
            break;
        }
    }
    Ok(())
}

/// Resolve-and-send core with the resolver injected (tests pass a fake; the
/// public entry point passes resolve_system).
async fn deliver_webhook_with<F>(payload: &str, resolve: F) -> Result<(), String>
where
    F: Fn(&str, u16) -> ResolveFuture,
{
    let plan = plan_delivery(payload)?;
    let target = match validate_destination(&plan.url, resolve).await {
        Ok(target) => target,
        Err(reason) => {
            // Loud, and useless to an attacker: the code, never the address.
            tracing::warn!(
                event_id = %plan.event_id,
                reason = %reason,
                "webhook delivery blocked by destination policy"
            );
            return Err(reason.to_string());
        }
    };
    send_pinned(&plan, &target).await
}

/// Deliver one `webhook` outbox entry (ADR #43 D7 dispatcher arm).
///
/// The payload is self-contained (url/secret/event/data embedded at
/// fan-out time), so delivery needs no registry lookup — endpoint
/// deletion stops NEW events, never in-flight retries.
///
/// Every send is vetted by validate_destination first; a refused destination
/// returns "webhook destination blocked: &lt;code&gt;", which the outbox stores in
/// its last_error and logs, and which carries no resolved address.
pub fn deliver_webhook(payload: &str) -> DeliverFuture {
    let payload = payload.to_owned();
    Box::pin(async move { deliver_webhook_with(&payload, resolve_system).await })
}

/// Outbox dispatcher for the SQLite drainer: route by topic.
/// (The email arm lives in `email::deliver_outbox_entry`; this wraps it
/// so main.rs can pass a single function pointer.)
pub fn deliver_outbox_entry_sqlite(
    conn: Arc<Mutex<rusqlite::Connection>>,
    topic: &str,
    payload: &str,
) -> DeliverFuture {
    match topic {
        TOPIC => deliver_webhook(payload),
        _ => crate::email::deliver_outbox_entry(conn, topic, payload),
    }
}

/// Outbox dispatcher for the Postgres drainer. `email_report` never
/// enters the outbox on the PG branch (`email_pg` sends synchronously),
/// so only `webhook` is routable here.
pub fn deliver_outbox_entry_pg(
    _pool: deadpool_postgres::Pool,
    topic: &str,
    payload: &str,
) -> DeliverFuture {
    match topic {
        TOPIC => deliver_webhook(payload),
        other => {
            let other = other.to_owned();
            Box::pin(async move { Err(format!("unknown outbox topic: {other}")) })
        }
    }
}

// ── Admin API ─────────────────────────────────────────────────────────

/// Query/body shapes. Tenant defaults to "default" (single-tenant dev;
/// multi-tenant merchants pass it explicitly — the admin key is the
/// global operator credential).
#[derive(Deserialize)]
struct TenantQuery {
    #[serde(default = "default_tenant")]
    tenant_id: String,
}

#[derive(Deserialize)]
struct CreateBody {
    #[serde(default = "default_tenant")]
    tenant_id: String,
    url: String,
    #[serde(default)]
    events: Option<Vec<String>>,
}

fn default_tenant() -> String {
    "default".into()
}

/// State for the admin-key-gated registry routes.
#[derive(Clone)]
pub struct OutboundState {
    pub db: Arc<Mutex<rusqlite::Connection>>,
    pub pg: Option<deadpool_postgres::Pool>,
    pub admin_key: Option<String>,
}

/// Build the `/api/webhooks` admin router (GET list, POST create,
/// DELETE by id). Gated by `X-Admin-Key` exactly like the token mint
/// admin path: enforced when configured, open in dev mode.
pub fn outbound_router(state: OutboundState) -> Router {
    Router::new()
        .route("/api/webhooks", get(list_handler).post(create_handler))
        .route("/api/webhooks/{id}", delete(delete_handler))
        .with_state(state)
}

fn unauthorized() -> axum::response::Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": "admin_key_required" })),
    )
        .into_response()
}

/// 400 response when the named tenant is blank/padded, else `None`.
/// Checked in the handlers so list/delete refuse as the bad request
/// they are, rather than falling into the store-failure 500 arm.
fn tenant_refusal(tenant_id: &str) -> Option<axum::response::Response> {
    validate_tenant_id(tenant_id).err().map(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response()
    })
}

fn admin_ok(headers: &HeaderMap, state: &OutboundState) -> bool {
    kasirmu_api::routes::tokens::admin_key_authorised(headers, state.admin_key.as_deref())
}

async fn list_handler(
    State(state): State<OutboundState>,
    headers: HeaderMap,
    Query(q): Query<TenantQuery>,
) -> axum::response::Response {
    if !admin_ok(&headers, &state) {
        return unauthorized();
    }
    if let Some(refusal) = tenant_refusal(&q.tenant_id) {
        return refusal;
    }
    let result = match &state.pg {
        Some(pool) => list_endpoints_pg(pool, &q.tenant_id).await,
        None => {
            let conn = state.db.lock().await;
            list_endpoints_sqlite(&conn, &q.tenant_id)
        }
    };
    match result {
        Ok(endpoints) => (
            StatusCode::OK,
            Json(serde_json::json!({ "endpoints": endpoints })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn create_handler(
    State(state): State<OutboundState>,
    headers: HeaderMap,
    Json(body): Json<CreateBody>,
) -> axum::response::Response {
    if !admin_ok(&headers, &state) {
        return unauthorized();
    }
    if let Some(refusal) = tenant_refusal(&body.tenant_id) {
        return refusal;
    }
    let events = body.events.unwrap_or_else(|| vec![WILDCARD.to_string()]);
    let result = match &state.pg {
        Some(pool) => create_endpoint_pg(pool, &body.tenant_id, &body.url, &events).await,
        None => {
            let conn = state.db.lock().await;
            create_endpoint_sqlite(&conn, &body.tenant_id, &body.url, &events)
        }
    };
    match result {
        Ok((endpoint, secret)) => (
            StatusCode::CREATED,
            Json(serde_json::json!({
                "endpoint": endpoint,
                "secret": secret,
                "note": "the secret is shown exactly once — store it now",
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn delete_handler(
    State(state): State<OutboundState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<TenantQuery>,
) -> axum::response::Response {
    if !admin_ok(&headers, &state) {
        return unauthorized();
    }
    if let Some(refusal) = tenant_refusal(&q.tenant_id) {
        return refusal;
    }
    let result = match &state.pg {
        Some(pool) => delete_endpoint_pg(pool, &q.tenant_id, &id).await,
        None => {
            let conn = state.db.lock().await;
            delete_endpoint_sqlite(&conn, &q.tenant_id, &id)
        }
    };
    match result {
        // Idempotent delete: 204 whether or not the row existed (a
        // missing endpoint is already in the desired state). The store
        // fns still report found/not-found for callers that care.
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// Extract (item_id, action, payload, created_at) for accepted items and
/// run [`fanout`], logging (never failing) on error — a webhook fan-out
/// failure must not turn a successful push into a 500.
pub async fn fanout_from_outcomes(
    db: &Arc<Mutex<rusqlite::Connection>>,
    pg: &Option<deadpool_postgres::Pool>,
    tenant_id: &str,
    items: &[kasirmu_core::offline::OfflineQueueItem],
    outcomes: &[platform_sync::transport::PushOutcome],
) {
    let accepted: Vec<AcceptedItem<'_>> = items
        .iter()
        .zip(outcomes.iter())
        .filter(|(_, o)| matches!(o, platform_sync::transport::PushOutcome::Accepted))
        .filter(|(i, _)| is_event_action(&i.action))
        .map(|(i, _)| AcceptedItem {
            item_id: &i.id,
            action: &i.action,
            payload: &i.payload,
            created_at: &i.created_at,
        })
        .collect();
    if accepted.is_empty() {
        return;
    }
    match fanout(db, pg, tenant_id, &accepted).await {
        Ok(n) if n > 0 => {
            tracing::debug!("webhook fan-out: enqueued {n} deliveries for tenant {tenant_id}")
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("webhook fan-out failed for tenant {tenant_id}: {e}"),
    }
}

#[cfg(test)]
#[path = "outbound_webhooks_tests.rs"]
mod tests;
