//! Sync wire types and HTTP error classification (ADR sync-auth-hardening P1/P4).
//!
//! Split out of `sync_client.rs` on 2026-09-28. `PushOutcome` is the SINGLE
//! definition of the per-item push result: `platform_sync::transport` re-exports
//! it, so both `kasirmu_core::sync_client::PushOutcome` and
//! `platform_sync::transport::PushOutcome` resolve here.
//!
//! Invariant: a 401 is SPLIT (`AuthExpired` vs `AuthInvalid`) so a caller can
//! refresh-and-retry exactly once on an expired token, while a genuinely invalid
//! key stays a configuration problem that no refresh may mask. A duplicate-id
//! reason is NOT a rejection: ids are client-generated once at enqueue, so the
//! server already holding one means this item was pushed before.

use serde::{Deserialize, Serialize};

use super::SyncAuthHealth;
use crate::offline::OfflineQueueItem;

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

/// Server response envelope for push.
#[derive(Debug, Deserialize)]
pub(crate) struct PushResponse {
    pub(crate) results: Vec<PushOutcome>,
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
/// [`apply_sync_outcomes`](super::apply_sync_outcomes) and the daemon's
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

    /// The server said the token is invalid or missing (HTTP 401 +
    /// `invalid_token` / `missing_token`). A configuration problem — do NOT
    /// refresh; surface the error.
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

/// Marker appended when an error body is truncated at the cap, so a
/// reader of the diagnostic knows the server sent more.
const TRUNCATED_MARKER: &str = "\n[truncated: error body exceeded cap]";

/// Read a response body as bytes, refusing past `max_bytes`.
///
/// Streaming: chunks are appended only while the running total stays
/// within the cap, and the first chunk that crosses it ends the read
/// (the response is dropped, closing the body) without appending it.
/// `what` names the endpoint in the refusal. The reserve is bounded
/// by the cap and by 1 MiB so a 64 MiB cap never pre-allocates 64 MiB
/// for a small body, and a lying Content-Length cannot inflate it.
pub async fn read_sync_response_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
    what: &str,
) -> Result<Vec<u8>, SyncHttpError> {
    let reserve = resp
        .content_length()
        .and_then(|len| usize::try_from(len).ok())
        .unwrap_or(0)
        .min(max_bytes)
        .min(1024 * 1024);
    let mut body = Vec::with_capacity(reserve);
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if body.len() + chunk.len() > max_bytes {
                    return Err(SyncHttpError::Parse(format!(
                        "{what} response exceeds {max_bytes} byte cap"
                    )));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(body),
            Err(e) => return Err(SyncHttpError::Network(e.to_string())),
        }
    }
}

/// Read a response body as JSON through [`read_sync_response_bytes`]:
/// a body past `max_bytes` is refused before any parse is attempted,
/// so a partial/oversized document can never be half-applied.
pub async fn read_sync_response_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
    what: &str,
) -> Result<T, SyncHttpError> {
    let body = read_sync_response_bytes(resp, max_bytes, what).await?;
    serde_json::from_slice(&body).map_err(|e| SyncHttpError::Parse(e.to_string()))
}

/// Take at most `max_bytes` of an error body as text, for classification
/// and diagnostics. Unlike a success body, an error body is truncated
/// rather than refused: the structured error code sits at the start of
/// every producer's body, so the capped prefix still classifies
/// 401/403/426 correctly while memory stays bounded, and reading stops
/// at the cap instead of draining a bomb to EOF. A mid-body read
/// failure returns what arrived — classification on a prefix beats the
/// empty string the old `text().unwrap_or_default()` produced.
pub async fn take_sync_error_text(mut resp: reqwest::Response, max_bytes: usize) -> String {
    let mut body: Vec<u8> = Vec::new();
    let mut truncated = false;
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let room = max_bytes.saturating_sub(body.len());
                if chunk.len() > room {
                    body.extend_from_slice(&chunk[..room]);
                    truncated = true;
                    break;
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    let mut text = String::from_utf8_lossy(&body).into_owned();
    if truncated {
        text.push_str(TRUNCATED_MARKER);
    }
    text
}

/// Blocking twin of [`read_sync_response_bytes`] for the legacy
/// `reqwest::blocking` push path: same cap, same refusal. The
/// blocking response is a `Read`, so `take(cap + 1)` is the streaming
/// bound — at most one byte past the cap is ever buffered, and that
/// byte is the proof of overflow.
pub fn read_sync_response_bytes_blocking(
    resp: reqwest::blocking::Response,
    max_bytes: usize,
    what: &str,
) -> Result<Vec<u8>, SyncHttpError> {
    use std::io::Read;
    let mut body = Vec::new();
    resp.take(max_bytes as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|e| SyncHttpError::Network(e.to_string()))?;
    if body.len() > max_bytes {
        return Err(SyncHttpError::Parse(format!(
            "{what} response exceeds {max_bytes} byte cap"
        )));
    }
    Ok(body)
}

/// Blocking twin of [`take_sync_error_text`].
pub fn take_sync_error_text_blocking(
    resp: reqwest::blocking::Response,
    max_bytes: usize,
) -> String {
    use std::io::Read;
    let mut body = Vec::new();
    // cap+1 so truncation is detected, then the marker replaces the
    // overflow byte in the diagnostic.
    let _ = resp.take(max_bytes as u64 + 1).read_to_end(&mut body);
    let truncated = body.len() > max_bytes;
    body.truncate(max_bytes);
    let mut text = String::from_utf8_lossy(&body).into_owned();
    if truncated {
        text.push_str(TRUNCATED_MARKER);
    }
    text
}

/// Classify a 401 response body (ADR sync-auth-hardening P4).
///
/// Servers with structured errors say `token_expired` / `invalid_token` /
/// `missing_token`. A bare 401 (older server) is treated as stale auth so
/// the refresh-and-retry behaviour from P1 keeps working.
fn classify_401(body: &str) -> SyncHttpError {
    if body.contains("token_expired") {
        SyncHttpError::AuthExpired
    } else if body.contains("invalid_token") || body.contains("missing_token") {
        SyncHttpError::AuthInvalid
    } else {
        SyncHttpError::AuthExpired
    }
}

/// Consume a non-2xx response into its classified transport error.
///
/// Reads the body once, capped at [`SYNC_ERROR_BODY_MAX_BYTES`] (a
/// hostile error body must not buffer unboundedly), and delegates to
/// [`classify_http_status`]. Five call sites spelled the same four lines by hand.
pub(crate) async fn ensure_http_success(
    resp: reqwest::Response,
) -> Result<reqwest::Response, SyncHttpError> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status();
    let body = take_sync_error_text(resp, SYNC_ERROR_BODY_MAX_BYTES).await;
    Err(classify_http_status(status.as_u16(), &body))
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
pub(crate) fn classify_http_status(status: u16, body: &str) -> SyncHttpError {
    if status == reqwest::StatusCode::UNAUTHORIZED.as_u16() {
        classify_401(body)
    } else if status == reqwest::StatusCode::FORBIDDEN.as_u16() && body.contains("plan_required") {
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
#[cfg(feature = "sync-http")]
pub(crate) fn format_expiry(iso: &str) -> String {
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
