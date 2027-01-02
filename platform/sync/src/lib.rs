//! kasir.mu Sync Engine
/*
findings: verified exemplary — SYNC-01 durable pull anchor with MONOTONIC advancement, replay-safe apply_remote_atomic with idempotency receipts, SYNC-02 shared conflict resolver (ADR-21: sale status DAG, version LWW, CRDT merge), SYNC-06 pin_hash never travels, RUST-04 snapshot pre-validation, per-batch independent commits. TLS verified: rustls + native roots + SslMode::Require (fail-closed, no certificate bypass). 0 unsafe blocks. 1 production expect (transport.rs new() — documented RUST-05 invariant wrapper). COR-33 already resolved: lib.rs is 648 lines with sibling lib_tests.rs (the 25-07-26 "production-after-tests" note was stale).
next: none | perf: 64KB priority-sorted batches
*/
//!
//! Offline-first sync with eventual consistency. Provides:
//!
//! - **Queue** — local change log backed by the `offline_queue` SQLite table
//! - **Transport** — async HTTP client for communicating with a remote sync server
//! - **Replication** — push pending changes / pull remote updates orchestration
//! - **Conflict** — last-write-wins (LWW) conflict resolution
//!
//! # Usage
//! ```ignore
//! # use platform_sync::{SyncEngine, SyncConfig};
//! # use kasirmu_core::db::Store;
//! # use kasirmu_core::migrations;
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! # let conn = migrations::fresh_db();
//! # let store = Store::new(&conn);
//! let config = SyncConfig {
//!     server_url: "http://localhost:3099".into(),
//!     api_key: None,
//! };
//! let engine = SyncEngine::new(config);
//! let result = engine.run_sync_cycle(&store).await?;
//! # Ok(())
//! # }
//! ```

#![deny(unsafe_code)]
#![allow(clippy::items_after_test_module)]
// `rustdoc::private_intra_doc_links` is allowed crate-wide here, and ONLY
// that lint. Several public items in this crate document their behaviour by
// naming the private helper that enforces it — which is more useful to a
// reader than a prose restatement, and is the reason rustdoc has a lint for
// it rather than an error. `rustdoc::broken_intra_doc_links` is deliberately
// NOT allowed, so a link to an item that does not exist still fails the
// build. Precedent: `kasirmu-crypto/src/lib.rs`, `platform/core/src/lib.rs`.
#![allow(rustdoc::private_intra_doc_links)]

pub mod conflict;
pub mod crdt;
pub mod daemon;
pub mod image_push;
#[cfg(feature = "pg")]
pub mod pg_daemon;
#[cfg(feature = "pg")]
pub mod pg_transport;
pub mod queue;
pub mod replication;
pub mod transport;

#[cfg(test)]
pub(crate) mod test_helpers;

use kasirmu_core::db::Store;
use kasirmu_core::sync_client::SyncConfig;

use crate::queue::SyncQueue;
use crate::replication::ReplicationResult;
use crate::transport::SyncTransport;

/// Convenience result type for sync operations.
pub type SyncResult<T> = Result<T, SyncError>;

/// Common sync error type.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    /// Network or HTTP error communicating with the sync server.
    #[error("transport error: {0}")]
    Transport(String),

    /// Local queue operation failed (read/write/mark).
    #[error("queue error: {0}")]
    Queue(String),

    /// Replication logic error (push/pull cycle).
    #[error("replication error: {0}")]
    Replication(String),

    /// Conflict resolution failed.
    #[error("conflict error: {0}")]
    Conflict(String),

    /// Invalid or missing sync configuration.
    #[error("configuration error: {0}")]
    Config(String),

    /// The client's sync anchor (`since` timestamp) is older than the
    /// oldest retained row on the server. Data in that gap has been
    /// pruned (P-1 retention). Sync clients should recover through the
    /// snapshot endpoint when available, then resume from that boundary.
    #[error("anchor expired: data older than {}", oldest_available.as_deref().unwrap_or("unknown"))]
    AnchorExpired {
        /// ISO-8601 timestamp of the oldest retained row on the server.
        oldest_available: Option<String>,
    },

    /// The sync server has been permanently migrated to a new URL
    /// (ADR #11). The client should update its local `sync_server_url`
    /// setting and reconnect on the next cycle.
    #[error("server migrated to {new_url}")]
    ServerMigrated {
        /// The new server URL to connect to.
        new_url: String,
    },

    /// The server rejected our authentication because the token expired
    /// (HTTP 401 + `token_expired`, or a bare 401 from an older server).
    /// Callers refresh the API key and retry exactly once
    /// (ADR sync-auth-hardening P1/P4).
    #[error("sync server rejected authentication: token expired (HTTP 401)")]
    AuthExpired,

    /// The server rejected our authentication because the token is invalid
    /// or missing (HTTP 401 + `invalid_token` / `missing_token`) — a local
    /// configuration problem. Do NOT refresh; surface the error
    /// (ADR sync-auth-hardening P4).
    #[error("sync server rejected authentication: invalid token (HTTP 401)")]
    AuthInvalid,

    /// The tenant is on the `free` plan and cloud sync is gated
    /// (HTTP 403 + `plan_required`, ADR sync-plan-gating). Terminal: do
    /// NOT refresh, retry, or quarantine — surface the upgrade prompt.
    #[error("cloud sync requires a paid plan (HTTP 403 plan_required)")]
    PlanRequired,

    /// The server's G3.5 min-version floor refused this build
    /// (HTTP 426 + `upgrade_required`). Sync is paused until the app
    /// is updated; local selling is unaffected and queued items stay
    /// pending. Terminal per tick: no refresh, no retry loop.
    #[error("sync paused: app upgrade required (HTTP 426, server requires >= {})", min_app_version.as_deref().unwrap_or("a newer version"))]
    UpgradeRequired {
        /// Server-stated minimum app version, when it sent one.
        min_app_version: Option<String>,
    },

    /// Database error from the underlying kasirmu-core store.
    #[error("database error: {0}")]
    Database(#[from] kasirmu_core::error::CoreError),
}

impl From<reqwest::Error> for SyncError {
    fn from(e: reqwest::Error) -> Self {
        SyncError::Transport(e.to_string())
    }
}

/// The top-level sync engine that orchestrates queue, transport, replication,
/// and conflict resolution for a single sync cycle.
pub struct SyncEngine {
    /// Sync configuration (server URL, API key).
    pub config: SyncConfig,
    /// HTTP transport for communicating with the remote sync server.
    pub transport: SyncTransport,
}

/// Maximum bytes per batch (64 KB). P-1 retention spec §Batching.
pub const MAX_BATCH_BYTES: usize = 64 * 1024;

/// Per-item constant in the batch size estimate: the JSON envelope a queue
/// item carries AROUND its string fields — the field names, punctuation,
/// the status/priority spellings, the two numbers (`retry_count`, `v`) and
/// the `null`s. Every string field is charged separately at its escaped
/// size (see [`estimate_item_bytes`]), so nothing in this constant has to
/// guess how long a stored `last_error` or a peer-minted id can be.
///
/// 1024 is not a guess. The fixed skeleton — thirteen field names with
/// their quotes and colons, commas and braces, an enum spelling each for
/// status and priority, at most 20 digits of `retry_count` and 10 of `v`,
/// and up to four `null`s — is under 300 bytes however the item is
/// populated, so this leaves a 3x margin over the part that cannot grow.
/// See [`estimate_item_bytes`] for the bound this constant is part of.
const BATCH_ITEM_ENVELOPE_BYTES: usize = 1024;

/// The most one payload byte can become in JSON output: a control character
/// other than `"` or `\\` is escaped as `\u00XX`, six bytes for one.
///
/// Not 2. A quote or a backslash becomes two bytes, but `serde_json` writes
/// every other character below 0x20 as a six-byte unicode escape, so the
/// worst case for a payload of control characters is 6x — 4480 of them
/// serialise to 24329 bytes, 5.4x their length. A 2x bound under-counts that
/// payload; this constant is what makes [`estimate_item_bytes`] safe.
const JSON_MAX_ESCAPE_EXPANSION: usize = 6;

/// Extra payload bytes budgeted per item for vector stamping.
///
/// `SyncTransport::push_items` does not send the queue item as-is when the
/// transport has a stamp: it rewrites `payload` with `_terminal` and
/// `_vector` added ([`crate::crdt::stamp_payload`]), which grows the JSON by a
/// measured 65 bytes for a 16-character terminal id and 97 for the widest
/// (32-character) form.
///
/// DELIBERATELY NOT SPENT HERE. Charging this to every batch would shrink
/// every batch for a transport that is not necessarily stamped. The bound is
/// maintained by the CALLER instead — see the transport-margin rule on
/// [`build_batches`] and [`transport_margin_per_item`]. The constant is
/// referenced from a `debug_assert!` in [`estimate_item_bytes`] so it stays
/// live and stays tied to the estimate it describes.
const STAMP_GROWTH_BYTES: usize = 128;

