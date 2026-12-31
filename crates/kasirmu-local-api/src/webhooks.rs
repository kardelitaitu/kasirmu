//! Local outbound-webhook endpoint registry store (ADR-89 D4).
//!
//! Endpoints live in `webhook_endpoints_local`
//! (`20261229_webhook_endpoints_local.sql`), created by the shared
//! migration registry in every database file but authoritative
//! ONLY in the global DB, exactly as `api_keys` is (ADR-87 D4);
//! in store and cloud files the table stays empty and the cloud
//! must not deliver from it. Each row binds one `store_id`, and
//! every door here is store-scoped fail-closed: a row bound to
//! another store answers with the NotFound shape, so switching the
//! served store never re-points an endpoint and a branch-scoped
//! caller cannot probe another branch's registry.
//!
//! The signing secret is `whsec_` plus 64 hex characters from 32
//! CSPRNG bytes, shown exactly once at creation and rotation. The
//! desktop must USE it on every send, so unlike an API key it
//! cannot be stored as a hash: only ciphertext under the
//! webhook-secret at-rest family
//! ([`kasirmu_core::crypto::encrypt_webhook_secret`]) is stored,
//! and sealing failure refuses creation rather than storing
//! anything weaker. Lists return metadata and the 12-character
//! prefix handle only — [`WebhookEndpoint`] has no secret or
//! ciphertext field by construction, and [`CreatedWebhook`]'s
//! `Debug` is manual so a stray log line cannot leak the one
//! plaintext copy. The delivery daemon's decrypt door is
//! `pub(crate)` and store-scoped; nothing here logs a URL, and
//! destination refusals carry stable codes only (never the URL,
//! its query, or its host — ADR-89 D5/D8).
//!
//! What this module is not: no IPC door, no capture, no delivery.
//! Registration destination shape is
//! [`crate::webhook_destination::validate_destination_shape`]
//! (no DNS; the per-send resolve/classify/pin check is the
//! authority), and the stored URL is the validated normalisation,
//! never the operator's raw text.

use std::fmt;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::webhook_destination::{DestinationClass, DestinationError, validate_destination_shape};

/// The signing-secret prefix (ADR-89 D4).
pub const SECRET_PREFIX: &str = "whsec_";

/// Characters of the plaintext kept as the display/audit handle:
/// `whsec_` plus 6 hex. Enough to tell endpoints apart in a list,
/// far too little to reconstruct the secret.
pub const SECRET_PREFIX_LEN: usize = 12;

/// Longest accepted endpoint name, in chars. A name is a
/// list/audit label, not a description; 64 matches the API-key
/// name cap precedent.
pub const MAX_NAME_CHARS: usize = 64;

/// Longest accepted pause reason, in chars.
pub const MAX_PAUSE_REASON_CHARS: usize = 128;

/// The event vocabulary (ADR-89 D2 + section 9): three money
/// events, the four v1.1 stock/product events, plus `ping`. An
/// older binary reading an endpoint subscribed to v1.1 types
/// fails closed (`CorruptRow`) through the same validation.
pub const EVENT_TYPES: [&str; 8] = [
    "sale.completed",
    "sale.voided",
    "refund.created",
    "stock.changed",
    "stock.low",
    "product.updated",
    "product.deleted",
    "ping",
];

