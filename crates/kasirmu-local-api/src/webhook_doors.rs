//! IPC door service layer for outbound webhook endpoints (ADR-89 D8/D9).
//!
//! Everything the desktop commands need that is not session or branch
//! authorization: the wire DTOs, destination-class parsing, the
//! per-store active-endpoint cap, the real ping, the delivery log,
//! dead-letter requeue, the daemon tick decision, and the audit-row
//! writers for the bound store's `audit_log`. The desktop
//! shell stays thin (session + `settings:read`/`settings:edit` +
//! branch-scope gate, then one call here) because its commands tree
//! is ceiling-bound; this module is where the logic can be tested
//! without Tauri — the `api_key_doors` precedent.
//!
//! Operations take the caller's global-DB connection — the
//! authoritative `webhook_endpoints_local` home (D4) — rather than
//! opening a second connection to the same file. Audit rows go to
//! the BOUND store's database. Details carry endpoint id + store +
//! host + destination class + event types, never the secret, never
//! the URL or its query (a tokenised query is a credential, D5/D8).
//! There is no HTTP door here or anywhere: endpoint lifecycle is
//! IPC-only, so a script holding an API key cannot register a
//! receiver for the store's money events.
//!
//! The cap is a parameter, not a tier lookup: the shell resolves
//! `Entitlements::max_webhook_endpoints` (fail-closed `Some(0)`
//! below Pro / unreadable) and passes it in, so this layer stays
//! subscription-agnostic and the cap arithmetic is testable at
//! every boundary. Only create and enable consult it — disable,
//! delete, rotate, update, list and ping are never tier-gated, so
//! a downgraded merchant can always park or remove an endpoint.

use std::fmt;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use kasirmu_core::subscription::SubscriptionLifecycleState;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::webhook_destination::DestinationClass;
use crate::webhooks::delivery::{self, DeliveryError, DrainConfig, DrainReport};
use crate::webhooks::sender::Sender;
use crate::webhooks::{self, NewWebhook, UpdateWebhook, WebhookEndpoint, WebhookError};

/// Audit action for endpoint creation in the bound store's `audit_log`.
pub const ACTION_WEBHOOK_CREATE: &str = "local_api.webhook.create";
/// Audit action for an endpoint edit.
pub const ACTION_WEBHOOK_UPDATE: &str = "local_api.webhook.update";
/// Audit action for enabling (resuming) an endpoint.
pub const ACTION_WEBHOOK_ENABLE: &str = "local_api.webhook.enable";
/// Audit action for disabling (parking) an endpoint.
pub const ACTION_WEBHOOK_DISABLE: &str = "local_api.webhook.disable";
/// Audit action for signing-secret rotation.
pub const ACTION_WEBHOOK_ROTATE: &str = "local_api.webhook.rotate";
/// Audit action for endpoint deletion.
pub const ACTION_WEBHOOK_DELETE: &str = "local_api.webhook.delete";
/// Audit action for a ping delivery attempt.
pub const ACTION_WEBHOOK_PING: &str = "local_api.webhook.ping";
/// Audit action for a manual dead-letter requeue.
pub const ACTION_WEBHOOK_REQUEUE: &str = "local_api.webhook.requeue";

/// The not-found message for a delivery id.
pub const DELIVERY_NOT_FOUND: &str = "webhook delivery not found";

/// The one not-found message: unknown id and another store's id are
/// the same shape, so the door is not an existence oracle.
pub const NOT_FOUND: &str = "webhook endpoint not found";

/// Why a webhook-door operation was refused or failed. `Invalid` is
/// the caller's argument (mapped to the IPC `Invalid` kind);
/// `Internal` is the store/database. Neither ever carries a secret,
/// a URL, or a URL query.
#[derive(Debug)]
pub enum WebhookDoorError {
    /// Caller-supplied argument refused.
    Invalid(String),
    /// Backend failure.
    Internal(String),
}

impl fmt::Display for WebhookDoorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(m) | Self::Internal(m) => write!(f, "{m}"),
        }
    }
}

impl From<WebhookError> for WebhookDoorError {
    fn from(e: WebhookError) -> Self {
        match e {
            WebhookError::InvalidName(_)
            | WebhookError::InvalidStoreId
            | WebhookError::InvalidCreatedBy
            | WebhookError::InvalidPauseReason
            | WebhookError::EmptyEventTypes
            | WebhookError::RejectedEventTypes(_)
            | WebhookError::InvalidDestination(_) => Self::Invalid(e.to_string()),
            WebhookError::NotFound => Self::Invalid(NOT_FOUND.to_string()),
            WebhookError::CorruptRow(_)
            | WebhookError::SecretSealFailed
            | WebhookError::SecretOpenFailed
            | WebhookError::Database(_) => Self::Internal(e.to_string()),
        }
    }
}

