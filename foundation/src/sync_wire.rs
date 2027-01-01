//! Sync wire vocabulary — the pure types and rules every sync surface
//! shares, below `kasirmu-core` so the canonical engine
//! (`platform-sync`), the frozen core client (ADR-80), the bridge, and
//! the shells all name ONE definition without a dependency cycle.
//!
//! Moved here from `kasirmu-core` (`offline.rs`, `sync_client/types.rs`,
//! `sync_auth.rs`, `sync_client.rs`) as the ADR-80 extraction's first
//! slice: pure vocabulary only. Transport (reqwest readers, HTTP calls),
//! persistence (`SyncConfig::from_settings`, outcome appliers), and the
//! snapshot upsert stay in core; core re-exports every name here at its
//! old path (`kasirmu_core::offline::…`, `kasirmu_core::sync_client::…`)
//! so no caller changes.
//!
//! Invariants carried verbatim from the originals: a 401 is SPLIT
//! (`AuthExpired` vs `AuthInvalid`) so a caller can refresh-and-retry
//! exactly once on an expired token; a duplicate-id reason is NOT a
//! rejection (ids are client-generated once at enqueue, so the server
//! already holding one means this item was pushed before); secret-named
//! fields never print in `Debug`.

use serde::{Deserialize, Serialize};

/// Default maximum number of pending outbox items to push in a single sync batch (ADR #59 / O-M03).
pub const DEFAULT_MAX_OUTBOX_BATCH_ITEMS: usize = 100;

/// The sync envelope version this build speaks (G3.1).
///
/// Every [`OfflineQueueItem`] carries it as `v`. Additive payload
/// evolution — a new optional field an older receiver ignores — is free
/// and does NOT bump this. A breaking change either mints a new action
/// name or bumps `v`; a receiver refuses an item whose `v` is newer than
/// the version it knows (permanent validation, quarantined for an
/// operator) rather than guessing at semantics it does not implement.
/// The server forwards `v` opaquely: it stores and returns the value
/// without interpreting or refusing it, so the refusal decision stays
/// with the receiving terminal.
pub const SYNC_ENVELOPE_VERSION: u32 = 1;

/// Serde default for [`OfflineQueueItem::v`]: an item minted before the
/// field existed carries no `v` on the wire and IS version 1.
fn default_envelope_version() -> u32 {
    SYNC_ENVELOPE_VERSION
}

/// Sync priority tier for offline queue items (P-2 spec §Priority tiers).
///
/// Lower numeric values indicate higher priority. Items are sorted by
/// priority before batching so Critical items always transmit before
/// Normal items, which always transmit before Low items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(i32)]
pub enum SyncPriority {
    /// Sale completions, voids — must propagate before anything else.
    Critical = 0,
    /// Product creation, stock adjustments, inventory changes.
    Normal = 1,
    /// Settings changes, branding updates, low-urgency metadata.
    Low = 2,
}

/// Default priority for new queue items.
fn default_priority() -> SyncPriority {
    SyncPriority::Normal
}

impl From<i32> for SyncPriority {
    fn from(v: i32) -> Self {
        match v {
            0 => SyncPriority::Critical,
            2 => SyncPriority::Low,
            _ => SyncPriority::Normal,
        }
    }
}

impl SyncPriority {
    /// Stable lowercase string for DTO serialization (OFF-09).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::Normal => "normal",
            Self::Low => "low",
        }
    }

    /// Parse a lowercase priority string back into a tier (OFF-09).
    ///
    /// Unknown values fall back to `Normal` so a stale front-end can
    /// never escalate a payload into a `Critical` tier by accident.
    pub fn from_str_lenient(s: &str) -> Self {
        match s {
            "critical" => Self::Critical,
            "low" => Self::Low,
            _ => Self::Normal,
        }
    }
}

/// A queued offline transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineQueueItem {
    /// Internal row id (UUID v7).
    pub id: String,
    /// The action to perform (e.g. "complete_sale", "void_sale").
    pub action: String,
    /// JSON-serialized payload for the action.
    pub payload: String,
    /// Queue status: pending, synced, or failed.
    pub status: OfflineQueueStatus,
    /// Number of retry attempts.
    pub retry_count: i64,
    /// Last error message, if any.
    pub last_error: Option<String>,
    /// Tenant / store ID for multi-tenant cloud isolation.
    /// Defaults to "default" for single-store deployments.
    #[serde(default = "default_tenant_id")]
    pub tenant_id: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 sync timestamp.
    pub synced_at: Option<String>,
    /// Sync priority tier (P-2). Critical items transmit before Normal/Low.
    #[serde(default = "default_priority")]
    pub priority: SyncPriority,
    /// Terminal that ORIGINATED this mutation, when its producer knew it (C3).
    ///
    /// Nullable on purpose, and a `None` means "unknown" — never an empty
    /// string and never a default. The column was added with no backfill,
    /// because a guessed origin would make the self-origin check suppress a
    /// legitimate deduction (silent stock loss), so a reader must treat a
    /// `None` as "not proven self-originated" rather than as "not
    /// self-originated".
    #[serde(default)]
    pub origin_terminal_id: Option<String>,
    /// Optional sale ID associated with this mutation for O(1) point-probe idempotency (O-M04).
    #[serde(default)]
    pub sale_id: Option<String>,
    /// Sync envelope version (G3.1). Producers stamp
    /// [`SYNC_ENVELOPE_VERSION`]; a legacy item with no `v` on the wire
    /// deserialises as version 1. See the constant for the evolution rule.
    #[serde(default = "default_envelope_version")]
    pub v: u32,
}