/// Conservative upper bound on the serialised JSON size of one
/// [`kasirmu_core::offline::OfflineQueueItem`].
///
/// # Why not the exact length (O-M34)
///
/// This used to be `serde_json::to_vec(item).map(|v| v.len())`, i.e. a full
/// serialisation of every item on every sync cycle purely to measure it. The
/// estimate below is a byte scan with no allocation and no serialisation.
///
/// # The bound, and why each term is safe
///
/// ```text
/// estimate = payload.len() * 6
///          + sum of the exact escaped size of every other string field
///          + 1024
/// ```
///
/// The 6 is [`JSON_MAX_ESCAPE_EXPANSION`]: the most one payload byte can
/// become in JSON output, not merely "2 for a quote". `serde_json` writes a
/// payload byte as itself, as a two-byte `"`-style escape, or — for every
/// other control character — as a SIX-byte `\u00XX` escape. Sizing on 2 is
/// the trap: 4096 quotes serialise to 8441 bytes (within 2x) but 4480
/// control characters serialise to 24329, which is 5.4x their length and
/// would slip past any cheaper bound. Non-ASCII does NOT expand (UTF-8
/// sequences pass through, as do `\uXXXX` escapes the producer already
/// wrote), so 6x is very pessimistic for ordinary text — deliberately,
/// because the constant is worth more than the bytes and because a
/// per-character rule would have to agree with `serde_json` escaping for
/// every input. Proven per shape by
/// `build_batches_estimate_never_under_estimates_the_wire`.
///
/// * `payload.len() * 6` — the payload at its worst case per byte, expanded
///   as described above. This is the term that cannot be shaved: 2x is
///   enough for quotes (4096 -> 8441 bytes) and NOT enough for control
///   characters (4480 -> 24329 bytes).
/// * Every other string field (`id`, `action`, `last_error`, `tenant_id`,
///   `created_at`, `synced_at`, `origin_terminal_id`, `sale_id`) at its
///   exact escaped size. These fields are unbounded — a rejection reason
///   stored in `last_error`, a peer-minted tenant/terminal/sale id, an
///   action carrying characters JSON must escape — so no constant can
///   cover them: charging only `action.len()` and letting the envelope
///   absorb the rest under-counted a long `last_error` outright
///   (measured 2026-12-31: estimate 1024 against 4746 serialised bytes),
///   and the batch that was supposed to fit the body limit did not.
///   The exact scan is cheap for these fields because they are short in
///   the common case, and it is exact for every input, not sampled.
/// * [`BATCH_ITEM_ENVELOPE_BYTES`] — the fixed skeleton that remains:
///   field names, punctuation, enum spellings, numbers and `null`s,
///   none of which grows with the item.
///
/// # The cost, stated plainly
///
/// Payload-heavy batches carry about HALF the payload they did when this
/// charged the exact serialised length: a 64 KB request of large items now
/// holds roughly 32 KB of payload. That is the price of a bound an
/// escaping-heavy payload cannot beat. Where the old exact measurement split a
/// batch, this splits it EARLIER — extra requests, never an oversized one.
///
/// # The wire is not this estimate
///
/// A stamped push regrows `payload` (see [`STAMP_GROWTH_BYTES`]) and the
/// request body is the batch's bare JSON array, whose own bytes this does not
/// charge. Both are supplied by the transport-margin rule on
/// [`build_batches`], not by inflating every item.
#[must_use]
pub fn estimate_item_bytes(item: &kasirmu_core::offline::OfflineQueueItem) -> usize {
    // The stamp budget must stay a live constant of this module: a caller's
    // margin has to be at least this, or a stamped push exceeds the budget by
    // the stamp's own growth. `4 * TERMINAL_FIELD.len()` is the field name
    // counted twice (key and escaping slack) in this file's two fields.
    debug_assert!(
        STAMP_GROWTH_BYTES
            >= 4 * crate::crdt::TERMINAL_FIELD.len() + 4 * crate::crdt::VECTOR_FIELD.len(),
        "the stamp-growth budget must cover the field names it describes"
    );

    // 6x the payload is the worst case per output byte, not per input byte.
    // A JSON string has-escapes only '"' and '\' to two bytes; every OTHER
    // control character (NUL..0x1f) becomes a SIX-byte `\u00XX` escape. So a
    // payload of 4480 control characters serialises to 24329 bytes — 5.4x —
    // and a 2x bound under-counts it. Non-ASCII does not expand at all, so
    // this is very pessimistic for ordinary text; that is the price of a
    // bound no payload can beat.
    let payload = item.payload.len();
    let other_strings = [
        Some(item.id.as_str()),
        Some(item.action.as_str()),
        item.last_error.as_deref(),
        Some(item.tenant_id.as_str()),
        Some(item.created_at.as_str()),
        item.synced_at.as_deref(),
        item.origin_terminal_id.as_deref(),
        item.sale_id.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(json_string_bytes)
    .sum::<usize>();
    payload * crate::JSON_MAX_ESCAPE_EXPANSION + other_strings + BATCH_ITEM_ENVELOPE_BYTES
}

/// The exact number of bytes `serde_json` writes for one JSON string
/// value, quotes included: `"` and `\` and the short escapes
/// (`\b`, `\f`, `\n`, `\r`, `\t`) cost two bytes, every other
/// control character costs the six-byte `\u00XX` form, and every
/// other byte — including each byte of a multi-byte UTF-8 sequence —
/// passes through as itself. A byte scan, no allocation; the
/// property test `estimate_never_under_counts_any_string_field`
/// checks this against the real serialiser over arbitrary field
/// contents, so a future `serde_json` escaping change that broke
/// the agreement would fail there, not on a live queue.
fn json_string_bytes(value: &str) -> usize {
    2 + value
        .bytes()
        .map(|byte| match byte {
            b'"' | b'\\' | 0x08 | 0x0c | b'\n' | b'\r' | b'\t' => 2,
            0x00..=0x1f => JSON_MAX_ESCAPE_EXPANSION,
            _ => 1,
        })
        .sum::<usize>()
}

/// Bytes of slack a caller must subtract from [`MAX_BATCH_BYTES`], per planned
/// item, before handing the remainder to [`build_batches`].
///
/// [`estimate_item_bytes`] measures the queue item as it sits in the local DB.
/// The wire body is not that: it is the batch's bare JSON array (see
/// [`TRANSPORT_MARGIN_BASE_BYTES`]), and when the transport stamps, each
/// payload regrown by `_terminal`/`_vector` ([`STAMP_GROWTH_BYTES`]: 65 bytes
/// measured for a 16-character terminal id, 97 for the widest 32; the server
/// accepts ids of at most 64 characters, so 128 holds).
///
/// `stamps` is whether the pushing transport was built with
/// [`crate::transport::SyncTransport::with_vector_stamping`].
#[must_use]
pub const fn transport_margin_per_item(stamps: bool) -> usize {
    if stamps { STAMP_GROWTH_BYTES } else { 0 }
}

/// Slack for the request body's own bytes — the array brackets and the commas
/// between items — which [`estimate_item_bytes`] does not charge, plus one byte
/// per boundary for their own escaping. See [`transport_margin_per_item`].
pub const TRANSPORT_MARGIN_BASE_BYTES: usize = 1024;

/// The transport budget to hand [`build_batches_with_margin`] for a push path.
///
/// [`MAX_BATCH_BYTES`] less only the body's fixed slack: the per-item stamp
/// growth is charged inside the chunk loop (per item actually batched), never
/// multiplied by the backlog length.
#[must_use]
pub const fn push_batch_budget() -> usize {
    MAX_BATCH_BYTES.saturating_sub(TRANSPORT_MARGIN_BASE_BYTES)
}

/// Split pending items into batches that each carry a conservative estimate of
/// at most `max_bytes` bytes of JSON. Ensures at least one item per batch (no
/// empty requests) and never drops the last partial batch.
///
/// Items are ordered by the shared rule ([`kasirmu_core::offline::order_for_push`])
/// before chunking: all Critical items transmit before any Normal item, which
/// transmit before Low items, and within a tier the arrival order is preserved.
///
/// C49: this used to sort by priority alone, which is NOT a total order. See the
/// shared function for why same-millisecond items need the id tie-break.
///
/// # `max_bytes` must already be a TRANSPORT budget (O-M34)
///
/// Each item is charged [`estimate_item_bytes`] — a conservative estimate, not
/// its exact serialised length. A stamped reqwest push passes
/// [`push_batch_budget`] (`MAX_BATCH_BYTES - TRANSPORT_MARGIN_BASE_BYTES`) and
/// [`transport_margin_per_item(true)`](transport_margin_per_item) to
/// [`build_batches_with_margin`], which adds the margin to every item it
/// batches. The estimate can only ever make batches SMALLER than the old exact
/// measurement would, never larger — the safe direction against a body limit.
///
/// # The one clone that stays
///
/// The return type is `Vec<Vec<OfflineQueueItem>>`, so each chosen item is
/// cloned into its batch; that clone is required. The pre-sort clone of the
/// whole backlog that used to precede it is gone: the order is computed as a
/// permutation of indexes over an `Option` placeholder slice (no item copied)
/// and applied while chunking.
pub fn build_batches(
    items: &[kasirmu_core::offline::OfflineQueueItem],
    max_bytes: usize,
) -> Vec<Vec<kasirmu_core::offline::OfflineQueueItem>> {
    build_batches_with_margin(items, max_bytes, 0)
}

/// [`build_batches`] with the transport's per-item growth charged PER ITEM, not
/// per planned backlog.
///
/// The stamp's payload regrowth ([`transport_margin_per_item`]) is incurred by
/// every item that actually reaches the wire, so it belongs in each item's cost
/// inside the chunk loop. Charging it against the whole backlog instead (the
/// caller used to pass `MAX_BATCH_BYTES - margin * n`) makes the budget shrink
/// as the backlog grows: at `MAX_BATCH_BYTES / STAMP_GROWTH_BYTES` ≈ 500 queued
/// items the budget reaches zero and every item becomes its own request — the
/// drain collapses exactly when a reconnect makes the queue largest.
pub fn build_batches_with_margin(
    items: &[kasirmu_core::offline::OfflineQueueItem],
    max_bytes: usize,
    per_item_margin: usize,
) -> Vec<Vec<kasirmu_core::offline::OfflineQueueItem>> {
    // O-M34: the order is a permutation of INDEXES into `items`, so the
    // backlog is never copied just to be sorted. The key is NOT re-implemented
    // here — `compare_for_push` is the ONE ordering rule (C49), and a second
    // copy would be the divergent-twin failure that rule exists to prevent.
    //
    // An earlier attempt lifted the rule onto a slice of `None` placeholders and
    // sorted that. It could not work: every slot was `None`, so every comparison
    // returned `Equal` and the permutation stayed the identity — the batches came
    // out in arrival order and the priority tests caught it. Sorting indexes
    // directly is the same saving with no such trap.
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| kasirmu_core::offline::compare_for_push(&items[a], &items[b]));
    let mut batches: Vec<Vec<kasirmu_core::offline::OfflineQueueItem>> = Vec::new();
    let mut current: Vec<kasirmu_core::offline::OfflineQueueItem> = Vec::new();
    let mut current_bytes = 0usize;

    // `arranged[pos]` is the index of the item that belongs at `pos`: the slot
    // slice started as the identity arrangement, so the permutation the lift
    // applied to it IS the transmit order over `items`.
    for index in order {
        let item = &items[index];
        // Conservative JSON size of this item alone — see `estimate_item_bytes`
        // — plus the transport growth this item will gain on the wire.
        let item_bytes = estimate_item_bytes(item) + per_item_margin;

        // If adding this item would exceed the budget and we already have
        // items in the current batch, finalise and start a new batch.
        if !current.is_empty() && current_bytes + item_bytes > max_bytes {
            batches.push(std::mem::take(&mut current));
            current_bytes = 0;
        }

        current_bytes += item_bytes;
        current.push(item.clone());
    }

    // Don't drop the last partial batch.
    if !current.is_empty() {
        batches.push(current);
    }

    batches
}