/// Format a timestamp the way the schema's `strftime` defaults do
/// (`2026-12-29T12:00:00.000Z`), so stored strings compare
/// lexicographically in chronological order.
fn fmt_ts(ts: DateTime<Utc>) -> String {
    ts.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Why a registry operation was refused or failed.
///
/// No variant ever carries a secret, a ciphertext, a URL, or a URL
/// query: destination refusals are the stable
/// [`DestinationError`] codes, and rejected event types are the
/// operator's own vocabulary strings.
#[derive(Debug)]
pub enum WebhookError {
    /// Name empty after trim, over [`MAX_NAME_CHARS`], or carrying
    /// control characters. The payload says which.
    InvalidName(&'static str),
    /// `store_id` empty after trim or carrying control characters.
    InvalidStoreId,
    /// `created_by` empty after trim or carrying control
    /// characters.
    InvalidCreatedBy,
    /// Pause reason over [`MAX_PAUSE_REASON_CHARS`] or carrying
    /// control characters.
    InvalidPauseReason,
    /// An empty event-type list: an endpoint subscribed to nothing
    /// is a footgun, refused rather than stored.
    EmptyEventTypes,
    /// Event types outside the webhook vocabulary, in request order.
    RejectedEventTypes(Vec<String>),
    /// Destination shape/class refusal (ADR-89 D5); the code
    /// carries no URL, host, or resolved address.
    InvalidDestination(DestinationError),
    /// No such endpoint bound to the expected store. Unknown id
    /// and another store's id are the same shape — no oracle.
    NotFound,
    /// A stored row does not parse back into the contract (event
    /// types, destination class, or the active flag). Reads fail
    /// closed: a tampered row is never listed or delivered to.
    CorruptRow(&'static str),
    /// Sealing the secret failed (no per-install key available).
    /// Creation/rotation is refused and no row is written —
    /// never a weaker seal, never plaintext.
    SecretSealFailed,
    /// Opening the stored ciphertext failed. The daemon treats
    /// this as a delivery refusal, never a fallback secret.
    SecretOpenFailed,
    /// The database itself failed.
    Database(rusqlite::Error),
}

impl fmt::Display for WebhookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(why) => write!(f, "invalid webhook endpoint name: {why}"),
            Self::InvalidStoreId => write!(f, "invalid webhook endpoint store_id"),
            Self::InvalidCreatedBy => write!(f, "invalid webhook endpoint created_by"),
            Self::InvalidPauseReason => write!(f, "invalid webhook pause reason"),
            Self::EmptyEventTypes => {
                write!(
                    f,
                    "webhook endpoint must subscribe to at least one event type"
                )
            }
            Self::RejectedEventTypes(types) => {
                write!(
                    f,
                    "event types outside the webhook vocabulary: {}",
                    types.join(", ")
                )
            }
            Self::InvalidDestination(e) => write!(f, "{e}"),
            Self::NotFound => write!(f, "webhook endpoint not found"),
            Self::CorruptRow(why) => {
                write!(f, "stored webhook endpoint is corrupt ({why}); refusing")
            }
            Self::SecretSealFailed => {
                write!(f, "could not seal the webhook signing secret; refusing")
            }
            Self::SecretOpenFailed => {
                write!(f, "could not open the stored webhook signing secret")
            }
            Self::Database(e) => write!(f, "webhook registry database error: {e}"),
        }
    }
}

impl std::error::Error for WebhookError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidDestination(e) => Some(e),
            Self::Database(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for WebhookError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}

impl From<DestinationError> for WebhookError {
    fn from(e: DestinationError) -> Self {
        Self::InvalidDestination(e)
    }
}

/// Everything needed to register an endpoint. `now` is passed to
/// `create_on` explicitly so the door layer owns the clock and
/// tests are deterministic; `own_ports` are the desktop's own
/// listener ports, refused as loopback destinations (ADR-89 D5).
#[derive(Clone)]
pub struct NewWebhook {
    /// The one store this endpoint receives events for.
    pub store_id: String,
    /// Display label; trimmed, 1..=[`MAX_NAME_CHARS`] chars, no
    /// control characters.
    pub name: String,
    /// Destination URL, shape-validated against `class`; the
    /// validated normalisation is what is stored.
    pub url: String,
    /// Destination class (ADR-89 D5); `Private` is the explicit
    /// per-endpoint LAN opt-in.
    pub class: DestinationClass,
    /// Subscribed event types, a non-empty subset of
    /// [`EVENT_TYPES`]; duplicates are deduped in request order.
    pub event_types: Vec<String>,
    /// Who created the endpoint (user id), for audit.
    pub created_by: String,
    /// The desktop's own listener ports (local API at minimum).
    pub own_ports: Vec<u16>,
}

/// The editable fields of an endpoint. An edit is a new consent
/// act (ADR-89 D4): the destination is revalidated exactly as at
/// creation, including a class change's explicit opt-in.
#[derive(Clone)]
pub struct UpdateWebhook {
    /// Display label; same rules as creation.
    pub name: String,
    /// Destination URL; revalidated, normalisation stored.
    pub url: String,
    /// Destination class after the edit.
    pub class: DestinationClass,
    /// Subscribed event types after the edit.
    pub event_types: Vec<String>,
    /// The desktop's own listener ports.
    pub own_ports: Vec<u16>,
}