/// An endpoint's metadata on the IPC wire (camelCase). By
/// construction it cannot carry the secret or its ciphertext —
/// only the 12-character prefix handle. `host` is derived from the
/// stored URL for list/audit display; the full `url` rides along
/// for the edit form, and callers must never log or audit it whole.
#[derive(Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WebhookEndpointDto {
    /// Endpoint id (UUID v4); the audit handle.
    pub id: String,
    /// The store this endpoint is bound to.
    pub store_id: String,
    /// Display label.
    pub name: String,
    /// Validated destination URL (may carry a tokenised query).
    pub url: String,
    /// Host derived from `url`, never the query.
    pub host: String,
    /// Stored destination-class spelling (`public_https`/`private`).
    pub destination_class: String,
    /// Subscribed event types (the ADR-89 vocabulary).
    pub event_types: Vec<String>,
    /// First characters of the secret, for telling endpoints apart.
    pub secret_prefix: String,
    /// Whether the endpoint is live.
    pub active: bool,
    /// Why it is parked, or `None` while active.
    pub pause_reason: Option<String>,
    /// Creation timestamp.
    pub created_at: String,
    /// Last lifecycle-edit timestamp.
    pub updated_at: String,
    /// Who created the endpoint.
    pub created_by: String,
    /// Last successful (2xx) delivery, or `None`.
    pub last_success_at: Option<String>,
    /// Last failed delivery attempt, or `None`.
    pub last_failure_at: Option<String>,
    /// Consecutive dead-lettered deliveries.
    pub consecutive_dead_letters: i64,
}

/// Manual `Debug`: `url` may carry a tokenised query and
/// `secret_prefix` is secret material (the first characters of the
/// signing secret), so neither may reach a log line through a
/// stray `{:?}` (the secret-debug gate, Wave 5 precedent). `host`
/// stays: it is the log-safe, audit-safe destination handle the
/// DTO already carries for display.
impl fmt::Debug for WebhookEndpointDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebhookEndpointDto")
            .field("id", &self.id)
            .field("store_id", &self.store_id)
            .field("name", &self.name)
            .field("url", &"<redacted>")
            .field("host", &self.host)
            .field("destination_class", &self.destination_class)
            .field("event_types", &self.event_types)
            .field("secret_prefix", &"<redacted>")
            .field("active", &self.active)
            .field("pause_reason", &self.pause_reason)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .field("created_by", &self.created_by)
            .field("last_success_at", &self.last_success_at)
            .field("last_failure_at", &self.last_failure_at)
            .field("consecutive_dead_letters", &self.consecutive_dead_letters)
            .finish()
    }
}

impl From<WebhookEndpoint> for WebhookEndpointDto {
    fn from(e: WebhookEndpoint) -> Self {
        let host = host_of(&e.url);
        Self {
            id: e.id,
            store_id: e.store_id,
            name: e.name,
            url: e.url,
            host,
            destination_class: e.destination_class,
            event_types: e.event_types,
            secret_prefix: e.secret_prefix,
            active: e.active,
            pause_reason: e.pause_reason,
            created_at: e.created_at,
            updated_at: e.updated_at,
            created_by: e.created_by,
            last_success_at: e.last_success_at,
            last_failure_at: e.last_failure_at,
            consecutive_dead_letters: e.consecutive_dead_letters,
        }
    }
}

/// Host of a stored (already validated) URL. A row that no longer
/// parses yields an empty host rather than failing the whole list —
/// the ping door's revalidation is where a corrupt destination
/// refuses; a list must still show the endpoint so it can be fixed.
fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default()
}

/// The create/rotate response: metadata plus the signing secret,
/// shown exactly once. `Debug` is manual so a stray log line
/// cannot leak it.
#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWebhookDto {
    /// The endpoint's metadata.
    pub endpoint: WebhookEndpointDto,
    /// The full `whsec_...` plaintext. The only copy that will
    /// ever exist outside the caller's hands.
    pub secret: String,
}

impl fmt::Debug for CreatedWebhookDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreatedWebhookDto")
            .field("endpoint", &self.endpoint)
            .field("secret", &"<redacted>")
            .finish()
    }
}

/// The ping response: a real `ping` event delivered through the
/// same claim/send/record path as money events (D2/D7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WebhookPingDto {
    /// The endpoint that was validated.
    pub endpoint_id: String,
    /// The endpoint exists, is active, and its destination shape
    /// revalidated against its class and the own-listener ports.
    pub validated: bool,
    /// The receiver answered 2xx.
    pub delivered: bool,
    /// Empty when delivered; a stable machine code otherwise
    /// (`http_500`, `timeout`, `paused`, `endpoint_busy`, …) —
    /// never a URL, host, or response content.
    pub reason: String,
}