/// Apply per-item push outcomes to the local offline queue.
///
/// The third push-outcome applier in the workspace, alongside
/// `kasirmu_core::sync_client::apply_sync_outcomes` (the immediate path) and
/// `daemon::apply_push_results` (the SQLite daemon). All three MUST classify
/// outcomes identically: a rejection rule applied in two of three appliers is
/// the divergent-twin failure, not a smaller change.
///
/// # Duplicate-id replays are not rejections
///
/// A `Rejected` reason carrying the
/// [`kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX`] marker means
/// the server already holds this item id, so the mutation landed on a previous
/// push and only the local mark was lost (the canonical case: a crash between
/// the server insert and `mark_offline_synced`, then a re-push). Item ids are
/// client-generated UUIDv7 values assigned once at enqueue and never reused
/// (`OfflineQueueItem::new`), so a duplicate id can only ever be THIS item.
/// The correct local state is `synced`. Routing it to `mark_failed` would be
/// silently terminal: push-side `failed` rows have no requeue path, so the
/// item would be stranded locally while sitting durably on the server.
///
/// # Errors
///
/// Propagates the first queue-write failure. A duplicate-id replay is the ONLY
/// rejection that marks synced; every other reason still dead-letters the row.
/// Whether a pull page's `next_cursor` fails to advance past the
/// cursor we asked from — the server is not making progress.
/// Streaming that page again would re-fetch it for ever inside
/// one cycle (a hot loop pegging the till), so each paginated
/// pull path stops instead. `next` must be `Some`: a `None` ends
/// the stream and is handled by the caller's `has_more` /
/// `is_none` break.
///
/// A repeat is only the shortest stall. A cursor is a
/// `(created_at, id)` position (both producers mint
/// `"created_at|id"`, and the pull door validates that shape), so
/// a `next` naming a position at or behind `sent` is the same
/// stall in longer form: a server cycling A -> B -> A never
/// repeats the cursor it was just sent, yet the third page hands
/// back a position behind the one it was fetched from. The
/// paginated lanes catch the exact cycle with
/// [`cursor_revisited`] inside one cycle and route the
/// regressing-but-unseen shape (a fresh earlier cursor per page,
/// which no revisit ever names) through this same comparison;
/// the HTTP daemon pulls one page per tick, so this
/// stateless comparison is what surfaces the cycle across ticks
/// (and across restarts, with no persisted cursor history to
/// reset on an operator rewind — a rewound `sent` is simply the
/// earlier position the next page must advance past). Positions
/// compare by canonical stamp, so an offset spelling of an
/// earlier instant cannot sort past a later `Z` stamp. A cursor
/// that does not parse as a position is opaque here: only an
/// exact repeat of it stalls, and the pull door's own validation
/// refuses it on the next request.
pub(crate) fn cursor_stalled(sent: Option<&str>, next: Option<&str>) -> bool {
    let Some(next) = next else {
        return false;
    };
    if sent == Some(next) {
        return true;
    }
    fn position(cursor: &str) -> Option<(String, &str)> {
        let (stamp, id) = cursor.split_once('|')?;
        if id.is_empty() {
            return None;
        }
        Some((crate::queue::canonical_anchor_stamp(stamp)?, id))
    }
    match (sent.and_then(position), position(next)) {
        (Some(sent_pos), Some(next_pos)) => next_pos <= sent_pos,
        _ => false,
    }
}

/// Whether a paginated pull's `next_cursor` revisits a cursor
/// already seen in this cycle, recording it in `seen` either way.
///
/// The immediate repeat [`cursor_stalled`] catches is only the
/// shortest cycle: a server answering A -> B -> A never repeats
/// the cursor it was just sent, yet the loop re-fetches pages it
/// already applied for ever inside one cycle. A legitimate
/// cursor is a `(created_at, id)` position that only advances,
/// so revisiting one is never progress. Callers seed `seen`
/// with the durable cursor the cycle started from, which makes
/// the immediate repeat a revisit too. A `None` next cursor ends
/// the stream and is never a revisit.
pub(crate) fn cursor_revisited(
    seen: &mut std::collections::HashSet<String>,
    next: Option<&str>,
) -> bool {
    match next {
        Some(cursor) => !seen.insert(cursor.to_owned()),
        None => false,
    }
}