impl fmt::Debug for NewWebhook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Manual: `url` may carry a tokenised query — it must not
        // reach a log line through a stray `{:?}` (the
        // `WebhookEndpoint` precedent).
        f.debug_struct("NewWebhook")
            .field("store_id", &self.store_id)
            .field("name", &self.name)
            .field("url", &"<redacted>")
            .field("class", &self.class)
            .field("event_types", &self.event_types)
            .field("created_by", &self.created_by)
            .field("own_ports", &self.own_ports)
            .finish()
    }
}

impl fmt::Debug for UpdateWebhook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Manual: same tokenised-query rule as `NewWebhook`.
        f.debug_struct("UpdateWebhook")
            .field("name", &self.name)
            .field("url", &"<redacted>")
            .field("class", &self.class)
            .field("event_types", &self.event_types)
            .field("own_ports", &self.own_ports)
            .finish()
    }
}

/// An endpoint's metadata — everything a list may show. By
/// construction it cannot carry the secret or its ciphertext:
/// neither field exists here. `destination_class` is the stored
/// spelling (`public_https` / `private`).
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct WebhookEndpoint {
    /// Endpoint id (UUID v4); the audit handle for lifecycle acts.
    pub id: String,
    /// The store this endpoint is bound to.
    pub store_id: String,
    /// Display label.
    pub name: String,
    /// Validated destination URL. May carry a tokenised query:
    /// callers must never log or audit it whole (host only).
    pub url: String,
    /// Stored destination-class spelling.
    pub destination_class: String,
    /// Subscribed event types (the ADR-89 vocabulary).
    pub event_types: Vec<String>,
    /// First [`SECRET_PREFIX_LEN`] characters of the secret.
    pub secret_prefix: String,
    /// Whether the endpoint is live; `false` parks it (ADR-89 D4).
    pub active: bool,
    /// Why it is parked, or `None` while active.
    pub pause_reason: Option<String>,
    /// Creation timestamp, schema format (`...T...Z`).
    pub created_at: String,
    /// Last lifecycle-edit timestamp, schema format.
    pub updated_at: String,
    /// Who created the endpoint.
    pub created_by: String,
    /// Last successful (2xx) delivery, or `None`.
    pub last_success_at: Option<String>,
    /// Last failed delivery attempt, or `None`.
    pub last_failure_at: Option<String>,
    /// Consecutive dead-lettered deliveries (auto-pause input).
    pub consecutive_dead_letters: i64,
}

/// Manual `Debug`: `url` may carry a tokenised query and
/// `secret_prefix` is secret material (the first characters of the
/// signing secret), so neither may reach a log line through a
/// stray `{:?}` (the secret-debug gate, Wave 5 precedent).
impl fmt::Debug for WebhookEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebhookEndpoint")
            .field("id", &self.id)
            .field("store_id", &self.store_id)
            .field("name", &self.name)
            .field("url", &"<redacted>")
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

/// The result of creating or rotating: metadata plus the secret,
/// shown exactly once. Deliberately not `Serialize` — the door
/// layer decides the one response that carries it — and `Debug`
/// is manual so a stray `{:?}` in a log line cannot leak it.
pub struct CreatedWebhook {
    /// The endpoint's metadata.
    pub endpoint: WebhookEndpoint,
    /// The full `whsec_...` plaintext. This is the only copy that
    /// will ever exist outside the caller's hands; the stored row
    /// holds ciphertext only.
    pub secret: String,
}

/// Rotation returns the same shown-once shape as creation.
pub type RotatedWebhook = CreatedWebhook;

impl fmt::Debug for CreatedWebhook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreatedWebhook")
            .field("endpoint", &self.endpoint)
            .field("secret", &"<redacted>")
            .finish()
    }
}

/// The registry store: one dedicated connection to the global DB,
/// serialized behind a mutex (the [`super::api_keys::ApiKeyStore`]
/// precedent). The `*_on` functions are the implementation; this
/// wrapper is for callers that hold no connection of their own.
pub struct WebhookStore {
    conn: Mutex<Connection>,
}

impl fmt::Debug for WebhookStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebhookStore").finish_non_exhaustive()
    }
}