/// Resolve a door's store argument the way creation bound it:
/// padding is paste noise (creation trims), blank or
/// control-carrying is refused. Every store-addressed door goes
/// through this, so the cap count, the list and the id-addressed
/// mutations all name the same store creation bound — a padded
/// spelling must not count zero active endpoints at the cap check
/// and then bind the trimmed store.
fn normalize_store_id(store_id: &str) -> Result<String, WebhookDoorError> {
    foundation::identity::trimmed_identity_strict_control(Some(store_id.to_string()))
        .ok_or_else(|| WebhookDoorError::Invalid("invalid webhook endpoint store_id".into()))
}

fn parse_class(raw: &str) -> Result<DestinationClass, WebhookDoorError> {
    DestinationClass::parse(raw.trim()).ok_or_else(|| {
        WebhookDoorError::Invalid(format!(
            "unknown destination class: {} (expected public_https or private)",
            raw.trim()
        ))
    })
}

/// Enforce the active-endpoint cap for one store. `projected` is
/// the active count AFTER the pending create/enable. Cap 0 (or
/// below) is the tier refusal; a reached positive cap names both
/// numbers. `None` is unlimited.
fn enforce_cap(
    global: &Connection,
    store_id: &str,
    cap: Option<i64>,
    projected_delta: i64,
) -> Result<(), WebhookDoorError> {
    let Some(cap) = cap else { return Ok(()) };
    if cap <= 0 {
        return Err(WebhookDoorError::Invalid(
            "webhooks are not available on the current subscription tier \
             (active webhook endpoint cap is 0); upgrade to Pro or above to register endpoints"
                .to_string(),
        ));
    }
    let active = i64::try_from(webhooks::count_active_on(global, store_id)?).unwrap_or(i64::MAX);
    let projected = active.saturating_add(projected_delta);
    if projected > cap {
        return Err(WebhookDoorError::Invalid(format!(
            "active webhook endpoint cap reached for this store: \
             {active} active of {cap} allowed (projected {projected}); \
             disable or delete an endpoint first"
        )));
    }
    Ok(())
}

/// Register an endpoint bound to `store_id`, active, under the
/// tier cap. `created_by` is the session user, supplied by the
/// shell — never caller input. The secret is returned once.
#[allow(clippy::too_many_arguments)]
pub fn create_webhook(
    global: &Connection,
    store_id: &str,
    name: &str,
    url: &str,
    destination_class: &str,
    event_types: Vec<String>,
    created_by: &str,
    own_ports: &[u16],
    cap: Option<i64>,
    now: DateTime<Utc>,
) -> Result<CreatedWebhookDto, WebhookDoorError> {
    let class = parse_class(destination_class)?;
    let store_id = normalize_store_id(store_id)?;
    enforce_cap(global, &store_id, cap, 1)?;
    let created = webhooks::create_on(
        global,
        NewWebhook {
            store_id,
            name: name.to_string(),
            url: url.to_string(),
            class,
            event_types,
            created_by: created_by.to_string(),
            own_ports: own_ports.to_vec(),
        },
        now,
    )?;
    Ok(CreatedWebhookDto {
        endpoint: created.endpoint.into(),
        secret: created.secret,
    })
}

/// Metadata for every endpoint bound to `store_id`, oldest first.
/// Store-scoped so a branch-scoped reader never enumerates another
/// branch's endpoints.
pub fn list_webhooks(
    global: &Connection,
    store_id: &str,
) -> Result<Vec<WebhookEndpointDto>, WebhookDoorError> {
    let store_id = normalize_store_id(store_id)?;
    Ok(webhooks::list_on(global, &store_id)?
        .into_iter()
        .map(WebhookEndpointDto::from)
        .collect())
}