fn apply_push_outcomes(
    queue: &SyncQueue,
    store: &Store<'_>,
    batch: &[kasirmu_core::offline::OfflineQueueItem],
    results: &[transport::PushOutcome],
) -> Result<(), SyncError> {
    let mut synced_ids = Vec::new();
    // Per-item failures continue the batch, mirroring the daemon and
    // PG appliers: aborting on the first unwritable row left Accepted
    // siblings unmarked (their ids still only in `synced_ids`) and the
    // tail unprocessed, and replaying the batch hit the same row and
    // aborted again — the accepted items re-pushed forever. The first
    // failure is returned after the batch so the cycle still reports
    // the broken write, and the failed row stays pending for retry.
    let mut first_error: Option<SyncError> = None;
    for (item, outcome) in batch.iter().zip(results.iter()) {
        match outcome {
            transport::PushOutcome::Accepted => {
                synced_ids.push(item.id.clone());
            }
            transport::PushOutcome::Conflict(server_item) => {
                // SYNC-02: single shared conflict-application service --
                // identical ADR #21 strategy whether the conflict is
                // processed here or by the daemon.
                if let Err(e) = queue.apply_push_conflict(store, item, server_item) {
                    tracing::error!(
                        item_id = %item.id,
                        error = %e,
                        "sync engine: failed to apply conflict resolution"
                    );
                    if first_error.is_none() {
                        first_error = Some(e.into());
                    }
                }
            }
            transport::PushOutcome::Rejected { reason }
                if kasirmu_core::sync_client::is_duplicate_id_rejection(reason) =>
            {
                // Idempotent replay: the server already holds this exact item,
                // so the mutation landed. Mark synced, never failed.
                tracing::info!(
                    item_id = %item.id,
                    "sync engine: duplicate-id replay, item already on server, marking synced"
                );
                synced_ids.push(item.id.clone());
            }
            transport::PushOutcome::Rejected { reason } => {
                if let Err(e) = queue.mark_failed(store, &item.id, reason) {
                    tracing::error!(
                        item_id = %item.id,
                        error = %e,
                        "sync engine: failed to mark item failed"
                    );
                    if first_error.is_none() {
                        first_error = Some(e.into());
                    }
                }
            }
        }
    }

    if !synced_ids.is_empty()
        && let Err(e) = queue.mark_synced_batch(store, &synced_ids)
    {
        tracing::error!(
            count = synced_ids.len(),
            error = %e,
            "sync engine: failed to mark batch synced"
        );
        if first_error.is_none() {
            first_error = Some(e.into());
        }
    }

    // `zip` stops at the shorter side. Trailing items keeping their previous
    // state is CORRECT (see
    // `apply_push_outcomes_truncated_results_leave_trailing_items_pending`),
    // but it must not pass unremarked: the cycle would report success while a
    // tail of the batch was never acknowledged. Reported after the loop so the
    // items that DID get an outcome are still applied.
    if results.len() != batch.len() {
        tracing::warn!(
            outcomes = results.len(),
            items = batch.len(),
            "sync engine: outcome count mismatch — trailing items stay queued"
        );
        if first_error.is_none() {
            first_error = Some(SyncError::Transport(format!(
                "push returned {} outcome(s) for {} item(s): {} item(s) left unacknowledged",
                results.len(),
                batch.len(),
                batch.len().saturating_sub(results.len()),
            )));
        }
    }

    match first_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Whether a snapshot tax rate's scope can be honoured in this database.
///
/// `true` means the row may be written. `false` covers two refusals:
///
/// * the row is scoped to a legal entity or location this store does not have
///   — the FK would reject the write, and NULLing the scope out instead is the
///   exact failure this guard exists to prevent, because a NULL scope IS the
///   tenant-global answer and a single-location rate would start pricing every
///   location;
/// * the row is scoped to BOTH, which is ambiguous rather than narrower
///   (one-or-the-other-or-neither — the same rule
///   `kasirmu_core::db::tax::TaxRateScope` encodes in its variants).
///
/// Refusing degrades safely: with no scoped row present, the resolver falls
/// back to the tenant-global rate, which is what the branch used before the
/// pull. Mirrored in `crate::sync_pull` (kasirmu-core), the other end of this
/// contract.
fn snapshot_tax_rate_scope_is_applicable(
    tx: &rusqlite::Transaction<'_>,
    rate: &transport::SnapshotTaxRate,
) -> SyncResult<bool> {
    let exists = |sql: &str, id: &str| -> SyncResult<bool> {
        match tx.query_row(sql, rusqlite::params![id], |_| Ok(())) {
            Ok(()) => Ok(true),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
            Err(e) => Err(SyncError::Replication(format!(
                "tax rate scope lookup failed: {e}"
            ))),
        }
    };
    match (rate.legal_entity_id.as_deref(), rate.location_id.as_deref()) {
        (None, None) => Ok(true),
        (Some(_), Some(_)) => Ok(false),
        (Some(entity), None) => exists("SELECT 1 FROM legal_entities WHERE id = ?1", entity),
        (None, Some(location)) => exists("SELECT 1 FROM locations WHERE id = ?1", location),
    }
}

/// The barcode a snapshot product lands with: trimmed, blank as NULL.
///
/// Mirrors the local door's `normalise_barcode` (MSL-45): a blank value
/// must not occupy the UNIQUE barcode slot while reading back as
/// absent. A server row carrying `''` travels as `Some("")` — the
/// producers omit only NULL optionals — so without this the bulk path
/// stored a barcode no other door would accept.
fn snapshot_barcode(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// One snapshot row's stamps, bounded and canonicalized.
///
/// Snapshot stamps land verbatim in local `created_at` / `updated_at`
/// columns and are compared as text thereafter, so a garbage,
/// offset-spelled, or far-future stamp poisons every later
/// comparison on this terminal. Absent stays absent (legacy rows);
/// present must parse, sit at/after the floor, and not be beyond
/// the future skew tolerance — and `created_at` must not postdate
/// `updated_at`. Refusal is whole-snapshot, like the duplicate and
/// currency guards: a server serving one poisoned row cannot be
/// trusted for the rest of the baseline. Mirrored in core
/// `validate_snapshot`.
fn snapshot_stamps_are_bounded(
    row: &str,
    stamps: &[(&str, Option<&str>)],
) -> Result<(), SyncError> {
    foundation::timestamp::bounded_stamps(stamps)
        .map_err(|(field, fault)| SyncError::Replication(format!("snapshot {row} {field} {fault}")))
}

/// The canonical spelling to store for a validated snapshot stamp.
fn canonical_snapshot_stamp(stamp: Option<&str>) -> Option<String> {
    foundation::timestamp::canonical_optional_stamp(stamp)
}

/// Import a server snapshot into the local store (P-3 Step 5).
///
/// Upserts products (by SKU), tax rates (by ID, with their scope and validity
/// window), and users (by username) inside a single transaction. Returns the
/// total number of rows written.
pub(crate) fn import_snapshot(
    store: &Store<'_>,
    snapshot: &transport::SyncSnapshotResponse,
) -> SyncResult<usize> {
    // RUST-04: reject malformed reference data BEFORE opening the import
    // transaction. The typed DTOs already fail deserialization when required
    // fields are missing; here we reject blank values and invalid numeric
    // ranges that serde cannot catch (empty strings deserialize fine).
    if snapshot.version > transport::SNAPSHOT_SCHEMA_VERSION {
        return Err(SyncError::Replication(format!(
            "snapshot schema version {} is newer than supported version {}",
            snapshot.version,
            transport::SNAPSHOT_SCHEMA_VERSION
        )));
    }
    // Duplicate identities inside one snapshot refuse the whole
    // import. Both producers select a single tenant's rows
    // (`WHERE tenant_id = ?`, no tenant field on the wire) from tables
    // carrying UNIQUE(tenant_id, sku) / UNIQUE(tenant_id, username) /
    // PK(id), so a duplicate cannot come from an honest producer —
    // it is tenant mixing or corruption, and the upserts' last-wins
    // would silently pick one row's price/role/rate while the
    // imported count claimed both.
    let mut seen_product_skus = std::collections::HashSet::new();
    let mut seen_product_ids = std::collections::HashSet::new();
    let mut seen_barcodes = std::collections::HashSet::new();
    for p in &snapshot.products {
        // Every identity on the row — primary (id/sku) and reference
        // (category_id/store_id) — must be canonical: blank, padded, or
        // control-bearing names no stored row. A padded SKU lands verbatim
        // as a phantom product no reader exact-matches; a padded store_id
        // is neither NULL-global nor its store, invisible to every store
        // reader; references otherwise fail FK-opaque or land verbatim
        // where the per-connection pragma is off. Absent optionals are
        // legitimate. Mirrored in core `validate_snapshot`.
        if p.name.trim().is_empty() || p.currency.trim().is_empty() {
            return Err(SyncError::Replication(format!(
                "snapshot product has blank required field (sku='{}', name='{}', currency='{}')",
                p.sku, p.name, p.currency
            )));
        }
        if let Some((field, value)) = foundation::first_noncanonical_reference(&[
            ("id", Some(&p.id)),
            ("sku", Some(&p.sku)),
            ("category_id", p.category_id.as_deref()),
            ("store_id", p.store_id.as_deref()),
        ]) {
            return Err(SyncError::Replication(format!(
                "snapshot product has noncanonical {field} '{value}'"
            )));
        }
        // The same ceilings the local door and the queue arm enforce
        // (create_product_with_attributes): the bulk path must not
        // smuggle in rows no other door would accept.
        if p.sku.chars().count() > 50 || p.name.chars().count() > 255 {
            return Err(SyncError::Replication(format!(
                "snapshot product '{}' has oversize sku or name ({} / {} chars, caps 50 / 255)",
                p.sku,
                p.sku.chars().count(),
                p.name.chars().count()
            )));
        }
        if p.price_minor < 0 {
            return Err(SyncError::Replication(format!(
                "snapshot product '{}' has negative price_minor {}",
                p.sku, p.price_minor
            )));
        }
        // MONEY-BOUNDS: ceiling twin of the sign guard above — the local
        // product doors refuse a price above MAX_MINOR_UNITS, so a
        // snapshot must not smuggle one in.
        if !foundation::money::minor_within_ceiling(p.price_minor) {
            return Err(SyncError::Replication(format!(
                "snapshot product '{}' has price_minor {} above the maximum of {} minor units",
                p.sku,
                p.price_minor,
                foundation::money::MAX_MINOR_UNITS
            )));
        }
        // Currency is a free TEXT column server-side, so garbage can
        // travel. Every queue arm parses it through
        // foundation::Currency (trim, three ASCII letters, canonical
        // uppercase — parse_pull_currency); this path stored the
        // payload bytes verbatim, landing codes no reader can price
        // and spelling variants exact-match SQL reads miss.
        if p.currency.trim().parse::<foundation::Currency>().is_err() {
            return Err(SyncError::Replication(format!(
                "snapshot product '{}' has invalid currency '{}'",
                p.sku, p.currency
            )));
        }
        if !seen_product_skus.insert(p.sku.as_str())
            || !seen_product_ids.insert(p.id.as_str())
            || snapshot_barcode(p.barcode.as_deref())
                .is_some_and(|barcode| !seen_barcodes.insert(barcode))
        {
            return Err(SyncError::Replication(format!(
                "snapshot product '{}' duplicates an earlier row's sku, id, or barcode",
                p.sku
            )));
        }
        snapshot_stamps_are_bounded(
            &format!("product '{}'", p.sku),
            &[
                ("created_at", p.created_at.as_deref()),
                ("updated_at", p.updated_at.as_deref()),
                ("price_updated_at", p.price_updated_at.as_deref()),
            ],
        )?;
    }
    let mut seen_tax_rate_ids = std::collections::HashSet::new();
    for r in &snapshot.tax_rates {
        if !seen_tax_rate_ids.insert(r.id.as_str()) {
            return Err(SyncError::Replication(format!(
                "snapshot tax rate '{}' duplicates an earlier row's id",
                r.id
            )));
        }
        if r.name.trim().is_empty() {
            return Err(SyncError::Replication(
                "snapshot tax rate has blank name".to_owned(),
            ));
        }
        // Id plus scope identities, canonical like the product row above:
        // a noncanonical scope exact-match-misses the applicability probe,
        // so the rate is silently SKIPPED and the global rate prices that
        // scope. Absent scope stays the legitimate tenant-global row.
        if let Some((field, value)) = foundation::first_noncanonical_reference(&[
            ("id", Some(&r.id)),
            ("legal_entity_id", r.legal_entity_id.as_deref()),
            ("location_id", r.location_id.as_deref()),
        ]) {
            return Err(SyncError::Replication(format!(
                "snapshot tax rate has noncanonical {field} '{value}'"
            )));
        }
        if r.rate_bps < 0 {
            return Err(SyncError::Replication(format!(
                "snapshot tax rate '{}' has negative rate_bps {}",
                r.id, r.rate_bps
            )));
        }
        snapshot_stamps_are_bounded(
            &format!("tax rate '{}'", r.id),
            &[
                ("created_at", r.created_at.as_deref()),
                ("updated_at", r.updated_at.as_deref()),
            ],
        )?;
    }
    let mut seen_usernames = std::collections::HashSet::new();
    let mut seen_user_ids = std::collections::HashSet::new();
    for u in &snapshot.users {
        if u.display_name.trim().is_empty() {
            return Err(SyncError::Replication(format!(
                "snapshot user '{}' has blank display_name",
                u.username
            )));
        }
        // Id/username/role_id canonical, same ruling as the rows above.
        if let Some((field, value)) = foundation::first_noncanonical_reference(&[
            ("id", Some(&u.id)),
            ("username", Some(&u.username)),
            ("role_id", Some(&u.role_id)),
        ]) {
            return Err(SyncError::Replication(format!(
                "snapshot user has noncanonical {field} '{value}'"
            )));
        }
        if !seen_usernames.insert(u.username.as_str()) || !seen_user_ids.insert(u.id.as_str()) {
            return Err(SyncError::Replication(format!(
                "snapshot user '{}' duplicates an earlier row's username or id",
                u.username
            )));
        }
        snapshot_stamps_are_bounded(
            &format!("user '{}'", u.username),
            &[
                ("created_at", u.created_at.as_deref()),
                ("updated_at", u.updated_at.as_deref()),
            ],
        )?;
    }

    let conn = store.conn();
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| SyncError::Replication(format!("snapshot import tx: {e}")))?;

    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut count = 0usize;

    // Release the barcodes of the rows this snapshot rewrites before
    // any upsert runs. A barcode reassigned between two snapshot
    // products (a swap, or a move whose donor row is also in the
    // snapshot) collided with the UNIQUE barcode index on the first
    // upsert in snapshot order, aborting the whole import -- and
    // every retry served the same order, so one legitimate
    // reassignment poisoned the baseline forever. Clearing first,
    // inside the same transaction, lets the upserts land the new
    // assignment; a later failure rolls the clear back with the
    // rest. Scoped to the tenant the upsert below targets (the
    // column default it inserts under), so another tenant's row
    // sharing the SKU keeps its barcode. A barcode held by a row
    // OUTSIDE the snapshot is not touched: that collision still
    // refuses the import rather than stealing the slot.
    {
        let mut clear = tx
            .prepare(
                "UPDATE products SET barcode = NULL
                 WHERE tenant_id = 'default' AND sku = ?1 AND barcode IS NOT NULL",
            )
            .map_err(|e| SyncError::Replication(format!("prepare barcode release: {e}")))?;
        for p in &snapshot.products {
            clear
                .execute(rusqlite::params![p.sku])
                .map_err(|e| SyncError::Replication(format!("release barcode: {e}")))?;
        }
    }

    // Upsert products by SKU.
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO products (id, sku, name, price_minor, currency,
                                       category_id, barcode, created_at, updated_at,
                                       price_updated_at, track_serial, store_id,
                                       brand, rack_location, notes, unit, is_active)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7,
                         COALESCE(?8, ?11), COALESCE(?9, ?11), COALESCE(?10, ?11), ?12, ?13,
                         ?14, ?15, ?16, ?17, ?18)
                 ON CONFLICT (tenant_id, sku) DO UPDATE SET
                     name            = excluded.name,
                     price_minor     = excluded.price_minor,
                     currency        = excluded.currency,
                     category_id     = excluded.category_id,
                     barcode         = excluded.barcode,
                     updated_at      = COALESCE(excluded.updated_at, ?11),
                     price_updated_at = COALESCE(excluded.price_updated_at, ?11),
                     track_serial    = excluded.track_serial,
                     store_id        = excluded.store_id,
                     brand           = excluded.brand,
                     rack_location   = excluded.rack_location,
                     notes           = excluded.notes,
                     unit            = excluded.unit,
                     is_active       = excluded.is_active",
            )
            .map_err(|e| SyncError::Replication(format!("prepare products: {e}")))?;

        for p in &snapshot.products {
            // Validated above; store the canonical code, never the
            // payload spelling (the queue arms' parse_pull_currency
            // ruling).
            let currency = p
                .currency
                .trim()
                .parse::<foundation::Currency>()
                .map(|c| c.to_string())
                .unwrap_or_else(|_| p.currency.clone());
            let barcode = snapshot_barcode(p.barcode.as_deref());
            stmt.execute(rusqlite::params![
                p.id,
                p.sku,
                p.name,
                p.price_minor,
                currency,
                p.category_id.as_deref(),
                barcode.as_deref(),
                canonical_snapshot_stamp(p.created_at.as_deref()).as_deref(),
                canonical_snapshot_stamp(p.updated_at.as_deref()).as_deref(),
                canonical_snapshot_stamp(p.price_updated_at.as_deref()).as_deref(),
                now,
                p.track_serial as i64,
                p.store_id.as_deref(),
                p.brand.as_deref(),
                p.rack_location.as_deref(),
                p.notes.as_deref(),
                p.unit.as_deref(),
                p.is_active as i64,
            ])
            .map_err(|e| SyncError::Replication(format!("upsert product: {e}")))?;
            count += 1;
        }
    }

    // Upsert tax rates by ID — INCLUDING their scope and validity window.
    //
    // The four columns must travel or the pull is a money bug: a rate scoped
    // to one location that lands with NULL scope reads as the TENANT-GLOBAL
    // answer at the branch, so every location starts pricing with it. Kept
    // column-for-column with kasirmu-core's own pull path (crate::sync_pull), which
    // is the other end of this contract.
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive,
                                        created_at, updated_at,
                                        legal_entity_id, location_id,
                                        effective_from, effective_to,
                                        rounding_mode)
                 VALUES (?1, ?2, ?3, ?4, ?5, COALESCE(?6, ?8), COALESCE(?7, ?8),
                         ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(id) DO UPDATE SET
                     name            = excluded.name,
                     rate_bps        = excluded.rate_bps,
                     is_default      = excluded.is_default,
                     is_inclusive    = excluded.is_inclusive,
                     updated_at      = COALESCE(excluded.updated_at, ?8),
                     legal_entity_id = excluded.legal_entity_id,
                     location_id     = excluded.location_id,
                     effective_from  = excluded.effective_from,
                     effective_to    = excluded.effective_to,
                     rounding_mode   = excluded.rounding_mode",
            )
            .map_err(|e| SyncError::Replication(format!("prepare tax_rates: {e}")))?;

        let mut skipped: Vec<String> = Vec::new();
        let mut skipped_rate: Vec<(String, i64)> = Vec::new();
        let mut skipped_rounding: Vec<(String, String)> = Vec::new();
        let mut skipped_window: Vec<(String, Option<String>, Option<String>)> = Vec::new();
        for r in &snapshot.tax_rates {
            // A scope this database cannot honour is REFUSED, never flattened:
            // writing NULL would promote a single-location rate to the
            // tenant-global answer, and the FK would reject the write anyway.
            // Skipping degrades to "no scoped row here", which is the answer
            // the branch already had.
            if !snapshot_tax_rate_scope_is_applicable(&tx, r)? {
                skipped.push(r.id.clone());
                continue;
            }
            // TAX-CEIL-01 follow-up: the APPLY path re-validates the authoring
            // ceiling instead of trusting a snapshot that bypassed the API. A
            // rate outside 0..=MAX_TAX_RATE_BPS is REFUSED (skip and warn), never
            // clamped; the local copy, if any, keeps its value.
            if !(0..=kasirmu_core::db::tax::MAX_TAX_RATE_BPS).contains(&r.rate_bps) {
                skipped_rate.push((r.id.clone(), r.rate_bps));
                continue;
            }
            // SNAPSHOT-IMPORT-ROUNDING-MODE-POISONS-PULL-01: the same ruling the
            // core mirror makes. `rounding_mode` has a schema CHECK
            // (20260929_tax_rate_rounding_mode.sql:29), so a directive outside the
            // alphabet would abort this whole transaction — the branch would keep a
            // stale catalog and the daemon would retry forever. Skipping keeps the
            // rest importing; flattening to '' is NOT an option, because that would
            // round a statutory rate with the store preference.
            if !matches!(r.rounding_mode.as_str(), "" | "half_up" | "truncate") {
                skipped_rounding.push((r.id.clone(), r.rounding_mode.clone()));
                continue;
            }
            // A malformed or inverted validity window is refused the
            // same way: the resolver reads an unparseable window as
            // "does not cover", so writing it over a good local row
            // would silently disable the rate. Skip and warn; the
            // local copy, if any, keeps its window.
            if !foundation::tax::snapshot_tax_window_is_applicable(
                r.effective_from.as_deref(),
                r.effective_to.as_deref(),
            ) {
                skipped_window.push((
                    r.id.clone(),
                    r.effective_from.clone(),
                    r.effective_to.clone(),
                ));
                continue;
            }
            stmt.execute(rusqlite::params![
                r.id,
                r.name,
                r.rate_bps,
                r.is_default as i64,
                r.is_inclusive as i64,
                canonical_snapshot_stamp(r.created_at.as_deref()).as_deref(),
                canonical_snapshot_stamp(r.updated_at.as_deref()).as_deref(),
                now,
                r.legal_entity_id.as_deref(),
                r.location_id.as_deref(),
                r.effective_from.as_deref(),
                r.effective_to.as_deref(),
                r.rounding_mode.as_str(),
            ])
            .map_err(|e| SyncError::Replication(format!("upsert tax_rate: {e}")))?;
            count += 1;
        }
        if !skipped.is_empty() {
            tracing::warn!(
                tax_rate_ids = ?skipped,
                count = skipped.len(),
                "snapshot tax rates skipped: scope target absent locally, or the row is \
                 scoped to both an entity and a location"
            );
        }
        if !skipped_rounding.is_empty() {
            tracing::warn!(
                skipped = ?skipped_rounding,
                count = skipped_rounding.len(),
                "snapshot tax rates skipped: rounding_mode outside the statutory                     alphabet ('', 'half_up', 'truncate'); the local copy, if any, keeps its value"
            );
        }
        if !skipped_window.is_empty() {
            tracing::warn!(
                skipped = ?skipped_window,
                count = skipped_window.len(),
                "snapshot tax rates skipped: validity window malformed or inverted; the local copy, if any, keeps its window"
            );
        }
        if !skipped_rate.is_empty() {
            tracing::warn!(
                skipped = ?skipped_rate,
                count = skipped_rate.len(),
                max_bps = kasirmu_core::db::tax::MAX_TAX_RATE_BPS,
                "snapshot tax rates skipped: rate_bps outside the authoring ceiling"
            );
        }
    }

    // Upsert users by username.
    //
    // SYNC-06: `pin_hash` is deliberately NEVER read from the snapshot —
    // credential verifier material must not travel over the sync channel.
    // New rows get a non-verifiable placeholder, and on conflict the
    // EXISTING local hash is preserved (the UPDATE clause omits pin_hash),
    // so an import can neither replicate credentials nor lock out an
    // operator who already has a working PIN.
    // The conflict arm likewise never reactivates a locally trashed
    // user (twin of core `sync_pull::upsert_users`): the snapshot
    // carries no `deleted_at`, so an unconditional
    // `excluded.is_active` manufactured a trashed-but-active holder.
    // A pull is not a restore door, so a trashed row stays inactive
    // while its profile fields still sync.
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id,
                                    is_active, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, COALESCE(?7, ?9), COALESCE(?8, ?9))
                 ON CONFLICT (tenant_id, username) DO UPDATE SET
                     display_name = excluded.display_name,
                     role_id      = excluded.role_id,
                     is_active    = CASE WHEN users.deleted_at IS NOT NULL
                                         THEN 0 ELSE excluded.is_active END,
                     updated_at   = COALESCE(excluded.updated_at, ?9)",
            )
            .map_err(|e| SyncError::Replication(format!("prepare users: {e}")))?;

        for u in &snapshot.users {
            stmt.execute(rusqlite::params![
                u.id,
                u.username,
                kasirmu_core::sync_client::SNAPSHOT_PIN_HASH_PLACEHOLDER,
                u.display_name,
                u.role_id,
                u.is_active as i64,
                canonical_snapshot_stamp(u.created_at.as_deref()).as_deref(),
                canonical_snapshot_stamp(u.updated_at.as_deref()).as_deref(),
                now,
            ])
            .map_err(|e| SyncError::Replication(format!("upsert user: {e}")))?;
            count += 1;
        }
    }

    tx.commit()
        .map_err(|e| SyncError::Replication(format!("snapshot import commit: {e}")))?;

    Ok(count)
}