impl WebhookStore {
    /// Open the store on the global DB at `path`, on its own WAL
    /// connection. The file must already be migrated — the caller
    /// opens the global DB through the normal startup path first.
    pub fn open(path: &Path) -> Result<Self, WebhookError> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self::from_connection(conn))
    }

    /// Wrap an existing connection (tests, and callers that
    /// already hold the global DB handle). The connection must be
    /// migrated and is used exclusively by this store afterwards.
    pub fn from_connection(conn: Connection) -> Self {
        Self {
            conn: Mutex::new(conn),
        }
    }

    /// Register an endpoint. See `create_on`.
    pub fn create(
        &self,
        req: NewWebhook,
        now: DateTime<Utc>,
    ) -> Result<CreatedWebhook, WebhookError> {
        create_on(&self.lock(), req, now)
    }

    /// Every endpoint bound to `store_id`, oldest first.
    pub fn list(&self, store_id: &str) -> Result<Vec<WebhookEndpoint>, WebhookError> {
        list_on(&self.lock(), store_id)
    }

    /// One endpoint by id, store-scoped; `None` for an unknown id
    /// or another store's endpoint.
    pub fn get(&self, store_id: &str, id: &str) -> Result<Option<WebhookEndpoint>, WebhookError> {
        get_on(&self.lock(), store_id, id)
    }

    /// Edit an endpoint. See `update_on`.
    pub fn update(
        &self,
        store_id: &str,
        id: &str,
        update: UpdateWebhook,
        now: DateTime<Utc>,
    ) -> Result<WebhookEndpoint, WebhookError> {
        update_on(&self.lock(), store_id, id, update, now)
    }

    /// Park or resume an endpoint. See `set_active_on`.
    pub fn set_active(
        &self,
        store_id: &str,
        id: &str,
        active: bool,
        pause_reason: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<WebhookEndpoint, WebhookError> {
        set_active_on(&self.lock(), store_id, id, active, pause_reason, now)
    }

    /// Rotate the signing secret. See `rotate_on`.
    pub fn rotate(
        &self,
        store_id: &str,
        id: &str,
        now: DateTime<Utc>,
    ) -> Result<RotatedWebhook, WebhookError> {
        rotate_on(&self.lock(), store_id, id, now)
    }

    /// Delete an endpoint; `false` for an unknown id or another
    /// store's endpoint.
    pub fn delete(&self, store_id: &str, id: &str) -> Result<bool, WebhookError> {
        delete_on(&self.lock(), store_id, id)
    }

    /// How many endpoints bound to `store_id` are active — the
    /// ADR-89 D9 cap input.
    pub fn count_active(&self, store_id: &str) -> Result<usize, WebhookError> {
        count_active_on(&self.lock(), store_id)
    }

    /// Lock the connection, taking a poisoned lock rather than
    /// stalling the store forever: every write here is one
    /// transaction, so a panicked holder cannot have left a
    /// half-written row.
    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Register an endpoint on a caller-owned global-DB connection.
/// Validates name, store binding, creator, event types, and the
/// destination shape; generates 32 CSPRNG bytes, seals the secret
/// (failure refuses, no row), and inserts the endpoint active.
pub(crate) fn create_on(
    conn: &Connection,
    req: NewWebhook,
    now: DateTime<Utc>,
) -> Result<CreatedWebhook, WebhookError> {
    let name = validate_name(&req.name)?;
    let store_id = validate_identity_field(&req.store_id, WebhookError::InvalidStoreId)?;
    let created_by = validate_identity_field(&req.created_by, WebhookError::InvalidCreatedBy)?;
    let event_types = validate_event_types(&req.event_types)?;
    let destination = validate_destination_shape(&req.url, req.class, &req.own_ports)?;
    let secret = generate_secret();
    let secret_prefix = secret[..SECRET_PREFIX_LEN].to_string();
    let ciphertext = seal(&secret)?;
    let id = uuid::Uuid::new_v4().to_string();
    let event_types_json =
        serde_json::to_string(&event_types).map_err(|_| WebhookError::CorruptRow("event_types"))?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO webhook_endpoints_local \
         (id, store_id, name, url, destination_class, event_types, \
          secret_ciphertext, secret_prefix, active, pause_reason, \
          created_at, updated_at, created_by, last_success_at, \
          last_failure_at, consecutive_dead_letters) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, NULL, ?9, ?9, \
                 ?10, NULL, NULL, 0)",
        rusqlite::params![
            id,
            store_id,
            name,
            destination.url,
            req.class.as_str(),
            event_types_json,
            ciphertext,
            secret_prefix,
            fmt_ts(now),
            created_by,
        ],
    )?;
    tx.commit()?;
    Ok(CreatedWebhook {
        endpoint: WebhookEndpoint {
            id,
            store_id,
            name,
            url: destination.url,
            destination_class: req.class.as_str().to_string(),
            event_types,
            secret_prefix,
            active: true,
            pause_reason: None,
            created_at: fmt_ts(now),
            updated_at: fmt_ts(now),
            created_by,
            last_success_at: None,
            last_failure_at: None,
            consecutive_dead_letters: 0,
        },
        secret,
    })
}