/// Status of an offline queue item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfflineQueueStatus {
    /// Waiting to be synced.
    Pending,
    /// Successfully synced to the server.
    Synced,
    /// Sync failed after multiple retries.
    Failed,
}

/// Default tenant ID for single-store deployments.
fn default_tenant_id() -> String {
    String::from("default")
}

impl OfflineQueueStatus {
    /// Return the status as a stored string value.
    pub fn as_stored_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Synced => "synced",
            Self::Failed => "failed",
        }
    }

    /// Parse a stored string value into a status.
    pub fn from_stored_str(s: &str) -> Option<Self> {
        match s {
            "pending" => Some(Self::Pending),
            "synced" => Some(Self::Synced),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

impl OfflineQueueItem {
    /// Create a new offline queue item with the default tenant ("default").
    pub fn new(action: impl Into<String>, payload: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            action: action.into(),
            payload: payload.into(),
            status: OfflineQueueStatus::Pending,
            retry_count: 0,
            last_error: None,
            created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            synced_at: None,
            tenant_id: String::from("default"),
            priority: SyncPriority::Normal,
            origin_terminal_id: None,
            sale_id: None,
            v: SYNC_ENVELOPE_VERSION,
        }
    }

    /// Create a new offline queue item scoped to the given tenant.
    pub fn with_tenant(
        action: impl Into<String>,
        payload: impl Into<String>,
        tenant_id: impl Into<String>,
    ) -> Self {
        let mut item = Self::new(action, payload);
        item.tenant_id = tenant_id.into();
        item
    }

    /// Create a new queue item with a specific sync priority.
    pub fn with_priority(
        action: impl Into<String>,
        payload: impl Into<String>,
        priority: SyncPriority,
    ) -> Self {
        let mut item = Self::new(action, payload);
        item.priority = priority;
        item
    }
}

/// Order a pending batch the way a push MUST send it — THE shared expression.
///
/// This is the ONE definition of the queue's transmit order. It lives here, in
/// `foundation::sync_wire` (re-exported as `kasirmu_core::offline`), because every push path already depends on this
/// crate (via the core re-export): the daemon and the engine (platform-sync), the desktop bridge
/// (kasirmu-bridge), and the tablet (kasirmu-mobile). Before this existed the
/// same rule was written out at each of those sites, which is how they came to
/// disagree — one of them sorted by priority only.
///
/// # The order, and why priority ALONE is not enough
///
/// Ascending `priority` is the P-2 contract: [`SyncPriority`] derives `Ord`
/// with Critical=0 < Normal=1 < Low=2, so lower transmits first. But that is
/// not a total order. It has three values and most items are `Critical`
/// (every sale, void, refund and payment split), so ties are the COMMON case
/// rather than the corner. The key is therefore total, in three parts:
///
/// 1. `priority` — the contract above, higher tier first;
/// 2. `created_at` — the arrival order `Store::list_pending_offline`
///    already returns and documents (`ORDER BY created_at ASC`), preserved
///    WITHIN a tier so the oldest critical sale still goes first;
/// 3. `id` — a UUID v7 primary key: unique, and itself time-ordered.
///    This is the part that makes the order DETERMINISTIC rather than merely
///    stable. `created_at` is millisecond precision, so two items enqueued
///    in the same millisecond compare equal on the first two keys and would
///    otherwise fall back to SQLite's unspecified row order, reordering
///    between runs.
///
/// # Reorders in place, on purpose
///
/// The sort is applied ONCE, before the push, and every downstream consumer
/// iterates that SAME vector: the batch is sent as-is, and the per-item
/// outcomes are matched back by index. The server is explicit that this
/// alignment is load-bearing — a reordering would mark the WRONG items as
/// synced or failed. So this takes `&mut` and reorders the caller's own
/// vector rather than returning a parallel sorted copy.
pub fn order_for_push(items: &mut [OfflineQueueItem]) {
    // The comparison is `compare_for_push`, the ONE key, held directly below
    // and reused by any caller that has to sort indexes rather than values.
    <[OfflineQueueItem]>::sort_by(items, compare_for_push);
}

/// Compare two queue items by THE transmit key: `priority`, then
/// `created_at`, then `id`. This is the ONE comparison — [`order_for_push`]
/// sorts with it, and any caller that has to order indexes instead of values
/// uses the same function rather than writing the tuple out again.
///
/// **Public for exactly that reason.** `platform/sync::build_batches` needs
/// the transmit order of a backlog it must not copy, so it sorts an index
/// vector with this comparison. Exposing one comparison keeps C49's "one
/// definition" promise; a second copy of the key at a call site is the
/// divergent-twin failure that rule exists to prevent.
///
/// Every caller sorts through this one function, so the tuple below is the
/// only place the key exists.
#[must_use]
pub fn compare_for_push(a: &OfflineQueueItem, b: &OfflineQueueItem) -> std::cmp::Ordering {
    (a.priority, &a.created_at, &a.id).cmp(&(b.priority, &b.created_at, &b.id))
}

/// Per-item outcome returned by the server's `POST /api/sync/push`.
///
/// The single definition of this type: `platform_sync::transport` re-exports
/// it (`pub use kasirmu_core::sync_client::PushOutcome`), so both the
/// `kasirmu_core::sync_client::PushOutcome` and the
/// `platform_sync::transport::PushOutcome` import paths resolve to this enum.
// `large_enum_variant` is allowed rather than fixed, and the reason is that the
// clippy-suggested fix (boxing `OfflineQueueItem`) is a PUBLIC API change to a wire type
// re-exported by `platform_sync::transport`. It would force `Box::new` at every
// construction site across four crates -- `platform/sync`'s transport, daemon and
// integration tests, `apps/cloud-server`'s openapi test, and this crate's own -- to save
// bytes on a type that is constructed once per CONFLICTING item, not per successful push.
// A conflict is the rare path; the cost the lint protects against is paid on it only.
// Flagged by clippy 1.98 (2026-10-23) as a workspace-wide -D warnings failure.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum PushOutcome {
    /// Item was accepted and applied by the server.
    Accepted,
    /// Item conflicted with the server version.
    Conflict(OfflineQueueItem),
    /// Item was rejected with a reason.
    Rejected {
        /// Human-readable rejection reason from the server.
        reason: String,
    },
}