impl SyncEngine {
    /// Create a new sync engine from the given configuration.
    pub fn new(config: SyncConfig) -> Self {
        Self {
            transport: SyncTransport::new(&config.server_url, config.api_key.as_deref()),
            config,
        }
    }

    /// Stamp outgoing pushes with this terminal's causality metadata.
    ///
    /// [`SyncEngine::new`] cannot do this itself: it takes only a
    /// [`SyncConfig`] and has no database handle, and the counter must be read
    /// from the persisted clock — see
    /// [`SyncTransport::with_vector_stamping`] for why seeding from zero is
    /// wrong. Callers that hold a store should read
    /// [`crate::crdt::CLOCK_KEY`] and the configured terminal id, then call
    /// this, and persist [`SyncTransport::last_stamped_counter`] afterwards.
    ///
    /// Without it the immediate-sync path pushes unstamped payloads, and the
    /// server skips conflict detection for them.
    pub fn with_vector_stamping(mut self, terminal_id: &str, initial_counter: u64) -> Self {
        self.transport = self
            .transport
            .with_vector_stamping(terminal_id, initial_counter);
        self
    }

    /// Highest counter stamped so far, or `None` when stamping is disabled.
    ///
    /// Persist this after a successful sync cycle; otherwise the next process
    /// restarts from the old value and the server classifies every push as
    /// stale.
    pub fn last_stamped_counter(&self) -> Option<u64> {
        self.transport.last_stamped_counter()
    }