const METADATA_COLUMNS: &str = "id, store_id, name, url, destination_class, event_types, \
                                secret_prefix, active, pause_reason, created_at, \
                                updated_at, created_by, last_success_at, \
                                last_failure_at, consecutive_dead_letters";

fn endpoint_from_row(row: &rusqlite::Row<'_>) -> Result<WebhookEndpoint, WebhookError> {
    let destination_class: String = row.get(4)?;
    if DestinationClass::parse(&destination_class).is_none() {
        return Err(WebhookError::CorruptRow("destination_class"));
    }
    let event_types = parse_event_types(&row.get::<_, String>(5)?)?;
    let active = match row.get::<_, i64>(7)? {
        0 => false,
        1 => true,
        _ => return Err(WebhookError::CorruptRow("active")),
    };
    Ok(WebhookEndpoint {
        id: row.get(0)?,
        store_id: row.get(1)?,
        name: row.get(2)?,
        url: row.get(3)?,
        destination_class,
        event_types,
        secret_prefix: row.get(6)?,
        active,
        pause_reason: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        created_by: row.get(11)?,
        last_success_at: row.get(12)?,
        last_failure_at: row.get(13)?,
        consecutive_dead_letters: row.get(14)?,
    })
}

/// Every endpoint bound to `store_id`, oldest first, on a
/// caller-owned connection. Never the secret or ciphertext —
/// [`WebhookEndpoint`] has no field for either.
pub(crate) fn list_on(
    conn: &Connection,
    store_id: &str,
) -> Result<Vec<WebhookEndpoint>, WebhookError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {METADATA_COLUMNS} FROM webhook_endpoints_local \
         WHERE store_id = ?1 ORDER BY created_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map([store_id], |row| Ok(endpoint_from_row(row)))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row??);
    }
    Ok(out)
}

/// One endpoint by id, store-scoped, or `None` for an unknown id
/// or another store's endpoint (same shape, no oracle).
pub(crate) fn get_on(
    conn: &Connection,
    store_id: &str,
    id: &str,
) -> Result<Option<WebhookEndpoint>, WebhookError> {
    let row = conn
        .query_row(
            &format!(
                "SELECT {METADATA_COLUMNS} FROM webhook_endpoints_local \
                 WHERE id = ?1 AND store_id = ?2"
            ),
            rusqlite::params![id, store_id],
            |row| Ok(endpoint_from_row(row)),
        )
        .optional()?;
    row.transpose()
}

/// Edit an endpoint's name/destination/event types, revalidating
/// the destination as a new consent act. Store-scoped: another
/// store's endpoint is [`WebhookError::NotFound`]. The secret,
/// active flag, and delivery counters are untouched.
pub(crate) fn update_on(
    conn: &Connection,
    store_id: &str,
    id: &str,
    update: UpdateWebhook,
    now: DateTime<Utc>,
) -> Result<WebhookEndpoint, WebhookError> {
    if get_on(conn, store_id, id)?.is_none() {
        return Err(WebhookError::NotFound);
    }
    let name = validate_name(&update.name)?;
    let event_types = validate_event_types(&update.event_types)?;
    let destination = validate_destination_shape(&update.url, update.class, &update.own_ports)?;
    let event_types_json =
        serde_json::to_string(&event_types).map_err(|_| WebhookError::CorruptRow("event_types"))?;
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE webhook_endpoints_local \
         SET name = ?1, url = ?2, destination_class = ?3, \
             event_types = ?4, updated_at = ?5 \
         WHERE id = ?6 AND store_id = ?7",
        rusqlite::params![
            name,
            destination.url,
            update.class.as_str(),
            event_types_json,
            fmt_ts(now),
            id,
            store_id,
        ],
    )?;
    tx.commit()?;
    if changed == 0 {
        return Err(WebhookError::NotFound);
    }
    get_on(conn, store_id, id)?.ok_or(WebhookError::NotFound)
}