/// Prefix the cloud server puts on the `Rejected` reason when a pushed item's
/// id already exists (`apps/cloud-server/src/sync_store.rs` `push_batch`,
/// `format!("duplicate id: {}", item.id)`).
///
/// A duplicate id is NOT a rejection: item ids are client-generated UUIDs
/// assigned once at enqueue, so the only way the server already holds an id is
/// that THIS item was pushed before — the canonical case being a crash between
/// the server insert and the local `mark_offline_synced`, then a re-push on
/// recovery. The data is safely on the server; the correct local state is
/// `synced`, not a terminal `failed`. The server itself agrees: it labels
/// duplicate-id outcomes `"conflict"` (not `"rejected"`) in its push metrics
/// (`sync_api.rs`). Both the immediate
/// `kasirmu_core::sync_client::apply_sync_outcomes` and the daemon's
/// `apply_push_results` route these to synced via this predicate.
pub const DUPLICATE_ID_REJECTION_PREFIX: &str = "duplicate id:";

/// Whether a `Rejected` reason is an idempotent-replay duplicate (already on
/// the server) rather than a genuine rejection.
pub fn is_duplicate_id_rejection(reason: &str) -> bool {
    reason.starts_with(DUPLICATE_ID_REJECTION_PREFIX)
}

/// Result of a single sync attempt.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct SyncAttemptResult {
    /// Number of items successfully synced.
    pub synced: usize,
    /// Number of items that failed to sync.
    pub failed: usize,
    /// Error message if the entire sync failed (e.g. network error).
    pub error: Option<String>,
    /// The server rejected the attempt because this tenant is on the
    /// `free` plan (ADR sync-plan-gating). The UI shows an upgrade prompt
    /// and queued items stay `pending` — they are valid, just gated.
    #[serde(default)]
    pub plan_required: bool,
}

/// Typed HTTP error from the sync client (ADR sync-auth-hardening P1/P4).
///
/// 401 responses are split so callers can refresh the stored token and retry
/// exactly once when it EXPIRED, while treating a genuinely invalid key as a
/// configuration problem that must not be masked by a refresh.
#[derive(Debug, thiserror::Error)]
pub enum SyncHttpError {
    /// The server said the token expired (HTTP 401 + `token_expired`, or a
    /// bare 401 from an older server). Safe to refresh the API key and
    /// retry once.
    #[error("sync server rejected authentication: token expired (HTTP 401)")]
    AuthExpired,