    /// Run a full sync cycle: push pending items in batches, then pull remote updates.
    ///
    /// Items are split into ≤ 64 KB batches (P-1 batching) and sent sequentially.
    /// Each batch commits independently — a failure in batch N does not roll back
    /// the results of batches 1..N-1.
    ///
    /// A pre-sync health check verifies the server is reachable before pushing
    /// any data. If the health check fails, the cycle is skipped with an info log
    /// rather than an error — this prevents noisy error logs when the server is
    /// intentionally offline.
    ///
    /// The pull phase is replay-safe (SYNC-01 parity with the daemon): remote
    /// items are applied atomically with a durable `sync_applied_items` receipt,
    /// poison items are dead-lettered after their retry budget, and the durable
    /// [`kasirmu_core::db::offline::SyncPullState`] anchor advances only after a page
    /// applied successfully — so a server replay or lost anchor never applies a
    /// mutation twice.
    ///
    /// Returns a [`ReplicationResult`] with counts of pushed/pulled items.
    ///
    /// # Embedder API — the shipped shells use the daemon, not this
    ///
    /// This engine has NO caller in the shipped application. Both dependents of
    /// this crate reach past it: `apps/desktop-tauri` drives
    /// [`crate::daemon::SyncDaemon`] / `crate::pg_daemon::PgSyncDaemon`
    /// (the latter behind the `pg` feature), and
    /// `apps/cloud-server` consumes only the transport and CRDT types. The
    /// production push path is the daemon, which stamps every push and persists
    /// the counter through `daemon_tick::persist_stamped_counter`.
    ///
    /// An embedder that DOES call this must stamp first. Without a
    /// [`SyncTransport::with_vector_stamping`] seed the push carries no
    /// `_vector`, the server cannot order it against the terminal's other
    /// mutations, and conflict detection is silently skipped for this terminal
    /// — exactly the failure mode described on [`SyncEngine::with_vector_stamping`].
    /// Read [`crate::crdt::CLOCK_KEY`] and the configured terminal id, call
    /// [`SyncEngine::with_vector_stamping`], and persist
    /// [`SyncEngine::last_stamped_counter`] after every cycle.
    pub async fn run_sync_cycle(&self, store: &Store<'_>) -> SyncResult<ReplicationResult> {
        // Pre-sync health check — skip the full cycle if the server is unreachable.
        if !self.health_check_passes().await {
            return Ok(ReplicationResult {
                pushed: 0,
                pulled: 0,
            });
        }

        let cycle_start = std::time::Instant::now();
        let queue = SyncQueue::new();

        // Phase 1: Push pending local changes in batches.
        let pending = queue.list_pending(store)?;
        let pending_count = pending.len();
        let push = self.push_pending(store, &queue, &pending).await?;

        // Phase 2: Pull remote updates from the server.
        let pull = self.pull_remote(store, &queue).await?;
        if pull.recovered_from_anchor_expiry {
            return Ok(ReplicationResult {
                pushed: push.pushed,
                pulled: pull.pulled,
            });
        }

        let elapsed_ms = cycle_start.elapsed().as_millis() as u64;

        tracing::info!(
            pending = pending_count,
            pushed = push.pushed,
            pulled = pull.pulled,
            batches = push.batches,
            pages = pull.pages,
            bytes_sent = push.bytes_sent,
            elapsed_ms = elapsed_ms,
            "sync cycle complete"
        );

        Ok(ReplicationResult {
            pushed: push.pushed,
            pulled: pull.pulled,
        })
    }