/// Park (`active = false`, with an optional pause reason) or
/// resume an endpoint. Resuming clears the pause reason whatever
/// was passed. Store-scoped, NotFound shape for another store's
/// endpoint. Parked deliveries resume on re-enable inside their
/// age window; events captured while parked are not backfilled
/// (ADR-89 D4). That exclusion is recorded here, in the same
/// transaction as the flag flip: disabling opens a
/// `webhook_disabled_intervals` row and re-enabling closes it, so
/// fan-out can classify events by `occurred_at` whenever it next
/// runs — disable, capture and re-enable inside one poll window
/// backfill nothing, and an event captured while active but not
/// yet fanned out is not lost. Every disable passes through this
/// seam (operator door and `410` auto-disable alike); licence
/// pause never calls it and records no interval (D9). Repeating
/// the current state records nothing new. An endpoint disabled
/// before the interval ledger existed has no open row: its last
/// lifecycle edit (`updated_at`, stamped at the disable unless
/// edited while parked) is the best available interval start, so
/// the first post-upgrade transition backfills the row from there
/// rather than leaving the window unrecorded.
pub(crate) fn set_active_on(
    conn: &Connection,
    store_id: &str,
    id: &str,
    active: bool,
    pause_reason: Option<&str>,
    now: DateTime<Utc>,
) -> Result<WebhookEndpoint, WebhookError> {
    let reason = if active {
        None
    } else {
        match pause_reason {
            Some(raw) => Some(validate_pause_reason(raw)?),
            None => None,
        }
    };
    let before = get_on(conn, store_id, id)?.ok_or(WebhookError::NotFound)?;
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE webhook_endpoints_local \
         SET active = ?1, pause_reason = ?2, updated_at = ?3 \
         WHERE id = ?4 AND store_id = ?5",
        rusqlite::params![i64::from(active), reason, fmt_ts(now), id, store_id,],
    )?;
    if changed == 0 {
        return Err(WebhookError::NotFound);
    }
    if active && !before.active {
        let closed = tx.execute(
            "UPDATE webhook_disabled_intervals SET disabled_until = ?1 \
             WHERE endpoint_id = ?2 AND store_id = ?3 \
               AND disabled_until IS NULL",
            rusqlite::params![fmt_ts(now), id, store_id],
        )?;
        if closed == 0 && before.updated_at < fmt_ts(now) {
            // Disabled before the ledger existed: record the
            // window from the last lifecycle edit.
            tx.execute(
                "INSERT INTO webhook_disabled_intervals \
                 (id, endpoint_id, store_id, disabled_from, disabled_until) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    id,
                    store_id,
                    before.updated_at,
                    fmt_ts(now),
                ],
            )?;
        }
    } else if !active {
        let open: i64 = tx.query_row(
            "SELECT COUNT(*) FROM webhook_disabled_intervals \
             WHERE endpoint_id = ?1 AND store_id = ?2 \
               AND disabled_until IS NULL",
            rusqlite::params![id, store_id],
            |row| row.get(0),
        )?;
        if open == 0 {
            // A fresh disable starts now; an already-parked
            // endpoint with no open row was disabled before the
            // ledger existed, so its window starts at the last
            // lifecycle edit (clamped against clock skew).
            let from = if before.active {
                fmt_ts(now)
            } else {
                before.updated_at.min(fmt_ts(now))
            };
            tx.execute(
                "INSERT INTO webhook_disabled_intervals \
                 (id, endpoint_id, store_id, disabled_from, disabled_until) \
                 VALUES (?1, ?2, ?3, ?4, NULL)",
                rusqlite::params![uuid::Uuid::new_v4().to_string(), id, store_id, from],
            )?;
        }
    }
    tx.commit()?;
    get_on(conn, store_id, id)?.ok_or(WebhookError::NotFound)
}