    /// The server said the token is invalid, missing, or revoked
    /// (HTTP 401 + a structured code other than `token_expired`, e.g.
    /// `invalid_token` / `missing_token` / `token_revoked`). A
    /// configuration or revocation problem — do NOT refresh; surface
    /// the error.
    #[error("sync server rejected authentication: invalid token (HTTP 401)")]
    AuthInvalid,

    /// The tenant is on the `free` plan and cloud sync is gated
    /// (HTTP 403 + `plan_required`, ADR sync-plan-gating). Terminal: do
    /// NOT refresh, retry, or quarantine — surface the upgrade prompt.
    #[error("cloud sync requires a paid plan (HTTP 403 plan_required)")]
    PlanRequired,

    /// The server returned a non-2xx status other than 401.
    #[error("sync server returned {status}: {body}")]
    Server {
        /// HTTP status code.
        status: u16,
        /// Response body for diagnostics.
        body: String,
    },

    /// The request failed at the network layer (connect, timeout, DNS).
    #[error("sync request failed: {0}")]
    Network(String),

    /// The response could not be parsed.
    #[error("sync response parse failed: {0}")]
    Parse(String),

    /// The HTTP client could not be constructed.
    #[error("failed to build HTTP client: {0}")]
    Client(String),
}

// ── Bounded response bodies ─────────────────────────────────────────
//
// `resp.json()` / `resp.text()` buffer to EOF with no ceiling, and the
// sync clients run with gzip on: a hostile or compromised server (or a
// proxy in front of one) can answer a 64 KiB push batch with a body —
// or a small gzip bomb — that decompresses until the terminal OOMs.
// Every sync response therefore reads through the streaming capped
// readers below. `chunk()` yields DECOMPRESSED bytes, so the cap binds
// the size that lands in memory, not the wire size or the (forgeable,
// compression-blind) Content-Length header; reading stops the moment
// the cap is crossed instead of buffering the whole body first.
//
// Cap rationale, from the client batching contract (daemon batches are
// ≤64 KiB estimated / ≤100 items; the legacy path sends ≤100 items):
//
// * push ack / error / small JSON: 1 MiB. An ack carries ≤100 outcomes
//   for a ≤64 KiB batch; even conflict outcomes echoing whole items
//   stay near the batch size. 1 MiB is 16× the batch — generous, not
//   a new restriction on any legitimate ack, token, plan, memo ack,
//   QRIS answer, or image-batch verdict.
// * pull page / snapshot: 64 MiB. A pull page is ≤500 items and the
//   cloud now budgets a page at 8 MiB estimated, but an older server
//   has no page budget: 64 MiB admits 500 items averaging 128 KiB of
//   payload. A snapshot is the whole reference catalog (products +
//   tax rates + users); at ~300 bytes a product row, 64 MiB is on the
//   order of 200k products — far past any real catalog, while still
//   refusing a decompression bomb. Do not lower these without
//   re-measuring legitimate snapshot sizes: a too-tight cap here
//   bricks anchor-expiry recovery for large tenants.
/// Cap for a push acknowledgement body (see module rationale above).
pub const SYNC_PUSH_ACK_MAX_BYTES: usize = 1024 * 1024;
/// Cap for an error body: taken (truncated) at this size, never buffered whole.
pub const SYNC_ERROR_BODY_MAX_BYTES: usize = 1024 * 1024;
/// Cap for small JSON answers (token, plan, registration, memo/QRIS ack).
pub const SYNC_SMALL_RESPONSE_MAX_BYTES: usize = 1024 * 1024;
/// Cap for a pull page body (500 items; see rationale above).
pub const SYNC_PULL_PAGE_MAX_BYTES: usize = 64 * 1024 * 1024;
/// Cap for a snapshot body (whole reference catalog; see rationale above).
pub const SYNC_SNAPSHOT_MAX_BYTES: usize = 64 * 1024 * 1024;
/// Cap for the active-memo list: complete tenant memo state with bodies,
/// so larger than a small ack, far smaller than a snapshot.
pub const SYNC_MEMO_LIST_MAX_BYTES: usize = 16 * 1024 * 1024;

/// The structured `error` code of a JSON error body, in three states:
/// `None` means no structured code is present (not JSON, or no `error`
/// field) and the legacy substring reading applies; `Some(Some(code))`
/// is the code the server actually sent; `Some(None)` is a structured
/// body whose `error` value is not a string — a garbled answer that
/// must fail closed rather than reopen the substring reading prose
/// could flip. Mirrors the platform-sync transport classifier so the
/// frozen core client and the canonical engine cannot drift.
pub(crate) fn structured_error_code(body: &str) -> Option<Option<String>> {
    let value = serde_json::from_str::<serde_json::Value>(body).ok()?;
    let code = value.get("error")?;
    Some(code.as_str().map(str::to_owned))
}