/// One endpoint's metadata by id, or `None` when unknown. The
/// id-addressed doors read this to authorize against the bound
/// store first (and to answer the not-found shape when that
/// authorization refuses, so existence never leaks across branches).
pub fn get_webhook(
    global: &Connection,
    id: &str,
) -> Result<Option<WebhookEndpointDto>, WebhookDoorError> {
    let store_id: Option<String> = global
        .query_row(
            "SELECT store_id FROM webhook_endpoints_local WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(WebhookError::from)?;
    let Some(store_id) = store_id else {
        return Ok(None);
    };
    Ok(webhooks::get_on(global, &store_id, id)?.map(WebhookEndpointDto::from))
}

/// Edit an endpoint. The destination is revalidated as a new
/// consent act; the active flag and secret are untouched, so an
/// edit never needs the tier cap.
#[allow(clippy::too_many_arguments)]
pub fn update_webhook(
    global: &Connection,
    store_id: &str,
    id: &str,
    name: &str,
    url: &str,
    destination_class: &str,
    event_types: Vec<String>,
    own_ports: &[u16],
    now: DateTime<Utc>,
) -> Result<WebhookEndpointDto, WebhookDoorError> {
    let class = parse_class(destination_class)?;
    let store_id = normalize_store_id(store_id)?;
    Ok(webhooks::update_on(
        global,
        &store_id,
        id,
        UpdateWebhook {
            name: name.to_string(),
            url: url.to_string(),
            class,
            event_types,
            own_ports: own_ports.to_vec(),
        },
        now,
    )?
    .into())
}

/// Park or resume an endpoint. Enabling consults the cap (an
/// already-active endpoint does not double-count); disabling never
/// does — parking must stay possible on every tier.
#[allow(clippy::too_many_arguments)]
pub fn set_webhook_active(
    global: &Connection,
    store_id: &str,
    id: &str,
    active: bool,
    pause_reason: Option<&str>,
    cap: Option<i64>,
    now: DateTime<Utc>,
) -> Result<WebhookEndpointDto, WebhookDoorError> {
    let store_id = normalize_store_id(store_id)?;
    if active {
        let current = webhooks::get_on(global, &store_id, id)?
            .ok_or_else(|| WebhookDoorError::Invalid(NOT_FOUND.to_string()))?;
        if !current.active {
            enforce_cap(global, &store_id, cap, 1)?;
        }
    }
    Ok(webhooks::set_active_on(global, &store_id, id, active, pause_reason, now)?.into())
}

/// Rotate the signing secret; the fresh plaintext is shown once
/// and the old secret verifies nothing from this moment.
pub fn rotate_webhook_secret(
    global: &Connection,
    store_id: &str,
    id: &str,
    now: DateTime<Utc>,
) -> Result<CreatedWebhookDto, WebhookDoorError> {
    let store_id = normalize_store_id(store_id)?;
    let rotated = webhooks::rotate_on(global, &store_id, id, now)?;
    Ok(CreatedWebhookDto {
        endpoint: rotated.endpoint.into(),
        secret: rotated.secret,
    })
}

/// Delete an endpoint; `true` when a row was removed.
pub fn delete_webhook(
    global: &Connection,
    store_id: &str,
    id: &str,
) -> Result<bool, WebhookDoorError> {
    let store_id = normalize_store_id(store_id)?;
    Ok(webhooks::delete_on(global, &store_id, id)?)
}

/// Real ping: create a `ping` event for the endpoint and deliver
/// it through the engine (D2/D7). The endpoint must exist in the
/// store and be active; the destination is revalidated per send
/// by the sender. `delivered` is true only on a 2xx; `reason` is
/// empty then and a stable code otherwise. A licence-lapsed
/// (`cfg.paused`) ping materialises and parks — it never sends.
pub async fn ping_webhook<S: Sender + 'static>(
    global: &Connection,
    store: &Connection,
    store_id: &str,
    id: &str,
    sender: &Arc<S>,
    cfg: &DrainConfig,
    now: DateTime<Utc>,
) -> Result<WebhookPingDto, WebhookDoorError> {
    let store_id = normalize_store_id(store_id)?;
    let outcome = delivery::ping_endpoint(global, store, &store_id, id, sender, cfg, now)
        .await
        .map_err(|e| match e {
            DeliveryError::NotFound => WebhookDoorError::Invalid(NOT_FOUND.to_string()),
            DeliveryError::Invalid(why) => WebhookDoorError::Invalid(why.to_string()),
            // Registry refusals keep the classification every other
            // door gives them: a destination revalidation refusal is
            // caller-fixable (Invalid), a corrupt row or registry DB
            // failure is Internal.
            DeliveryError::Registry(e) => WebhookDoorError::from(e),
            other => WebhookDoorError::Internal(other.to_string()),
        })?;
    Ok(WebhookPingDto {
        endpoint_id: id.to_string(),
        validated: true,
        delivered: outcome.delivered,
        reason: if outcome.delivered {
            String::default()
        } else {
            outcome.reason
        },
    })
}

