//! IPC door service layer for outbound webhook endpoints (ADR-89 D9).
//!
//! Everything the desktop commands need that is not session or branch
//! authorization: the wire DTOs, destination-class parsing, the
//! per-store active-endpoint cap, the validation-only ping, and the
//! audit-row writer for the bound store's `audit_log`. The desktop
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

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::webhook_destination::{DestinationClass, validate_destination_shape};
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
/// Audit action for a validation-only ping.
pub const ACTION_WEBHOOK_PING: &str = "local_api.webhook.ping";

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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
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
    /// Subscribed v1 event types.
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

/// The ping response. Validation only until the delivery engine
/// lands: `delivered` is always `false` and `reason` says why, so
/// no caller can mistake a shape check for a delivered ping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WebhookPingDto {
    /// The endpoint that was validated.
    pub endpoint_id: String,
    /// The endpoint exists, is active, and its destination shape
    /// revalidated against its class and the own-listener ports.
    pub validated: bool,
    /// Always `false` in this slice — nothing was sent.
    pub delivered: bool,
    /// Stable machine reason for non-delivery.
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

/// Validation-only ping: the endpoint must exist in the store, be
/// active, and its stored destination must still pass shape
/// validation against its class and the desktop's own ports.
/// Nothing is sent — `delivered` is `false` with a stable reason
/// until the delivery engine slice lands.
pub fn ping_webhook(
    global: &Connection,
    store_id: &str,
    id: &str,
    own_ports: &[u16],
) -> Result<WebhookPingDto, WebhookDoorError> {
    let store_id = normalize_store_id(store_id)?;
    let endpoint = webhooks::get_on(global, &store_id, id)?
        .ok_or_else(|| WebhookDoorError::Invalid(NOT_FOUND.to_string()))?;
    if !endpoint.active {
        return Err(WebhookDoorError::Invalid(
            "webhook endpoint is disabled; enable it before pinging".to_string(),
        ));
    }
    let class = parse_class(&endpoint.destination_class)?;
    validate_destination_shape(&endpoint.url, class, own_ports).map_err(WebhookError::from)?;
    Ok(WebhookPingDto {
        endpoint_id: endpoint.id,
        validated: true,
        delivered: false,
        reason: "delivery_engine_not_yet".to_string(),
    })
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