/// Whether a 403 body is the terminal plan gate (ADR
/// sync-plan-gating). A structured code decides; only a body with no
/// structured code (older server / proxy prose) keeps the legacy
/// substring reading, so a `message` mentioning plan_required can no
/// longer make an unrelated 403 terminal.
pub(crate) fn body_is_plan_required(body: &str) -> bool {
    match structured_error_code(body) {
        Some(Some(code)) => code == "plan_required",
        Some(None) => false,
        None => body.contains("plan_required"),
    }
}

/// Classify a 401 response body (ADR sync-auth-hardening P4).
///
/// Servers with structured errors say `token_expired` / `invalid_token` /
/// `missing_token` / `token_revoked`. A structured code decides when
/// present — any code other than `token_expired` (a revoked credential,
/// `invalid_admin_key`, a garbled non-string code) is a credential
/// problem a refresh must not overwrite, and prose mentioning another
/// code cannot flip the verdict. Bodies with no structured code keep
/// the legacy substring reading, and a bare 401 (older server) is
/// treated as stale auth so the refresh-and-retry behaviour from P1
/// keeps working.
fn classify_401(body: &str) -> SyncHttpError {
    if let Some(code) = structured_error_code(body) {
        return if code.as_deref() == Some("token_expired") {
            SyncHttpError::AuthExpired
        } else {
            SyncHttpError::AuthInvalid
        };
    }
    if body.contains("token_expired") {
        SyncHttpError::AuthExpired
    } else if body.contains("invalid_token") || body.contains("missing_token") {
        SyncHttpError::AuthInvalid
    } else {
        SyncHttpError::AuthExpired
    }
}

/// Classify a non-2xx HTTP status into a typed [`SyncHttpError`]
/// (ADR sync-auth-hardening P4 + ADR sync-plan-gating).
///
/// Used by both `send_items_to_server` and `fetch_snapshot_from_server` so
/// the push and pull paths agree on 401/403 semantics:
///
/// - `401` → `AuthExpired` / `AuthInvalid` (refresh only on expiry).
/// - `403` + `plan_required` → `PlanRequired` (terminal — no refresh,
///   no retry, no quarantine).
/// - anything else → `Server { status, body }`.
pub fn classify_http_status(status: u16, body: &str) -> SyncHttpError {
    if status == 401 {
        classify_401(body)
    } else if status == 403 && body_is_plan_required(body) {
        SyncHttpError::PlanRequired
    } else {
        SyncHttpError::Server {
            status,
            body: body.to_owned(),
        }
    }
}

/// Result of a `pull_snapshot` round-trip.
///
/// The three counts tell the UI how many rows landed in the local
/// cache for each domain (products, tax rates, users). `error` is
/// populated when the entire pull failed at the network or decode
/// stage — partial successes are surfaced as `Ok` with the per-domain
/// counts.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct PullResult {
    /// Number of products upserted from the server snapshot.
    pub products_pulled: usize,
    /// Number of tax rates upserted from the server snapshot.
    pub tax_rates_pulled: usize,
    /// Number of users upserted from the server snapshot.
    pub users_pulled: usize,
    /// Error message if the entire pull failed (e.g. network error).
    pub error: Option<String>,
}

/// Result of a health-check ping to the cloud server.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PingResult {
    /// Whether the server responded successfully.
    pub ok: bool,
    /// Status text (e.g. "Connected", "Connection refused", etc.).
    pub status: String,
    /// Round-trip latency in milliseconds, if the ping succeeded.
    pub latency_ms: Option<u64>,
    /// Whether the stored credential was accepted, when one was checked.
    ///
    /// `ok` alone answers "did something reply?" — `/health` is public, so
    /// a green `ok` says nothing about whether sync can actually run. This
    /// carries the credential's own verdict alongside it, so a renderer can
    /// tell "connected and authorised" from "connected but every push will
    /// 401". `None` means no credential check was made (a probe with no
    /// stored key, or a reachability-only caller).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<SyncAuthHealth>,
}

/// Format an ISO-8601 expiry timestamp as a human-readable relative duration.
///
/// Returns strings like "in 2 hours", "in 3 days", "in 5 minutes", or
/// the raw timestamp if parsing fails.
pub fn format_expiry(iso: &str) -> String {
    // Try RFC 3339 first (the most common ISO-8601 variant from APIs).
    let Ok(expiry) = chrono::DateTime::parse_from_rfc3339(iso) else {
        return format!("expires {iso}");
    };
    let now = chrono::Utc::now();
    let dur = expiry.signed_duration_since(now);

    if dur.num_seconds() <= 0 {
        return "expired".into();
    }

    let mins = dur.num_minutes();
    let hours = dur.num_hours();
    let days = dur.num_days();

    if days >= 2 {
        format!("expires in {days} days")
    } else if days == 1 {
        "expires in 1 day".into()
    } else if hours >= 2 {
        format!("expires in {hours} hours")
    } else if hours == 1 {
        "expires in 1 hour".into()
    } else if mins >= 2 {
        format!("expires in {mins} minutes")
    } else if mins == 1 {
        "expires in 1 minute".into()
    } else {
        "expires in less than a minute".into()
    }
}