    /// Pre-sync health check: `true` when the server answered, `false`
    /// when the cycle must be skipped. A failed check is an info log,
    /// not an error — this prevents noisy error logs when the server is
    /// intentionally offline.
    async fn health_check_passes(&self) -> bool {
        match self.transport.health_check().await {
            Ok(()) => {
                tracing::debug!(
                    url = %self.config.server_url,
                    "sync health check passed"
                );
                true
            }
            Err(e) => {
                tracing::info!(
                    url = %self.config.server_url,
                    error = %e,
                    "sync health check failed — skipping sync cycle"
                );
                false
            }
        }
    }

    /// Push pending local changes in ≤ 64 KB batches (P-1 batching),
    /// sent sequentially. Each batch commits independently — a failure
    /// in batch N does not roll back the results of batches 1..N-1.
    async fn push_pending(
        &self,
        store: &Store<'_>,
        queue: &SyncQueue,
        pending: &[kasirmu_core::offline::OfflineQueueItem],
    ) -> SyncResult<PushCycleStats> {
        if pending.is_empty() {
            return Ok(PushCycleStats::default());
        }
        // O-M34: `build_batches` charges a conservative per-item estimate, so
        // the budget it is given must leave room for what the transport adds
        // on top of it (the stamp's payload regrowth, and the body's own
        // brackets/separators). See `build_batches`.
        let budget = push_batch_budget();
        let batches = build_batches_with_margin(
            pending,
            budget,
            transport_margin_per_item(self.transport.stamps_payloads()),
        );
        let batch_count = batches.len();
        let mut total_pushed = 0usize;
        let mut total_bytes_sent = 0usize;
        for (batch_idx, batch) in batches.iter().enumerate() {
            let batch_items = batch.len();
            let batch_bytes = serde_json::to_vec(batch).map(|v| v.len()).unwrap_or(0);
            total_bytes_sent += batch_bytes;

            tracing::debug!(
                batch = batch_idx + 1,
                total_batches = batch_count,
                items = batch_items,
                bytes = batch_bytes,
                "pushing batch"
            );

            let results = self.transport.push_items(batch).await?;
            apply_push_outcomes(queue, store, batch, &results)?;
            total_pushed += results.len();
        }
        Ok(PushCycleStats {
            pushed: total_pushed,
            batches: batch_count,
            bytes_sent: total_bytes_sent,
        })
    }

    /// Pull remote updates from the server, page by page.
    ///
    /// P-3: Paginated pull — loop until next_cursor is null.
    /// SYNC-01 (parity with the daemon): the `since` anchor comes from
    /// the DURABLE `sync_pull_state` row, not from the local queue's
    /// synced timestamps. `last_synced_at` only reflects what THIS
    /// terminal pushed — pulled remote items never move it — so the old
    /// anchor re-fetched and re-applied the same remote pages on every
    /// cycle. The durable anchor advances only after a page applied
    /// successfully, so a crash mid-pull replays safely.
    async fn pull_remote(
        &self,
        store: &Store<'_>,
        queue: &SyncQueue,
    ) -> SyncResult<PullCycleStats> {
        let pull_state = store.get_sync_pull_state()?;
        let mut pull_since = pull_state.since;
        let mut total_pulled = 0usize;
        let mut cursor = pull_state.cursor;
        // Every cursor this cycle has stood on, seeded with the
        // durable resume point: a `next_cursor` naming any of them
        // again is a cycle, not progress (see `cursor_revisited`).
        let mut seen_cursors: std::collections::HashSet<String> = cursor.iter().cloned().collect();
        let mut pages = 0u32;

        loop {
            pages += 1;
            let pull_result = match self
                .transport
                .pull_updates(pull_since.as_deref(), cursor.as_deref())
                .await
            {
                Ok(result) => result,
                Err(SyncError::AnchorExpired { oldest_available }) => {
                    self.recover_from_anchor_expiry(store, oldest_available)
                        .await?;
                    return Ok(PullCycleStats {
                        pulled: total_pulled,
                        pages,
                        recovered_from_anchor_expiry: true,
                    });
                }
                Err(e) => return Err(e),
            };

            let page_count = pull_result.items.len();
            total_pulled += page_count;
            let has_more = pull_result.next_cursor.is_some();

            tracing::debug!(
                page = pages,
                items = page_count,
                has_more = has_more,
                "pulled page"
            );

            // Empty-page stall (parity with both daemons): the producer
            // only emits a cursor when a full page overflowed, so an
            // empty page carrying one is garbled and can never advance
            // the anchor. Following it persisted the garbled cursor as
            // the durable resume point (rows behind it could be skipped
            // next cycle), reported a clean cycle when the cursor then
            // repeated, and looped forever inside this cycle when the
            // server minted a fresh cursor per empty page. Surface it
            // and retain the anchor, exactly as the daemon lanes do.
            if pull_result.items.is_empty() && pull_result.next_cursor.is_some() {
                tracing::error!(
                    "sync engine: empty pull page carried a next_cursor; retaining pull anchor"
                );
                return Err(SyncError::Transport(
                    "empty pull page carried a next_cursor; refusing to report a clean cycle while the pull anchor cannot advance"
                        .to_string(),
                ));
            }

            let (page_all_applied, has_stock_movements) =
                apply_engine_pull_page(store, queue, &pull_result.items);

            // ADR #6 (parity with both daemons): a `stock.movement`
            // applier writes only the delta-ledger row, so rebuild the
            // materialized `stock_summary` cache before advancing the
            // anchor past this page. A failed rebuild retains the old
            // anchor (the advance below never runs) and surfaces as
            // the cycle error, so the next cycle re-pulls the page —
            // the idempotency ledger absorbs the replay — and retries
            // the rebuild instead of stranding a stale summary behind
            // an advanced anchor.
            if has_stock_movements {
                store.rebuild_stock_summary()?;
            }

            // SYNC-01: advance the durable anchor ONLY after the whole
            // page applied successfully (dead-lettered items count as
            // applied — they are quarantined). A retryable failure leaves
            // the old anchor and stops pagination so the next cycle
            // re-pulls from the same point; the idempotency ledger absorbs
            // any replay. Retrying the same page is safe because the
            // bundled server's `(created_at, id)` cursors are stable
            // (same cursor → same page).
            if !page_all_applied {
                break;
            }
            let new_since = advance_engine_pull_anchor(
                store,
                pull_since.as_deref(),
                cursor.as_deref(),
                &pull_result.items,
                pull_result.next_cursor.as_deref(),
            )?;
            // Position check against the cursor this page was
            // fetched from, captured before it is overwritten
            // below: a regressing-but-unseen next cursor is a
            // stall no revisit can name (HTTP daemon parity).
            let non_advancing_cursor =
                cursor_stalled(cursor.as_deref(), pull_result.next_cursor.as_deref());
            pull_since = new_since;
            cursor = pull_result.next_cursor;
            if !has_more {
                break;
            }
            // Forward progress: a server that hands back a cursor
            // this cycle already stood on — the one it was just
            // given, or an earlier one in a longer A -> B -> A
            // cycle — or any cursor at or behind the one it was
            // just given, would re-serve applied pages on every
            // iteration. Stop instead of looping for ever, and
            // surface the stall (HTTP/PG daemon parity): the page
            // applied and the anchor is persisted, but reporting a
            // clean cycle would hide that every later cycle
            // re-pulls these pages while rows beyond them never
            // arrive.
            if cursor_revisited(&mut seen_cursors, cursor.as_deref()) || non_advancing_cursor {
                tracing::error!(
                    cursor = ?cursor,
                    "sync engine: server returned a non-advancing cursor — stopping the pull instead of re-fetching the same page forever"
                );
                return Err(SyncError::Transport(
                    "pull page returned a non-advancing cursor; refusing to report a clean cycle while the pull cannot advance"
                        .to_string(),
                ));
            }
        }

        Ok(PullCycleStats {
            pulled: total_pulled,
            pages,
            recovered_from_anchor_expiry: false,
        })
    }