/// Shell-facing ping: the engine future borrows both connections
/// across the network send, so it is not `Send` — a Tauri command
/// future must be. This wrapper owns the connections, runs the
/// ping on a blocking thread with its own current-thread runtime,
/// and returns a `Send` future. No shell lock is held either way:
/// both connections are the caller's dedicated ones.
#[allow(clippy::too_many_arguments)]
pub async fn ping_webhook_on_thread<S: Sender + 'static>(
    global: Connection,
    store: Connection,
    store_id: String,
    id: String,
    sender: Arc<S>,
    cfg: DrainConfig,
    now: DateTime<Utc>,
) -> Result<WebhookPingDto, WebhookDoorError> {
    tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| WebhookDoorError::Internal(format!("webhook ping runtime: {e}")))?;
        runtime.block_on(ping_webhook(
            &global, &store, &store_id, &id, &sender, &cfg, now,
        ))
    })
    .await
    .map_err(|e| WebhookDoorError::Internal(format!("webhook ping task: {e}")))?
}

/// Shell-facing tick twin of [`ping_webhook_on_thread`]: owns the
/// connections, drains on a blocking thread, `Send` future for
/// the daemon harness.
pub async fn drain_webhook_tick_on_thread<S: Sender + 'static>(
    global: Connection,
    stores: Vec<(String, Connection)>,
    sender: Arc<S>,
    cfg: DrainConfig,
    now: DateTime<Utc>,
) -> Result<Option<Vec<(String, Result<DrainReport, DeliveryError>)>>, WebhookDoorError> {
    tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| WebhookDoorError::Internal(format!("webhook drain runtime: {e}")))?;
        runtime.block_on(drain_webhook_tick(&global, stores, &sender, &cfg, now))
    })
    .await
    .map_err(|e| WebhookDoorError::Internal(format!("webhook drain task: {e}")))?
}

/// Cancel every pending/delivering delivery for an endpoint in its
/// bound store (D4 delete reach). Best-effort at the door: the
/// drain sweep also cancels rows whose endpoint has vanished, so
/// a failure here never resurrects a send.
pub fn cancel_webhook_deliveries(
    store: &Connection,
    endpoint_id: &str,
    now: DateTime<Utc>,
) -> Result<usize, WebhookDoorError> {
    delivery::cancel_endpoint_deliveries(store, endpoint_id, now)
        .map_err(|e| WebhookDoorError::Internal(e.to_string()))
}

/// One delivery-ledger row on the IPC wire (camelCase, D8).
/// Host-only by construction: no URL, no query, no secret — the
/// ledger itself carries none of those (D4). `next_attempt_at` is
/// `None` for terminal rows (delivered / dead_letter / cancelled),
/// which will never be attempted again without a requeue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WebhookDeliveryDto {
    /// Delivery row id (per endpoint).
    pub id: String,
    /// The endpoint this delivery targets.
    pub endpoint_id: String,
    /// Stable event id (`evt_…`).
    pub event_id: String,
    /// Event type (`sale.completed` / `sale.voided` /
    /// `refund.created` / `ping`).
    pub event_type: String,
    /// The entity the event is about (sale/refund/endpoint id).
    pub entity_id: String,
    /// `pending` / `delivering` / `delivered` / `dead_letter` /
    /// `cancelled`.
    pub status: String,
    /// Attempts made (counted at claim).
    pub attempts: i64,
    /// When the next attempt is due; `None` when terminal.
    pub next_attempt_at: Option<String>,
    /// Stable failure code of the last attempt, if any.
    pub last_error: Option<String>,
    /// When fan-out materialised the row.
    pub created_at: String,
    /// Last state change.
    pub updated_at: String,
}

const DELIVERY_COLUMNS: &str = "d.id, d.endpoint_id, d.event_id, e.type, e.entity_id, \
     d.status, d.attempts, d.next_attempt_at, d.last_error, d.created_at, d.updated_at";