/// The authenticated half of a sync probe's answer.
///
/// `/health` is PUBLIC (`apps/unified/Caddyfile` routes it, and
/// `kasirmu-api`'s `/api/v1/health` is exempt from the read gate), so a
/// `ping_server` success proves only that a socket answered. It cannot
/// distinguish "sync will work" from "the credential is missing or dead" —
/// and that gap is exactly what let an enabled-but-unauthorised install draw
/// a green dot while every push 401'd.
///
/// This carries the *second*, credential-bearing question so the two can be
/// rendered as the different things they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SyncAuthHealth {
    /// No credential is stored — the device was never linked.
    Unauthenticated,
    /// A credential is stored and the server accepted it.
    Authorized,
    /// A credential is stored and the server rejected it (401/403), so the
    /// device is linked but its link is dead.
    Rejected,
    /// The credential check could not be completed (transport error, or the
    /// `sync-http` feature is off). Distinct from `Rejected`: nothing was
    /// refused, so nothing should be reported as refused.
    Unknown,
}

/// Result of requesting a new API token from the cloud server.
#[derive(Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TokenResult {
    /// Whether the token was successfully obtained.
    pub ok: bool,
    /// The JWT token string (only present on success).
    pub token: Option<String>,
    /// Human-readable status or error message.
    pub status: String,
    /// Token expiry in ISO-8601 format, if the server returned one.
    pub expires_at: Option<String>,
}
impl std::fmt::Debug for TokenResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenResult")
            .field("ok", &self.ok)
            .field("token", &"<redacted>")
            .field("status", &self.status)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Result of reading the caller's own sync plan (ADR sync-plan-gating).
///
/// The plan string is `free` | `pro`, or `None` when the read failed or the
/// server is unreachable — the UI falls back to showing nothing rather than
/// guessing.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TenantPlanResult {
    /// Whether the server responded successfully.
    pub ok: bool,
    /// Effective plan (`free` | `pro`), when the read succeeded.
    pub plan: Option<String>,
    /// Human-readable status or error message.
    pub status: String,
}

/// Result of registering a sync terminal (ADR sync-auth-hardening P3).
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalRegistrationResult {
    /// Whether registration succeeded.
    pub ok: bool,
    /// Terminal identifier (present on success).
    pub terminal_id: Option<String>,
    /// Plaintext device secret (present on success — shown once).
    pub device_secret: Option<String>,
    /// Human-readable status or error message.
    pub status: String,
}
impl std::fmt::Debug for TerminalRegistrationResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalRegistrationResult")
            .field("ok", &self.ok)
            .field("terminal_id", &self.terminal_id)
            .field("device_secret", &"<redacted>")
            .field("status", &self.status)
            .finish()
    }
}

/// One recipient row of a memo the desktop pushes to the cloud.
#[derive(Debug, Clone, Serialize)]
pub struct MemoRecipientPush {
    /// Recipient row id (desktop-minted).
    pub id: String,
    /// The terminal this row addresses.
    pub terminal_id: String,
    /// Delivery state (`pending`/`delivered`/`acknowledged`).
    pub delivery_status: String,
    /// Delivery instant, if delivered.
    pub delivered_at: Option<String>,
    /// Acknowledgement instant, if acknowledged.
    pub acknowledged_at: Option<String>,
    /// Who acknowledged.
    pub acknowledged_by: Option<String>,
}

/// One memo of the tenant's complete pushed state.
#[derive(Debug, Clone, Serialize)]
pub struct MemoPushRow {
    /// Memo id (desktop-minted, the cloud's primary key).
    pub id: String,
    /// Author's user id.
    pub author_user_id: String,
    /// Author's role snapshot at publish time.
    pub author_role: String,
    /// Title.
    pub title: String,
    /// Body.
    pub body: String,
    /// Lifecycle status.
    pub status: String,
    /// Display duration.
    pub duration: String,
    /// Current revision.
    pub revision: i64,
    /// Publish instant, if published.
    pub published_at: Option<String>,
    /// Expiry instant, if published.
    pub expires_at: Option<String>,
    /// Early-stop instant, if stopped.
    pub stopped_at: Option<String>,
    /// Who stopped it.
    pub stopped_by: Option<String>,
    /// Archival instant — the retention-deletion clock.
    pub archived_at: Option<String>,
    /// Creation timestamp.
    pub created_at: String,
    /// Last-update timestamp.
    pub updated_at: String,
    /// Targeted location ids; empty ⇒ Organization Memo.
    pub location_ids: Vec<String>,
    /// The published fan-out: one recipient per target terminal.
    pub recipients: Vec<MemoRecipientPush>,
}