/// One recorded disabled window for an endpoint: events with
/// `occurred_at` in `[from, until)` are excluded from fan-out
/// (ADR-89 D4); `until` is `None` while still disabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisabledInterval {
    /// The endpoint the window belongs to.
    pub endpoint_id: String,
    /// When the endpoint was disabled (schema timestamp format).
    pub from: String,
    /// When it was re-enabled, or `None` while still disabled.
    pub until: Option<String>,
}

/// Every disabled interval recorded for endpoints bound to
/// `store_id`, oldest first — the fan-out exclusion input.
pub(crate) fn disabled_intervals_on(
    conn: &Connection,
    store_id: &str,
) -> Result<Vec<DisabledInterval>, WebhookError> {
    let mut stmt = conn.prepare(
        "SELECT endpoint_id, disabled_from, disabled_until \
         FROM webhook_disabled_intervals WHERE store_id = ?1 \
         ORDER BY disabled_from ASC, id ASC",
    )?;
    let rows = stmt.query_map([store_id], |row| {
        Ok(DisabledInterval {
            endpoint_id: row.get(0)?,
            from: row.get(1)?,
            until: row.get(2)?,
        })
    })?;
    rows.collect::<Result<_, _>>().map_err(WebhookError::from)
}

/// Rotate the signing secret: a fresh `whsec_...` shown once,
/// resealed, prefix updated. The old secret verifies nothing from
/// this moment — there is no dual-secret grace window in v1
/// (ADR-89 D4). Sealing failure refuses and leaves the old secret
/// in place.
pub(crate) fn rotate_on(
    conn: &Connection,
    store_id: &str,
    id: &str,
    now: DateTime<Utc>,
) -> Result<RotatedWebhook, WebhookError> {
    if get_on(conn, store_id, id)?.is_none() {
        return Err(WebhookError::NotFound);
    }
    let secret = generate_secret();
    let secret_prefix = secret[..SECRET_PREFIX_LEN].to_string();
    let ciphertext = seal(&secret)?;
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE webhook_endpoints_local \
         SET secret_ciphertext = ?1, secret_prefix = ?2, \
             updated_at = ?3 \
         WHERE id = ?4 AND store_id = ?5",
        rusqlite::params![ciphertext, secret_prefix, fmt_ts(now), id, store_id],
    )?;
    tx.commit()?;
    if changed == 0 {
        return Err(WebhookError::NotFound);
    }
    let endpoint = get_on(conn, store_id, id)?.ok_or(WebhookError::NotFound)?;
    Ok(CreatedWebhook { endpoint, secret })
}

/// Delete an endpoint, store-scoped. Returns `true` when a row
/// was removed; unknown id and another store's endpoint are both
/// `false`. Cancelling the endpoint's pending deliveries is the
/// store-DB side of ADR-89 D4 and lands with the delivery slice.
pub(crate) fn delete_on(conn: &Connection, store_id: &str, id: &str) -> Result<bool, WebhookError> {
    let tx = conn.unchecked_transaction()?;
    // The interval ledger has no foreign key (the credential wipe
    // must never be refused by it), so the delete door removes an
    // endpoint's windows itself, in the same transaction.
    tx.execute(
        "DELETE FROM webhook_disabled_intervals \
         WHERE endpoint_id = ?1 AND store_id = ?2",
        rusqlite::params![id, store_id],
    )?;
    let changed = tx.execute(
        "DELETE FROM webhook_endpoints_local WHERE id = ?1 AND store_id = ?2",
        rusqlite::params![id, store_id],
    )?;
    tx.commit()?;
    Ok(changed > 0)
}

/// How many endpoints bound to `store_id` are active.
pub(crate) fn count_active_on(conn: &Connection, store_id: &str) -> Result<usize, WebhookError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM webhook_endpoints_local \
         WHERE store_id = ?1 AND active = 1",
        [store_id],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(count).unwrap_or(0))
}