fn delivery_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WebhookDeliveryDto> {
    let status: String = row.get(5)?;
    let next_attempt_at: String = row.get(7)?;
    Ok(WebhookDeliveryDto {
        id: row.get(0)?,
        endpoint_id: row.get(1)?,
        event_id: row.get(2)?,
        event_type: row.get(3)?,
        entity_id: row.get(4)?,
        next_attempt_at: match status.as_str() {
            "pending" | "delivering" => Some(next_attempt_at),
            _ => None,
        },
        status,
        attempts: row.get(6)?,
        last_error: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn delivery_db_err(e: rusqlite::Error) -> WebhookDoorError {
    WebhookDoorError::Internal(format!("webhook delivery ledger: {e}"))
}

/// The delivery log for one store DB, newest first, optionally
/// narrowed to one endpoint. `limit` defaults to 50 and clamps to
/// 1..=200 — a log read can never become an unbounded scan.
///
/// Raw store-DB read: it cannot see the endpoint registry, so a
/// row naming an endpoint bound to another store (migration,
/// restored backup, writer drift) lists here. Callers serving a
/// branch-scoped reader must use
/// [`list_webhook_deliveries_bound`] instead.
pub fn list_webhook_deliveries(
    store: &Connection,
    endpoint_id: Option<&str>,
    limit: Option<i64>,
) -> Result<Vec<WebhookDeliveryDto>, WebhookDoorError> {
    let limit = limit.unwrap_or(50).clamp(1, 200);
    let mut stmt = store
        .prepare(&format!(
            "SELECT {DELIVERY_COLUMNS} FROM webhook_deliveries d \
             JOIN webhook_events e ON e.id = d.event_id \
             WHERE (?1 IS NULL OR d.endpoint_id = ?1) \
             ORDER BY d.created_at DESC, d.rowid DESC LIMIT ?2"
        ))
        .map_err(delivery_db_err)?;
    let rows = stmt
        .query_map(rusqlite::params![endpoint_id, limit], delivery_from_row)
        .map_err(delivery_db_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(delivery_db_err)
}

/// The delivery log authorized by each endpoint's BOUND store,
/// not just the DB holding the row: a row in `store_id`'s DB
/// naming another store's endpoint hides from a `store_id`
/// reader, filtered or not. An orphaned row (endpoint deleted)
/// stays — delete retains dead letters for the log, and no other
/// branch claims a deleted endpoint. Fetches the max first so
/// foreign rows cannot crowd own rows out of the caller's limit,
/// then truncates to it (same clamp as the raw log).
pub fn list_webhook_deliveries_bound(
    global: &Connection,
    store: &Connection,
    store_id: &str,
    endpoint_id: Option<&str>,
    limit: Option<i64>,
) -> Result<Vec<WebhookDeliveryDto>, WebhookDoorError> {
    let store_id = normalize_store_id(store_id)?;
    let rows = list_webhook_deliveries(store, endpoint_id, Some(200))?;
    let mut log = Vec::new();
    for row in rows {
        let bound = get_webhook(global, &row.endpoint_id)?;
        if bound.is_none_or(|e| e.store_id == store_id) {
            log.push(row);
        }
    }
    log.truncate(limit.unwrap_or(50).clamp(1, 200) as usize);
    Ok(log)
}

/// One delivery by id in its store DB, or `None` when unknown.
pub fn get_webhook_delivery(
    store: &Connection,
    delivery_id: &str,
) -> Result<Option<WebhookDeliveryDto>, WebhookDoorError> {
    store
        .query_row(
            &format!(
                "SELECT {DELIVERY_COLUMNS} FROM webhook_deliveries d \
                 JOIN webhook_events e ON e.id = d.event_id WHERE d.id = ?1"
            ),
            [delivery_id],
            delivery_from_row,
        )
        .optional()
        .map_err(delivery_db_err)
}

/// Manually requeue a dead letter (D7): attempts reset, fresh
/// 7-day window, due immediately. Only `dead_letter` rows are
/// requeueable — anything else is a named refusal naming the
/// current status, and an unknown id is the not-found shape.
/// Auditing the act is the caller's job ([`ACTION_WEBHOOK_REQUEUE`]).
pub fn requeue_webhook_delivery(
    store: &Connection,
    delivery_id: &str,
    now: DateTime<Utc>,
) -> Result<WebhookDeliveryDto, WebhookDoorError> {
    let current = get_webhook_delivery(store, delivery_id)?
        .ok_or_else(|| WebhookDoorError::Invalid(DELIVERY_NOT_FOUND.to_string()))?;
    if current.status != "dead_letter" {
        return Err(WebhookDoorError::Invalid(format!(
            "webhook delivery is not dead-lettered (status: {}); \
             only dead_letter deliveries can be requeued",
            current.status
        )));
    }
    let requeued = delivery::requeue_delivery(store, delivery_id, now)
        .map_err(|e| WebhookDoorError::Internal(e.to_string()))?;
    if !requeued {
        // Lost a race with the daemon/operator between read and write.
        return Err(WebhookDoorError::Invalid(
            "webhook delivery is not dead-lettered; only dead_letter deliveries can be requeued"
                .to_string(),
        ));
    }
    get_webhook_delivery(store, delivery_id)?
        .ok_or_else(|| WebhookDoorError::Internal(DELIVERY_NOT_FOUND.to_string()))
}

/// Find a delivery among already-opened, already-authorized store
/// DBs and requeue it there. The shell authorizes each store
/// before opening it, so a delivery in a store outside the
/// caller's branches is simply not in the scan set and answers
/// the same not-found shape as an unknown id. Returns the store
/// id, the requeued row, and that store's connection (for the
/// caller's audit write).
///
/// Raw scan: it cannot see the endpoint registry, so a row in an
/// authorized store's DB naming an endpoint bound to another
/// store (migration, restored backup, writer drift) requeues
/// here. Callers serving a branch-scoped operator must use
/// [`requeue_delivery_across_stores_bound`] instead.
pub fn requeue_delivery_across_stores(
    stores: Vec<(String, Connection)>,
    delivery_id: &str,
    now: DateTime<Utc>,
) -> Result<(String, WebhookDeliveryDto, Connection), WebhookDoorError> {
    for (store_id, store_conn) in stores {
        if get_webhook_delivery(&store_conn, delivery_id)?.is_some() {
            let delivery = requeue_webhook_delivery(&store_conn, delivery_id, now)?;
            return Ok((store_id, delivery, store_conn));
        }
    }
    Err(WebhookDoorError::Invalid(DELIVERY_NOT_FOUND.to_string()))
}

/// The across-stores requeue authorized by each endpoint's BOUND
/// store, not just the DB holding the row: a dead letter in an
/// authorized store's DB naming another store's endpoint does not
/// requeue for that store's operator, and an orphaned row
/// (endpoint deleted, so it can never deliver) refuses too --
/// unlike the delivery log, where an orphan stays readable. Both
/// answer the same not-found shape as an unknown id and stay
/// dead-lettered. A foreign or orphaned copy does not shadow a
/// legit copy in its bound store later in the scan. Returns the
/// bound store id, the requeued row, that store's connection, and
/// the endpoint (for the caller's audit write, so the shell need
/// not re-read the registry after the mutation).
pub fn requeue_delivery_across_stores_bound(
    global: &Connection,
    stores: Vec<(String, Connection)>,
    delivery_id: &str,
    now: DateTime<Utc>,
) -> Result<(String, WebhookDeliveryDto, Connection, WebhookEndpointDto), WebhookDoorError> {
    for (store_id, store_conn) in stores {
        let Some(row) = get_webhook_delivery(&store_conn, delivery_id)? else {
            continue;
        };
        let Some(endpoint) = get_webhook(global, &row.endpoint_id)? else {
            continue;
        };
        if endpoint.store_id != store_id {
            continue;
        }
        let delivery = requeue_webhook_delivery(&store_conn, delivery_id, now)?;
        return Ok((store_id, delivery, store_conn, endpoint));
    }
    Err(WebhookDoorError::Invalid(DELIVERY_NOT_FOUND.to_string()))
}

/// Delete-reach cancel, best-effort with logging (D4/D8): open
/// the bound store and cancel pending deliveries; any failure is
/// logged and swallowed because the drain sweep cancels rows
/// whose endpoint has vanished — a delete must never be blocked
/// by, or resurrect sends through, a broken store DB.
pub fn cancel_deliveries_best_effort(
    db_manager: &platform_core::StoreDatabaseManager,
    store_id: &str,
    endpoint_id: &str,
    now: DateTime<Utc>,
) {
    match crate::open_store_connection(db_manager, store_id) {
        Ok((store_conn, _path)) => {
            if let Err(e) = cancel_webhook_deliveries(&store_conn, endpoint_id, now) {
                tracing::error!(
                    error = %e,
                    endpoint_id,
                    "webhook delete: cancelling pending deliveries failed; drain sweep will cancel"
                );
            }
        }
        Err(e) => {
            tracing::error!(
                error = %e,
                endpoint_id,
                "webhook delete: bound store unavailable for cancel; drain sweep will cancel"
            );
        }
    }
}

/// Drain knobs from the shell's facts: own listener ports plus
/// the licence pause verdict for the entitlements state.
#[must_use]
pub fn drain_config(own_ports: Vec<u16>, state: &SubscriptionLifecycleState) -> DrainConfig {
    DrainConfig {
        own_ports,
        paused: delivery_paused(state),
        ..DrainConfig::default()
    }
}

/// Whether the registry holds any endpoint at all — the daemon's
/// cheap check. Deliberately not "any ACTIVE endpoint": a store
/// whose endpoints are all disabled still needs fan-out to
/// materialise `cancelled` rows for events captured inside a
/// disabled interval and `pending` rows for pre-disable events
/// not yet fanned out, or re-enabling would backfill the former
/// and lose the latter (D4). With no endpoints anywhere there is
/// nothing to materialise, claim, or sweep, and the tick skips
/// opening any store DB.
pub fn webhook_registry_has_endpoints(global: &Connection) -> Result<bool, WebhookDoorError> {
    global
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM webhook_endpoints_local)",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map(|v| v != 0)
        .map_err(delivery_db_err)
}

/// Every registered store id (`locations`, primary first) — the
/// daemon iterates all of them, never the global DB alone (D7).
pub fn registered_store_ids(global: &Connection) -> Result<Vec<String>, WebhookDoorError> {
    let mut stmt = global
        .prepare("SELECT id FROM locations ORDER BY is_primary DESC, id ASC")
        .map_err(delivery_db_err)?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(delivery_db_err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(delivery_db_err)
}

/// Licence pause seam (D9): delivery pauses only when the
/// verified verdict has lapsed past grace into the read-only
/// state (`Expired` — the same boundary at which the register
/// stops selling, `pos_read_only`). Delivery continues through
/// grace; canceled/paused/revoked/unavailable degrade entitlements
/// but do not stop the register, so they do not pause delivery.
#[must_use]
pub fn delivery_paused(state: &SubscriptionLifecycleState) -> bool {
    *state == SubscriptionLifecycleState::Expired
}

/// One daemon tick over already-opened store DBs: `None` when the
/// cheap check skips the drain entirely (no endpoints registered
/// anywhere), else one report per store — a poisoned store errors
/// its own entry and never blocks the others (D7). Opening the
/// store DBs (and logging the ones that refuse) is the shell's
/// job; no caller lock is held across the network because both
/// connections are the daemon's own.
pub async fn drain_webhook_tick<S: Sender + 'static>(
    global: &Connection,
    stores: Vec<(String, Connection)>,
    sender: &Arc<S>,
    cfg: &DrainConfig,
    now: DateTime<Utc>,
) -> Result<Option<Vec<(String, Result<DrainReport, DeliveryError>)>>, WebhookDoorError> {
    if !webhook_registry_has_endpoints(global)? {
        return Ok(None);
    }
    Ok(Some(
        delivery::drain_stores(global, stores, sender, cfg, now).await,
    ))
}

/// Write the requeue audit row into the bound store's `audit_log`:
/// endpoint host/class/events plus the delivery's identity —
/// never the secret, the URL, or its query (D8).
pub fn write_webhook_requeue_audit(
    store: &Connection,
    actor: &str,
    endpoint: &WebhookEndpointDto,
    delivery: &WebhookDeliveryDto,
) -> Result<(), String> {
    let details = serde_json::json!({
        "endpoint_id": endpoint.id,
        "store_id": endpoint.store_id,
        "host": endpoint.host,
        "destination_class": endpoint.destination_class,
        "event_types": endpoint.event_types,
        "delivery_id": delivery.id,
        "event_id": delivery.event_id,
        "event_type": delivery.event_type,
    });
    let entry = kasirmu_core::AuditEntry {
        id: kasirmu_core::new_id(),
        user_id: actor.to_string(),
        action: ACTION_WEBHOOK_REQUEUE.to_string(),
        target_type: Some("webhook_delivery".to_string()),
        target_id: Some(delivery.id.clone()),
        details: details.to_string(),
        outcome: "success".to_string(),
        created_at: Utc::now().to_rfc3339(),
    };
    kasirmu_core::db::Store::new(store)
        .log_audit(&entry)
        .map_err(|e| format!("writing {ACTION_WEBHOOK_REQUEUE} audit row: {e}"))
}

/// Write one webhook-lifecycle audit row into the bound store's
/// `audit_log`. The actor is the session user. Details carry
/// endpoint id + store + host + class + event types — never the
/// secret, the URL, or its query.
pub fn write_webhook_audit(
    store: &Connection,
    actor: &str,
    action: &str,
    endpoint: &WebhookEndpointDto,
) -> Result<(), String> {
    let details = serde_json::json!({
        "endpoint_id": endpoint.id,
        "store_id": endpoint.store_id,
        "host": endpoint.host,
        "destination_class": endpoint.destination_class,
        "event_types": endpoint.event_types,
        "active": endpoint.active,
    });
    let entry = kasirmu_core::AuditEntry {
        id: kasirmu_core::new_id(),
        user_id: actor.to_string(),
        action: action.to_string(),
        target_type: Some("webhook_endpoint".to_string()),
        target_id: Some(endpoint.id.clone()),
        details: details.to_string(),
        outcome: "success".to_string(),
        created_at: Utc::now().to_rfc3339(),
    };
    kasirmu_core::db::Store::new(store)
        .log_audit(&entry)
        .map_err(|e| format!("writing {action} audit row: {e}"))
}

#[cfg(test)]
#[path = "webhook_doors_tests.rs"]
mod tests;