/// Server acknowledgement for a memo push.
#[derive(Debug, Deserialize)]
pub struct MemoSyncAck {
    /// How many memos the server upserted.
    pub upserted: i64,
    /// How many stale rows it deleted (reconciliation).
    pub deleted: i64,
}

/// Server result of a terminal memo acknowledgement.
#[derive(Debug, Clone, Deserialize)]
pub struct MemoAckCloud {
    /// The memo that was acknowledged.
    pub memo_id: String,
    /// The terminal whose recipient row moved (server reads it from the
    /// token claim).
    pub terminal_id: String,
    /// Always `acknowledged` after the call.
    pub delivery_status: String,
    /// When the acknowledgement landed.
    pub acknowledged_at: String,
    /// True when THIS call moved the row; false on an idempotent re-ack.
    pub changed: bool,
}

/// One active memo served by the cloud (`GET /api/v1/memos/active`).
///
/// Wire-mirrors `kasirmu_api::pg::ActiveMemoPg` (snake_case field names —
/// that struct carries no serde rename), so the tablet can map it into
/// its display DTO without a serde rename on either side.
#[derive(Debug, Clone, Deserialize)]
pub struct ActiveMemoCloud {
    /// Memo id.
    pub id: String,
    /// Targeted location ids; empty ⇒ Organization Memo.
    pub location_ids: Vec<String>,
    /// Author's user id.
    pub author_user_id: String,
    /// Author's role snapshot.
    pub author_role: String,
    /// Title.
    pub title: String,
    /// Body.
    pub body: String,
    /// Display duration.
    pub duration: String,
    /// Current revision.
    pub revision: i64,
    /// Publish instant, if published.
    pub published_at: Option<String>,
    /// Expiry instant, if published.
    pub expires_at: Option<String>,
    /// Creation timestamp.
    pub created_at: String,
    /// This terminal's delivery state.
    pub delivery_status: String,
}

/// Server-issued poll cadence (base + KDS interval in seconds).
#[derive(Debug, Clone, Deserialize)]
pub struct MemoCadenceCloud {
    /// Base notification interval in seconds.
    pub base_interval_secs: i64,
    /// KDS interval in seconds (2 × base).
    pub kds_interval_secs: i64,
}

/// Response envelope for `GET /api/v1/memos/active`.
#[derive(Debug, Clone, Deserialize)]
pub struct ActiveMemosCloudResponse {
    /// The memos this terminal should display.
    pub memos: Vec<ActiveMemoCloud>,
    /// Server-issued poll cadence.
    pub cadence: MemoCadenceCloud,
}

/// The result for a push batch that could not be DELIVERED.
///
/// A transport failure is not a verdict on any item in the batch: the server
/// never saw them. Every push entry point must therefore report the error and
/// leave the queue untouched, so the next retry cycle re-lists the same items.
///
/// This exists as one shared function because the three shells (`kasirmu-core`,
/// `kasirmu-bridge`, `apps/mobile-tauri`) each had their own copy of the arm,
/// and all three had the destructive one — `mark_all_failed`.
///
/// **Why `mark_all_failed` is the wrong answer here.** It writes
/// `status = 'failed'`, and nothing in this repo ever writes `status = 'pending'`
/// again (no such `UPDATE` exists), while `list_pending_offline` selects
/// `status = 'pending'` only. A `failed` push item is therefore TERMINAL: the
/// queued sale never reaches the cloud again, silently and permanently. That is
/// the correct outcome for an item the server *examined and rejected*
/// (`kasirmu_core::sync_client::apply_sync_outcomes`, `PushOutcome::Rejected`)
/// and the wrong one for a dropped connection, a 502 from a restarting
/// container, or a build with
/// `sync-http` compiled out.
///
/// The SQLite daemon already behaves this way (`daemon_tick.rs`: `Err(e) =>
/// { pushed = 0; ... }`, and its post-auth-refresh retry returns
/// `(0, Some(err))`), so this aligns the immediate path with the daemon.
/// `mark_all_failed` is kept for callers that genuinely hold a per-item verdict.
pub fn undelivered_batch(error: &SyncHttpError) -> SyncAttemptResult {
    // The plan gate is a distinct, non-error state the UI renders as an upgrade
    // prompt rather than a fault; it keeps its own flag and wording.
    if matches!(error, SyncHttpError::PlanRequired) {
        return SyncAttemptResult {
            synced: 0,
            failed: 0,
            error: Some("cloud sync requires a paid plan".into()),
            plan_required: true,
        };
    }
    SyncAttemptResult {
        synced: 0,
        failed: 0,
        error: Some(error.to_string()),
        plan_required: false,
    }
}