/// Open an endpoint's signing secret for the delivery daemon.
/// `pub(crate)` and store-scoped by design: the plaintext exists
/// only at send time, never in metadata, a list, an audit row, or
/// a queued payload (ADR-89 D4). Another store's endpoint is
/// [`WebhookError::NotFound`], the same shape as an unknown id.
#[allow(dead_code)] // daemon slice is the first production caller; tests pin it now
pub(crate) fn decrypt_secret_on(
    conn: &Connection,
    store_id: &str,
    id: &str,
) -> Result<String, WebhookError> {
    let ciphertext: Option<String> = conn
        .query_row(
            "SELECT secret_ciphertext FROM webhook_endpoints_local \
             WHERE id = ?1 AND store_id = ?2",
            rusqlite::params![id, store_id],
            |row| row.get(0),
        )
        .optional()?;
    let ciphertext = ciphertext.ok_or(WebhookError::NotFound)?;
    kasirmu_core::crypto::decrypt_webhook_secret(&ciphertext)
        .map_err(|_| WebhookError::SecretOpenFailed)
}

/// 32 CSPRNG bytes as 64 lowercase hex behind the `whsec_`
/// prefix — the API-key plaintext precedent, at the same strength.
fn generate_secret() -> String {
    use rand::Rng;
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!("{SECRET_PREFIX}{}", hex::encode(bytes))
}

/// Seal a secret under the webhook-secret at-rest family. The
/// core shim re-exports kasirmu-crypto whole, so no direct
/// kasirmu-crypto dependency is needed here.
fn seal(secret: &str) -> Result<String, WebhookError> {
    kasirmu_core::crypto::encrypt_webhook_secret(secret).map_err(|_| WebhookError::SecretSealFailed)
}

/// Trim and validate an endpoint name through the foundation
/// identity seam (padding is paste noise, blank is absent,
/// control characters refuse), then the length cap.
fn validate_name(raw: &str) -> Result<String, WebhookError> {
    let name = foundation::identity::trimmed_identity_strict_control(Some(raw.to_string())).ok_or(
        WebhookError::InvalidName("must not be empty or contain control characters"),
    )?;
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(WebhookError::InvalidName("must be at most 64 characters"));
    }
    Ok(name)
}

/// Trim and validate a pause reason: non-empty after trim, no
/// control characters, bounded length.
fn validate_pause_reason(raw: &str) -> Result<String, WebhookError> {
    let reason = foundation::identity::trimmed_identity_strict_control(Some(raw.to_string()))
        .ok_or(WebhookError::InvalidPauseReason)?;
    if reason.chars().count() > MAX_PAUSE_REASON_CHARS {
        return Err(WebhookError::InvalidPauseReason);
    }
    Ok(reason)
}

/// Trim and validate an identity-ish field (`store_id`,
/// `created_by`) through the foundation identity seam.
fn validate_identity_field(raw: &str, err: WebhookError) -> Result<String, WebhookError> {
    foundation::identity::trimmed_identity_strict_control(Some(raw.to_string())).ok_or(err)
}

/// Dedupe (request order) and validate against the vocabulary.
/// Empty is refused outright; unknown types are named.
fn validate_event_types(raw: &[String]) -> Result<Vec<String>, WebhookError> {
    let mut types: Vec<String> = Vec::new();
    for event_type in raw {
        if !types.contains(event_type) {
            types.push(event_type.clone());
        }
    }
    if types.is_empty() {
        return Err(WebhookError::EmptyEventTypes);
    }
    let rejected: Vec<String> = types
        .iter()
        .filter(|t| !EVENT_TYPES.contains(&t.as_str()))
        .cloned()
        .collect();
    if !rejected.is_empty() {
        return Err(WebhookError::RejectedEventTypes(rejected));
    }
    Ok(types)
}

/// Parse the stored JSON event-type list, re-validating against
/// the vocabulary: a tampered row fails closed.
fn parse_event_types(stored: &str) -> Result<Vec<String>, WebhookError> {
    let types: Vec<String> =
        serde_json::from_str(stored).map_err(|_| WebhookError::CorruptRow("event_types"))?;
    validate_event_types(&types).map_err(|_| WebhookError::CorruptRow("event_types"))
}

#[path = "webhook_sender.rs"]
pub mod sender;

#[path = "webhook_delivery.rs"]
pub mod delivery;

#[cfg(test)]
#[path = "webhooks_tests.rs"]
mod tests;