    /// Recover from an expired pull anchor through the server snapshot
    /// (P-3 Step 5). `Ok(())` means the caller ends the cycle with what
    /// it already pushed/pulled — either the snapshot imported and the
    /// anchor reset, or the fetch failed and the next cycle retries.
    /// A server-migration redirect, an import failure, and an anchor
    /// reset failure propagate as errors.
    async fn recover_from_anchor_expiry(
        &self,
        store: &Store<'_>,
        oldest_available: Option<String>,
    ) -> SyncResult<()> {
        tracing::warn!(
            oldest_available = oldest_available,
            "sync anchor expired — fetching snapshot to recover"
        );
        // P-3 Step 5: fetch the server's snapshot and import it.
        match self.transport.fetch_snapshot().await {
            Ok(snapshot) => {
                let snapshot_count = import_snapshot(store, &snapshot)?;
                tracing::info!(
                    products = snapshot.products.len(),
                    tax_rates = snapshot.tax_rates.len(),
                    users = snapshot.users.len(),
                    imported = snapshot_count,
                    "snapshot imported successfully after anchor expiry"
                );
                // The snapshot is the authoritative full state,
                // so the durable pull anchor can advance to the
                // server's oldest retained row — the client no
                // longer needs anything older. Without this
                // reset the STALE anchor survives the import and
                // every subsequent cycle re-triggers
                // AnchorExpired → re-fetches the whole snapshot
                // (wasted bandwidth + server load). When the
                // server omitted `oldest_available`, clear the
                // anchor instead — the next pull starts fresh
                // and the idempotency ledger absorbs any replay.
                store.set_sync_pull_state(
                    crate::queue::recovery_anchor(oldest_available.as_deref()).as_deref(),
                    None,
                )?;
            }
            Err(e) => {
                // ADR #11: Propagate server migration redirect so
                // the daemon can update the local sync_server_url.
                if matches!(&e, SyncError::ServerMigrated { .. }) {
                    return Err(e);
                }
                tracing::error!(
                    error = %e,
                    "snapshot fetch failed after anchor expiry; will retry next cycle"
                );
            }
        }
        Ok(())
    }
}

/// Counts from one [`SyncEngine::push_pending`] phase, for the cycle
/// result and its completion log.
#[derive(Default)]
struct PushCycleStats {
    pushed: usize,
    batches: usize,
    bytes_sent: usize,
}

/// Counts from one [`SyncEngine::pull_remote`] phase. When
/// `recovered_from_anchor_expiry` is set the cycle ends immediately
/// with these counts, without the completion log — the snapshot
/// recovery already logged its own outcome.
struct PullCycleStats {
    pulled: usize,
    pages: u32,
    recovered_from_anchor_expiry: bool,
}

/// Apply one pulled page item by item. Returns whether the whole page
/// applied (dead-lettered items count as applied — they are
/// quarantined) and whether the page carried a `stock.movement`, so
/// the caller can rebuild the materialized `stock_summary` before
/// advancing the anchor past the page.
fn apply_engine_pull_page(
    store: &Store<'_>,
    queue: &SyncQueue,
    items: &[kasirmu_core::offline::OfflineQueueItem],
) -> (bool, bool) {
    // SYNC-01: apply each item atomically — the domain mutation and
    // its idempotency receipt commit together, and a poison item is
    // dead-lettered after its retry budget — exactly like the
    // daemon. An already-applied replay is a no-op. A retryable
    // failure retains the durable anchor so the next cycle re-pulls
    // the same page; a dead-lettered item is quarantined and counts
    // as applied (the page may advance past it).
    let mut page_all_applied = true;
    // SYNC-APPLY-IGNORES-ITEM-TENANT-01 (engine lane): the same
    // refusal both daemons apply. The pull is scoped to the
    // tenant this install is licensed for, so a row claiming a
    // DIFFERENT tenant is a server-side scoping bug or a
    // tampered page; the applier resolves products by bare SKU
    // and writes with the LOCAL tenant, so a foreign
    // `stock.adjusted` would move another tenant's stock in
    // this catalog. Quarantined on the first attempt with the
    // mismatch named (retrying cannot change what the row
    // claims) and the page anchor still advances past it.
    // `None` is an install with no known tenant — nothing to
    // compare against, exactly as on the daemon lanes.
    let expected_tenant = crate::daemon::daemon_tick::expected_tenant_for_pull(store);
    let mut has_stock_movements = false;
    for remote_item in items {
        if let Some(expected) = expected_tenant.as_deref()
            && remote_item.tenant_id != expected
        {
            let error = format!(
                "tenant mismatch: the pull is scoped to {expected:?} but this item claims {:?}",
                remote_item.tenant_id
            );
            match store.record_remote_failure(
                &remote_item.id,
                &remote_item.action,
                &remote_item.payload,
                &error,
                1,
            ) {
                Ok(_) => {
                    tracing::error!(
                        item_id = %remote_item.id,
                        action = %remote_item.action,
                        claimed_tenant = %remote_item.tenant_id,
                        expected_tenant = %expected,
                        "sync engine: refused a remote item from another tenant; quarantined, page anchor advancing"
                    );
                }
                Err(e) => {
                    // The quarantine itself could not be
                    // recorded (DB locked/full): retain the
                    // anchor so the page re-pulls instead of
                    // advancing past an unrecorded refusal.
                    page_all_applied = false;
                    tracing::error!(
                        item_id = %remote_item.id,
                        error = %e,
                        "sync engine: could not record a tenant-mismatched remote item; retaining pull anchor"
                    );
                }
            }
            continue;
        }
        if remote_item.action == "stock.movement" {
            has_stock_movements = true;
        }
        match queue.apply_remote_atomic(store, remote_item) {
            Ok(applied) => {
                if !applied
                    && store
                        .is_remote_failure_dead_lettered(&remote_item.id)
                        .unwrap_or(false)
                {
                    tracing::error!(
                        item_id = %remote_item.id,
                        action = %remote_item.action,
                        "remote item remains quarantined; advancing page anchor"
                    );
                }
            }
            Err(e) => {
                let dead_lettered = store
                    .is_remote_failure_dead_lettered(&remote_item.id)
                    .unwrap_or(false);
                if dead_lettered {
                    tracing::error!(
                        item_id = %remote_item.id,
                        action = %remote_item.action,
                        error = %e,
                        "remote item quarantined after repeated failures; advancing page anchor"
                    );
                } else {
                    page_all_applied = false;
                    tracing::error!(
                        item_id = %remote_item.id,
                        action = %remote_item.action,
                        error = %e,
                        "failed to atomically apply remote item; retaining pull anchor for retry"
                    );
                }
            }
        }
    }
    (page_all_applied, has_stock_movements)
}

/// Persist the durable pull anchor after a page applied, and return
/// the in-memory anchor pagination continues from.
///
/// The anchor must be MONOTONIC: take the later of the current
/// anchor and the page's newest row. `.or()` alone could regress
/// the anchor when the server returns rows older than `since`
/// (clock skew / late delivery), which would re-fetch history on
/// every cycle. ISO-8601 timestamps are fixed-format, so
/// lexicographic ordering equals chronological ordering here.
fn advance_engine_pull_anchor(
    store: &Store<'_>,
    pull_since: Option<&str>,
    cursor: Option<&str>,
    items: &[kasirmu_core::offline::OfflineQueueItem],
    next_cursor: Option<&str>,
) -> SyncResult<Option<String>> {
    let new_since = crate::daemon::daemon_tick::monotonic_anchor(pull_since, items);
    // SYNC-09 (parity with both daemons): re-read the DURABLE
    // pull state before advancing. An operator rewind
    // (`requeue_remote_failure` sets since = NULL to force a
    // full re-pull) can land while this page was in flight;
    // blindly writing new_since would clobber it and the
    // requeued item would never be re-fetched. Skip the write
    // when the durable (since, cursor) no longer matches what
    // this page was fetched from — a full-state comparison, so
    // a concurrent writer moving the anchor either way is
    // never overwritten with our now-stale value. Pagination
    // may still continue in-memory: the retained rewound
    // anchor makes the NEXT cycle a full re-pull, which the
    // ledger absorbs. Fail-safe on a failed re-read, like the
    // daemons: `(None, None)` matches only a genuine
    // first-sync capture, where there is nothing to clobber.
    let durable = store.get_sync_pull_state().unwrap_or_default();
    let rewound = durable.since.as_deref() != pull_since || durable.cursor.as_deref() != cursor;
    if rewound {
        tracing::warn!(
            "sync engine: operator rewind detected mid-pull — retaining rewound anchor for full re-pull"
        );
    } else {
        store.set_sync_pull_state(new_since.as_deref(), next_cursor)?;
    }
    Ok(new_since)
}
#[cfg(test)]
#[allow(clippy::unnecessary_literal_unwrap)]
#[path = "lib_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "lib_proptests.rs"]
mod proptests;