/// The ONE expression of "this build has no HTTP", for every disabled stub.
///
/// # Why this exists (C53)
///
/// C51 extracted the push path's disabled decision and, in doing so, left the
/// rule expressed in six places: `ack_memo_on_server`,
/// `fetch_active_memos_from_server`, `qris_charge_on_server`,
/// `qris_status_from_server`, `push_outcomes_without_http` and
/// `sync_pull::fetch_snapshot_from_server` each carried their own copy of the
/// same literal. A change to the wording, the error type, or the advice given
/// to an operator therefore had to be made six times, and the sixth would be
/// missed -- which is the copy-drift trap C51's own delegation pin exists to
/// close, one layer up from where it was applied.
///
/// Note the message is a CONTRACT, not cosmetic: `sync_client_tests.rs` and
/// the mobile/bridge error paths assert on it, so unifying the production
/// sites is what lets those assertions keep meaning something.
///
/// Compiled when the feature is off (where the stubs need it) or under
/// `test`, matching `push_outcomes_without_http`'s own gating: a
/// default build carries no dead code, and a default `cargo test` can still
/// reach the disabled decision, because `--no-default-features` does not
/// compile this crate at all.
pub fn sync_http_disabled_error() -> SyncHttpError {
    SyncHttpError::Client("sync-http feature is disabled".into())
}

/// Whether the device should derive its sync URL from the attested origin.
///
/// The rule is the one the existing bootstrap already encoded, restated for a
/// release build: **only when nothing is configured**. A missing row or an
/// empty value is unconfigured; any real operator value wins forever, so
/// derivation can never overwrite a deliberate setting.
///
/// Deliberately does NOT consider the enabled flag or a retained API key. A
/// leftover key with no URL is still unconfigured (it is the state a wiped
/// settings row leaves behind), and the enabled flag is what derivation is
/// careful *not* to set.
pub fn should_derive_sync_url(configured_url: Option<&str>) -> bool {
    match configured_url {
        None => true,
        Some(url) => url.trim().is_empty(),
    }
}

/// Serialise `value` with object keys sorted at every depth, so two
/// serialisations of the same JSON value produce the same bytes.
/// Written by hand rather than trusting `serde_json::Map` ordering,
/// which flips with the `preserve_order` feature another crate in
/// the workspace may unify in.
///
/// The ONE canonical spelling every sync surface shares: the core
/// enqueue door stores payloads in this form, and platform-sync's
/// dedup/effect identities hash this form, so a payload respelled by
/// a relay still names the same effect. Moved here from kasirmu-core's
/// `db/offline/enqueue.rs` on 2027-01-01 (core-ceiling extraction),
/// retiring platform-sync's duplicate copy in the same slice; the
/// bytes produced are unchanged.
pub fn write_canonical_json(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_canonical_number(n, out),
        Value::String(s) => {
            out.push_str(&serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string()));
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string()));
                out.push(':');
                write_canonical_json(&map[*key], out);
            }
            out.push('}');
        }
    }
}

/// One canonical spelling per numeric VALUE: integers verbatim
/// (existing stored payloads stay byte-identical), integral floats folded to the integer they equal
/// (`50.0`, `1e2`, `-0.0` -> `50`, `100`, `0`), non-integral floats in
/// serde_json shortest round-trip form. Without the fold a respelled
/// payload stored different bytes, the dedup probe missed, and the
/// same effect queued (and pushed) twice. The fold is exactness-
/// checked both ways, so a large integer and the nearest float stay
/// distinct identities.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]
fn write_canonical_number(number: &serde_json::Number, out: &mut String) {
    if let Some(int) = number.as_i64() {
        out.push_str(&int.to_string());
        return;
    }
    if let Some(uint) = number.as_u64() {
        out.push_str(&uint.to_string());
        return;
    }
    let Some(float) = number.as_f64() else {
        out.push_str(&number.to_string());
        return;
    };
    if float == 0.0 {
        out.push('0');
        return;
    }
    if float.fract() == 0.0 {
        if (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&float) {
            let int = float as i64;
            if int as f64 == float {
                out.push_str(&int.to_string());
                return;
            }
        }
        if (0.0..18_446_744_073_709_551_616.0).contains(&float) {
            let uint = float as u64;
            if uint as f64 == float {
                out.push_str(&uint.to_string());
                return;
            }
        }
    }
    out.push_str(&number.to_string());
}

#[cfg(test)]
#[path = "sync_wire_tests.rs"]
mod sync_wire_tests;
