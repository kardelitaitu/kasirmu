/*
last audited 25-07-26 by RSA-Agent (cloud-server slice B: sync_store verified)
crate: cloud-server | status: SAFE | lint: CLEAN
findings: all queue reads tenant-scoped in SQL (WHERE tenant_id = ?1); push per-item outcomes with duplicate detection; CS-3 FIXED — the SQLite push_batch arm now runs in one transaction. PERF 2026-09: push_batch multi-row fast path — INSERT … ON CONFLICT (id) DO NOTHING RETURNING id in MULTIROW_CHUNK-sized statements (PG + SQLite), falling back to the per-item SAVEPOINT loop only when a non-unique data error aborts the statement; per-item outcomes preserved via returned-id multiset consumed in input order
next: none | perf: push_batch multi-row fast path collapses N round trips into ~ceil(N/500); O-H10 conflict detection runs ONCE per page (one transaction, one GUC set, one chunked ANY/IN read, one chunked upsert) instead of once per item with three helpers each paying their own checkout — see sync_store/conflicts.rs
*/
//! Sync data-store abstraction for the cloud server's sync function.
//!
//! This is the foundation of Phase 1.2 in
//! `docs/records/superseded/2026-09-29-2026-08-15-unify-auth-and-sync.md`: the
//! whole POS data layer ([`kasirmu_core::Store`]) is a synchronous `rusqlite`
//! borrow-wrapper used by desktop, tablet, *and* cloud clients, so it cannot
//! be rewritten to Postgres. The cloud server therefore needs a **parallel
//! async data layer** covering only the surface the sync function touches:
//!
//! - `offline_queue` (push / pull / pending count)
//! - `sync_entity_vectors` / `sync_conflicts` (conflict detection, resolved
//!   once per page — see `conflicts.rs` and the `DETECTION_CHUNK` contract)
//! - `tenant_plans` (plan gating)
//! - `products` / `tax_rates` / `users` (snapshot reference data)
//!
//! [`SyncStore`] is a small enum with one variant per backend so the HTTP
//! handlers stay backend-agnostic: SQLite (local dev / single-node) and
//! Postgres (Northflank cloud). Both variants implement the exact same
//! surface, so switching backend is a data-source decision, not a code-path
//! fork.
//!
//! # Type parity
//!
//! The Postgres port (`20260813_init.pg.sql`) maps SQLite `INTEGER` to
//! `BIGINT` **including boolean columns** (`track_serial`, `is_active`,
//! `is_default`, `is_inclusive`). The Postgres path therefore reads those
//! as `i64` and treats `0` as `false`, anything non-zero as `true` — the
//! same 0/1 convention SQLite uses.

pub(crate) mod conflicts;
// ARCH-01 slices 0+1: sale payload contract + re-derive validator (not
// yet wired); the location payload contract in the same module IS wired
// into the push path for quota materialize.
#[allow(dead_code)]
pub(crate) mod materialize;
mod pg;
mod plan_cache;
mod sqlite;
mod tenant;

#[cfg(test)] // named only by `plan_cache_tests.rs` and `main_tests.rs`
pub use plan_cache::MAX_CACHED_TENANTS;
pub use plan_cache::PlanCache;

use std::sync::Arc;

use deadpool_postgres::Pool;
use rusqlite::{Connection, params};
use tokio::sync::Mutex;

use crate::conflict_resolution::{Decision, entity_id_of, extract_vector};
use conflicts::DetectionInput;
use platform_sync::crdt::VersionVector;

// `get_tenant_plan` moved to `sync_store::tenant`, so no non-test code in this file
// names `TenantPlan` any more; it stays test-only because `sync_store_tests.rs` is a
// child module of this one and builds `TenantPlan::Pro` through `use super::*;`.
#[cfg(test)]
use kasirmu_core::TenantPlan;
#[cfg(test)] // named only by `sync_store_tests.rs`, through `use super::*;`
use kasirmu_core::offline::SyncPriority;
use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus};
use materialize::parse_location_item;
use pg::{
    PgDispatchError, dispatch_location_pg, pg_pull_items, pg_push_batch_multirow,
    pg_snapshot_products, pg_snapshot_tax_rates, pg_snapshot_users,
};
use platform_sync::transport::PushOutcome;
use sqlite::{
    dispatch_location_sqlite, sqlite_pull_items, sqlite_push_batch_multirow,
    sqlite_snapshot_products, sqlite_snapshot_tax_rates, sqlite_snapshot_users,
};

/// Maximum rows per multi-row INSERT statement.
///
/// PostgreSQL caps parameters at 65535 (`Int4`/`Int8` protocol limit) and
/// SQLite at 32766; 9 columns per row × this batch keeps us far below both
/// while still collapsing a whole push page into a handful of statements.
const MULTIROW_CHUNK: usize = 500;

/// Maximum entities per conflict-detection statement (O-H10).
///
/// Detection binds two or more parameters per entity in its batched reads
/// (`entity_type IN (…), entity_id IN (…)`) and five to eleven per row in its
/// batched writes, so this stays an order of magnitude below the same 32766
/// SQLite / 65535 Postgres parameter caps. 500 matches the push page size, so
/// a page of distinct entities costs ONE read and ONE write.
pub(crate) const DETECTION_CHUNK: usize = 500;

/// SQLSTATE classes that say "the store could not complete the statement".
///
/// Every class here is a property of the SERVER, never of the row that was
/// being written: the connection went away (`08`), the transaction is already
/// aborted (`25`), a serialization failure or deadlock rolled us back (`40`),
/// the store ran out of a resource such as disk or connections (`53`), an
/// operator or statement timeout intervened (`57`), the filesystem failed
/// (`58`), or PostgreSQL hit an internal error (`XX`). Class `42` (syntax
/// error or access rule violation) belongs here too: `42501`
/// insufficient_privilege (a missing grant, or an RLS policy refusing the
/// server-side tenant stamp), `42P01` undefined_table and `42703`
/// undefined_column (a migration not yet applied) are properties of the
/// schema and permissions the server runs with — the row was never examined,
/// and terminally rejecting it would strand every queued sale until an
/// operator fixes the server, with no retry left to deliver them. A row that
/// was never examined cannot have been refused.
///
/// Deliberately ABSENT: class `23` (integrity constraint violation) and `P0`
/// (`RAISE EXCEPTION` from a trigger), which are the two shapes that are a
/// verdict on the row itself. See [`pg_error_is_store_failure`] for why the
/// difference decides whether a queued sale can ever be pushed again.
const PG_STORE_FAILURE_CLASSES: [&str; 8] = ["08", "25", "40", "42", "53", "57", "58", "XX"];

/// Whether a Postgres error is a failure OF THE STORE rather than a verdict on
/// the row being inserted.
///
/// The distinction is load-bearing, not cosmetic. `push_batch` reports a row
/// verdict as `PushOutcome::Rejected`, and the terminal treats a non-duplicate
/// rejection as **terminal**: `apply_sync_outcomes` routes it to
/// `mark_offline_failed`, which writes `status = 'failed'`, and nothing in this
/// repo ever writes `status = 'pending'` again — while `list_pending_offline`
/// selects `status = 'pending'` only. A statement timeout during one push page
/// would therefore strand every sale in that page, permanently and silently.
///
/// Reporting a store failure as `Err` instead makes the handler answer 500,
/// which every push caller already maps to "the batch was never delivered, so
/// the items stay pending and the next cycle retries them" (see
/// `kasirmu_core::sync_client::undelivered_batch`). That is the honest answer:
/// the server never examined the row.
fn pg_error_is_store_failure(e: &tokio_postgres::Error) -> bool {
    // No `DbError` at all means the statement never reached the server (the
    // connection dropped mid-flight) — a store failure by the same reasoning.
    let Some(db) = e.as_db_error() else {
        return true;
    };
    let code = db.code().code();
    PG_STORE_FAILURE_CLASSES
        .iter()
        .any(|class| code.starts_with(*class))
}

/// Whether a SQLite error is a verdict on the ROW rather than a failure OF THE
/// STORE.
///
/// Only a constraint violation says "this row is unacceptable". Every other
/// SQLite error that can reach the push loop — `SQLITE_BUSY`, `SQLITE_LOCKED`,
/// `SQLITE_READONLY`, `SQLITE_FULL`, `SQLITE_IOERR`, `SQLITE_NOMEM` — says the
/// store could not take a write at all, which is not something any row did.
/// See [`pg_error_is_store_failure`] for why that difference decides whether a
/// queued sale can ever be pushed again.
fn sqlite_error_is_row_verdict(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(err, _)
            if err.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

/// Open a Postgres connection scoped to `tenant_id` for RLS enforcement.
///
/// Every Postgres branch below opens a transaction and sets the
/// `oz.tenant_id` GUC **locally** (`set_config(..., is_local := true)`), so
/// it auto-resets when the transaction ends — a leaked session-level
/// setting on a recycled pooled connection could expose the previous
/// borrower's tenant once RLS is FORCEd (see `scripts/db/rls-cutover.sql`).
/// While the app still connects as the table owner (which bypasses RLS)
/// this is a no-op; at cutover it becomes the per-request `SET LOCAL
/// oz.tenant_id` the `tenant_isolation` policy keys on.
///
/// Read paths rely on drop-to-roll-back; the write path (`push_item`)
/// commits explicitly.
///
/// The sync function's data backend.
///
/// [`SyncStore::Sqlite`] wraps the shared SQLite connection behind its
/// existing `Arc<Mutex<>>` (the same connection the REST API uses).
/// [`SyncStore::Postgres`] wraps a `deadpool_postgres::Pool`.
#[derive(Clone)]
pub enum SyncStore {
    /// Local SQLite backend (single-node dev / tests).
    Sqlite(Arc<Mutex<Connection>>),
    /// Postgres backend (Northflank cloud, Phase 1.2).
    Postgres(Pool),
}

/// How far ahead of the cloud clock a terminal stamp may be believed.
///
/// Two failure modes meet here. A stamp far in the future breaks retention
/// (the hourly prune deletes rows older than 90 days, so a row dated 2035 is
/// never deleted), and it pins the pull stream: every later row has to be
/// stamped after it to stay deliverable. A terminal whose clock is simply fast
/// is common, so small skew is honoured; a stamp beyond this ceiling is treated
/// as a broken clock and clamped to the receipt time.
const MAX_CLOCK_SKEW_SECS: i64 = 300;

/// Render a UTC instant in the shape stored rows are compared in.
///
/// The pull cursor compares `created_at` as TEXT and SQLite writes the column
/// with `strftime('%Y-%m-%dT%H:%M:%fZ')`, i.e. three fractional digits. Reusing
/// that shape keeps string order equal to time order for every row this server
/// stamps itself.
fn render_stamp(ts: chrono::DateTime<chrono::Utc>) -> String {
    ts.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Clamp a stamp that is implausibly far in the future to `ceiling`,
/// canonicalizing every parseable spelling on the way.
///
/// Canonicalization is not cosmetic: the pull cursor compares stamps
/// as TEXT, and an offset spelling (`01:00+01:00` = `00:00Z`) or a
/// second-precision one (`...:00Z` sorts above `...:00.500Z`)
/// misorders against the stored shape — a row can sit ahead of a
/// peer's anchor as text while behind it in time, or be restamped
/// backwards over a mark it actually beats. The envelope stamp is
/// also the settings LWW anchor on the receiving terminal, so the
/// instant must survive exactly, in the one spelling text order
/// agrees with. A stamp the parser rejects is returned unchanged
/// here; the caller decides what an unreadable stamp means.
fn clamp_future_stamp(stamp: &str, ceiling: chrono::DateTime<chrono::Utc>) -> String {
    match foundation::timestamp::parse_stamp(stamp) {
        Some(ts) if ts > ceiling => render_stamp(ceiling),
        Some(ts) => render_stamp(ts),
        None => stamp.to_owned(),
    }
}

/// The smallest stamp strictly greater than `floor` in BOTH senses the queue
/// uses: later in time, and greater as a string.
///
/// Those are not the same comparison. A second-precision `...:00Z` sorts AFTER
/// `...:00.001Z`, because `Z` (0x5A) is above `.` (0x2E). Rows written before
/// the millisecond format was universal can therefore sort oddly against a
/// rewritten one, and the pull tests the string, so the extra seconds are
/// required rather than cosmetic.
fn stamp_after(floor: &str) -> String {
    let parsed = chrono::DateTime::parse_from_rfc3339(floor)
        .ok()
        .map(|ts| ts.with_timezone(&chrono::Utc));
    let mut candidate = parsed.unwrap_or_else(chrono::Utc::now) + chrono::Duration::milliseconds(1);
    let mut rendered = render_stamp(candidate);
    if parsed.is_some() {
        // Bounded: one extra second always clears a same-second floor, and the
        // loop exists for a mixed-precision floor rather than for an unbounded
        // hunt.
        for _ in 0..3 {
            if rendered.as_str() > floor {
                break;
            }
            candidate += chrono::Duration::seconds(1);
            rendered = render_stamp(candidate);
        }
    }
    rendered
}

/// The upper bound a delivery stamp may reach: now plus the tolerated clock
/// skew. Shared so a restamp computed inside a backend transaction and one
/// computed before it agree on the ceiling.
pub(super) fn delivery_ceiling() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now() + chrono::Duration::seconds(MAX_CLOCK_SKEW_SECS)
}

/// Rewrite every item's `created_at` so the batch sorts strictly after `mark`,
/// the tenant's stored high-water mark, preserving an already-ahead stamp.
///
/// Pure: the caller supplies the mark, so this can run INSIDE the transaction
/// that inserts the rows (see `pg::pg_push_batch_multirow`). That placement is
/// the point - a mark read in a transaction of its own is a snapshot another
/// push can invalidate, and a row stamped from a stale mark is invisible to
/// every peer that has already pulled past it (`SYNC-PUSH-STALE-MARK-01`).
pub(super) fn restamp_against_mark(
    items: &[OfflineQueueItem],
    mark: Option<&str>,
    ceiling: chrono::DateTime<chrono::Utc>,
) -> Vec<OfflineQueueItem> {
    // A mark that does not parse cannot order anything: comparing against it
    // would stamp every later row BELOW it as text, so the whole batch would be
    // stored and never delivered. Treat it as no mark at all — the pull cursor
    // is repaired out of band, not by compounding it.
    let mut previous = mark.and_then(|stored| {
        foundation::timestamp::parse_stamp(stored).map(|_| clamp_future_stamp(stored, ceiling))
    });
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let mut item = item.clone();
        // The cursor is a TEXT comparison, so a stamp that does not parse is a
        // stamp that can WEDGE the tenant: MAX(created_at) returns it as the
        // high-water mark, and every real RFC 3339 timestamp sorts below it, so
        // no device pulls anything again. The wire is not a validator and the
        // envelope stamp is relay metadata (every applier reads
        // `payload.created_at`), so a malformed one is REPLACED rather than
        // stored: it carries no business meaning this server can honour.
        // A pre-floor stamp is the garbage case in parseable dress:
        // no producer predates 2000, and storing it would park the
        // row behind every anchor and inside the next prune. It is
        // replaced like an unreadable stamp, never believed.
        let candidate = match foundation::timestamp::parse_stamp(&item.created_at) {
            Some(ts) if ts >= foundation::timestamp::stamp_floor() => {
                clamp_future_stamp(&item.created_at, ceiling)
            }
            _ => match previous.as_deref() {
                Some(floor) => stamp_after(floor),
                None => stamp_after(&render_stamp(ceiling - chrono::Duration::seconds(1))),
            },
        };
        item.created_at = match previous.as_deref() {
            Some(floor) if candidate.as_str() <= floor => stamp_after(floor),
            _ => candidate,
        };
        previous = Some(item.created_at.clone());
        out.push(item);
    }
    out
}

impl SyncStore {
    /// Build a SQLite-backed store from the shared connection.
    pub fn sqlite(conn: Arc<Mutex<Connection>>) -> Self {
        Self::Sqlite(conn)
    }

    /// Build a Postgres-backed store from a connection pool.
    pub fn postgres(pool: Pool) -> Self {
        Self::Postgres(pool)
    }

    /// Persist one offline queue item for the authenticated tenant.
    ///
    /// Returns the per-item outcome: `Accepted`, or `Rejected` for a
    /// duplicate id or a row this store examined and refused. A store failure
    /// that examined no row (busy, locked, read-only, statement timeout, dropped
    /// connection) surfaces as `Err`, which the handler maps to a 500 so
    /// the client keeps the items pending — see [`SyncStore::push_batch`].
    ///
    /// This is a single-item convenience over [`SyncStore::push_batch`];
    /// the HTTP handler always uses the batched form.
    #[cfg(test)]
    pub async fn push_item(
        &self,
        item: &OfflineQueueItem,
        tenant_id: &str,
    ) -> Result<PushOutcome, String> {
        let mut outcomes = self
            .push_batch(std::slice::from_ref(item), tenant_id)
            .await?;
        // `push_batch` returns exactly one outcome per item.
        Ok(outcomes
            .pop()
            .expect("push_batch returns one outcome per item"))
    }

    /// Keep the pull stream append-only by stamping every stored row strictly
    /// after the tenant high-water mark.
    ///
    /// The pull cursor is `(created_at, id)` and it is compared as text, so a row
    /// stored with an OLDER `created_at` than a peer already pulled is stored,
    /// answered `Accepted`, and then never delivered to that peer. That is not
    /// hypothetical: `compare_for_push` orders a push page by priority, so a
    /// Critical row created at 12:00 leaves before a Normal row created at 10:00,
    /// and `DEFAULT_MAX_OUTBOX_BATCH_ITEMS` bounds a page at 100 items, so one
    /// backlog spans several cycles. The peer pulls between cycles, persists the
    /// 12:00 anchor, and the 10:00 row lands behind it. The same shape appears
    /// for a retried page after a newer successful batch, and for any terminal
    /// whose clock is behind the high-water mark.
    ///
    /// The envelope time is relay metadata, not event data: every applier reads
    /// `payload.created_at`, never the queue row, so restamping cannot move an
    /// event in business time. Retention also ages the row by when the cloud
    /// received it, which is the only clock the server can defend.
    ///
    /// A client stamp that is already ahead keeps its instant, stored
    /// in the canonical UTC-millisecond spelling (see
    /// [`clamp_future_stamp`]) so text order is time order.
    ///
    /// Two concurrent pushes for one tenant can read the same high-water mark
    /// and compute the same rewritten stamp. That is harmless rather than lucky:
    /// the cursor is a total order on `(created_at, id)`, and the pull selects
    /// and orders by that same pair, so rows sharing a stamp page consistently by
    /// id.
    ///
    /// A failed high-water read fails the push (`Err`): without it there is no
    /// way to know whether a row would be skipped, and the caller answers 500 so
    /// the terminal retries instead of believing the batch landed.
    async fn restamp_for_delivery(
        &self,
        items: &[OfflineQueueItem],
        tenant_id: &str,
    ) -> Result<Vec<OfflineQueueItem>, String> {
        let ceiling = delivery_ceiling();
        let mark = self.newest_created_at(tenant_id).await?;
        Ok(restamp_against_mark(items, mark.as_deref(), ceiling))
    }

    /// Persist a batch of offline queue items for the authenticated
    /// tenant, returning one outcome per item in input order.
    ///
    /// Location items are validated against the materialize contract
    /// BEFORE anything is stored: a malformed `location.*` payload is a
    /// per-item terminal `Rejected` — never stored (peers must not be
    /// relayed a payload no applier can apply, and it cannot
    /// materialize for quota counting) and never an `Err`, because an
    /// `Err` answers 500 and keeps the item pending for a retry that
    /// can never succeed. Siblings are unaffected. Valid location items
    /// materialize into the cloud `locations` copy inside the push
    /// transaction, Accepted rows only (see `materialize`).
    pub async fn push_batch(
        &self,
        items: &[OfflineQueueItem],
        tenant_id: &str,
    ) -> Result<Vec<PushOutcome>, String> {
        // Two per-item terminal verdicts before anything is stored.
        // A malformed location payload (above), and a settings item
        // whose envelope stamp cannot be believed: that stamp IS the
        // settings LWW anchor on every receiving terminal, so the
        // delivery restamp must not launder a garbage / far-future /
        // pre-floor anchor into a receipt-time stamp that wins
        // against every legitimate write. Refusing is visible
        // (dead-letter on the terminal); restamping would silently
        // overwrite a newer setting. Other actions carry their
        // business stamps in the payload, so their envelope stays
        // relay metadata the restamp may repair.
        let malformed = |item: &OfflineQueueItem| -> Option<String> {
            if let Some(Err(e)) = parse_location_item(&item.action, &item.payload) {
                return Some(format!("location payload rejected: {e}"));
            }
            if matches!(item.action.as_str(), "settings.update" | "settings.change")
                && let Err(fault) = foundation::timestamp::bounded_stamp(&item.created_at)
            {
                return Some(format!(
                    "settings envelope created_at {fault}: refusing to restamp an LWW anchor"
                ));
            }
            None
        };
        if items.iter().all(|item| malformed(item).is_none()) {
            return self.push_batch_inner(items, tenant_id).await;
        }
        let mut slots: Vec<Option<PushOutcome>> = (0..items.len()).map(|_| None).collect();
        let mut valid: Vec<OfflineQueueItem> = Vec::with_capacity(items.len());
        let mut valid_idx: Vec<usize> = Vec::with_capacity(items.len());
        for (idx, item) in items.iter().enumerate() {
            match malformed(item) {
                Some(reason) => {
                    slots[idx] = Some(PushOutcome::Rejected { reason });
                }
                None => {
                    valid_idx.push(idx);
                    valid.push(item.clone());
                }
            }
        }
        if !valid.is_empty() {
            let outcomes = self.push_batch_inner(&valid, tenant_id).await?;
            for (idx, outcome) in valid_idx.into_iter().zip(outcomes) {
                slots[idx] = Some(outcome);
            }
        }
        Ok(slots
            .into_iter()
            .map(|slot| slot.expect("every item got an outcome"))
            .collect())
    }

    /// Persist a batch of offline queue items in **one transaction**.
    ///
    /// The hot push path previously opened a transaction per item — a
    /// 50-item batch meant 50 pool acquisitions + 50 GUC sets + 50 COMMITs.
    /// This hoists the transaction out of the loop: one pool acquisition,
    /// one `oz.tenant_id` GUC, N INSERTs, one COMMIT.
    ///
    /// SOTA perf (2026-09): a multi-row fast path collapses a whole push
    /// page into a handful of INSERT statements (`MULTIROW_CHUNK` rows per
    /// statement) using `ON CONFLICT (id) DO NOTHING RETURNING id`. Only
    /// when a non-unique data error (trigger / CHECK / NOT NULL) aborts the
    /// multi-row statement does it fall back to the per-item loop below,
    /// preserving per-item outcomes exactly.
    ///
    /// Per-item outcomes are preserved so a single bad item cannot roll
    /// back its siblings:
    ///
    /// - PostgreSQL runs each per-item fallback INSERT inside a **SAVEPOINT**
    ///   — a duplicate id returns zero rows via `ON CONFLICT (id) DO NOTHING
    ///   RETURNING id` (reported `Rejected`, savepoint released); a non-unique
    ///   data error (trigger, CHECK, NOT NULL) is caught, the savepoint rolled
    ///   back, and the item reported `Rejected` while the rest of the batch
    ///   continues. Without the SAVEPOINT, ANY statement failure would abort
    ///   the whole transaction ("current transaction is aborted") and the
    ///   COMMIT would fail — silently losing the valid items.
    /// - SQLite keeps the `UNIQUE` substring check per item in the fallback.
    ///
    /// Only failures that are NOT a verdict on any row surface as `Err` —
    /// pool exhaustion, a COMMIT failure, or a statement the store could not
    /// complete at all (busy / locked / read-only / full / I/O / statement
    /// timeout / serialization failure / dropped connection), which the handler
    /// maps to a 500.
    ///
    /// **Why the two must not be confused.** A `Rejected` that is not the
    /// duplicate prefix is TERMINAL on the terminal: `apply_sync_outcomes` routes
    /// it to `mark_offline_failed`, and nothing in this repo ever writes
    /// `status = 'pending'` again, so the queued sale never reaches the cloud.
    /// Reporting a statement timeout as a per-item rejection would therefore
    /// strand every sale in that page, silently and permanently. The predicates
    /// that separate the two are `sqlite_error_is_row_verdict` and
    /// `pg_error_is_store_failure`.
    async fn push_batch_inner(
        &self,
        items: &[OfflineQueueItem],
        tenant_id: &str,
    ) -> Result<Vec<PushOutcome>, String> {
        let status = OfflineQueueStatus::Pending.as_stored_str();
        if items.is_empty() {
            return Ok(Vec::new());
        }

        // Append-only pull stream: restamp BEFORE either backend writes, so the
        // multi-row fast path and the per-item fallback cannot disagree. See
        // `restamp_for_delivery` for the skip this prevents.
        let restamped = self.restamp_for_delivery(items, tenant_id).await?;
        let items = restamped.as_slice();

        // Conflict detection runs BEFORE the insert, and its failures are
        // logged and swallowed: detection is best-effort metadata work, and a
        // detection error must never cost the tenant their pushed data. Items
        // without a vector (peers that predate vector support) are skipped
        // rather than guessed at.
        //
        // O-H10: ONE call for the whole page. Detection used to run per item
        // through `detect_conflict`, which pays a pool checkout + transaction
        // + tenant GUC for each of its three statements — ~10 round trips per
        // pushed item, ~5,000 for a 500-item page. `detect_conflicts` pays a
        // constant for the page and produces the same per-item decisions; see
        // its doc for why the two are equivalent.
        self.detect_page(tenant_id, items).await;

        match self {
            Self::Sqlite(conn) => {
                let conn = conn.lock().await;
                // Fast path: multi-row INSERT … ON CONFLICT DO NOTHING
                // RETURNING id, chunked to stay under the parameter cap.
                if let Ok(outcomes) = sqlite_push_batch_multirow(&conn, items, status, tenant_id) {
                    return Ok(outcomes);
                }
                // Fallback: CS-3 single-transaction per-item loop — a
                // multi-row statement aborted (trigger/CHECK/NOT NULL);
                // UNIQUE failures roll back only their own statement in
                // SQLite, so per-item outcomes are unchanged.
                let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
                let mut results = Vec::with_capacity(items.len());
                for item in items {
                    let outcome = match tx.execute(
                        "INSERT INTO offline_queue (id, action, payload, status, retry_count, \
                         last_error, created_at, synced_at, tenant_id, origin_terminal_id, sale_id, v)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                        params![
                            item.id,
                            item.action,
                            item.payload,
                            status,
                            item.retry_count,
                            item.last_error,
                            item.created_at,
                            item.synced_at,
                            tenant_id,
                            item.origin_terminal_id,
                            item.sale_id,
                            i64::from(item.v),
                        ],
                    ) {
                        // Accepted: materialize a location item in the
                        // same transaction. A row-verdict failure removes
                        // the just-queued row again (the item earned a
                        // terminal Rejected, so it must not relay); a
                        // store failure aborts the page as Err.
                        Ok(_) => match dispatch_location_sqlite(&tx, tenant_id, item) {
                            Ok(()) => PushOutcome::Accepted,
                            Err(e) if sqlite_error_is_row_verdict(&e) => {
                                let _ = tx.execute(
                                    "DELETE FROM offline_queue WHERE id = ?1 AND tenant_id = ?2",
                                    params![item.id, tenant_id],
                                );
                                PushOutcome::Rejected {
                                    reason: format!("database error: {e}"),
                                }
                            }
                            Err(e) => {
                                return Err(format!("location materialize aborted: {e}"));
                            }
                        },
                        Err(e) if e.to_string().contains("UNIQUE") => PushOutcome::Rejected {
                            reason: format!(
                                "{} {}",
                                kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX,
                                item.id
                            ),
                        },
                        // Remaining row verdict: a row this store examined and
                        // refused (a future CHECK / NOT NULL / trigger — the
                        // duplicate case is already handled above).
                        Err(e) if sqlite_error_is_row_verdict(&e) => PushOutcome::Rejected {
                            reason: format!("database error: {e}"),
                        },
                        // The store itself failed (busy / locked / read-only /
                        // full / I/O). No row was examined, so no item earned a
                        // verdict: abort the page so the handler answers 500 and
                        // the client keeps every row pending for the next retry
                        // cycle. See `sqlite_error_is_row_verdict`.
                        Err(e) => return Err(format!("offline_queue insert aborted: {e}")),
                    };
                    results.push(outcome);
                }
                // The write path must COMMIT (drop would roll back the inserts).
                tx.commit().map_err(|e| e.to_string())?;
                Ok(results)
            }
            Self::Postgres(pool) => {
                // Fast path: multi-row INSERT … ON CONFLICT DO NOTHING
                // RETURNING id, chunked. One round trip per chunk instead of
                // N per-item round trips.
                if let Ok(outcomes) = pg_push_batch_multirow(pool, items, status, tenant_id).await {
                    return Ok(outcomes);
                }
                // Fallback: SAVEPOINT-per-item loop (see doc comment above).
                let mut client = pool.get().await.map_err(|e| e.to_string())?;
                let tx = client.transaction().await.map_err(|e| e.to_string())?;
                tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
                    .await
                    .map_err(|e| e.to_string())?;
                let mut results = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    // Each item runs inside a SAVEPOINT so a non-unique
                    // data error (trigger, CHECK, NOT NULL) rolls back
                    // only that item, NOT the whole batch. The SAVEPOINT
                    // is released on success (Accepted / Rejected-dup)
                    // or rolled back on a true error.
                    let sp = format!("push_item_{i}");
                    if let Err(e) = tx.execute(&format!("SAVEPOINT {sp}"), &[]).await {
                        let _ = tx
                            .execute(&format!("ROLLBACK TO SAVEPOINT {sp}"), &[])
                            .await;
                        return Err(format!("SAVEPOINT error: {e}"));
                    }

                    // G3.1: `v` is forwarded opaquely (see the sqlite arm).
                    let envelope_v = i64::from(item.v);
                    let params: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[
                        &item.id,
                        &item.action,
                        &item.payload,
                        &status,
                        &item.retry_count,
                        &item.last_error,
                        &item.created_at,
                        &item.synced_at,
                        &tenant_id,
                        &item.origin_terminal_id,
                        &item.sale_id,
                        &envelope_v,
                    ];
                    let outcome = match tx
                        .query_opt(
                            "INSERT INTO offline_queue (id, action, payload, status, retry_count, \
                         last_error, created_at, synced_at, tenant_id, origin_terminal_id, sale_id, v)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
                         ON CONFLICT (id) DO NOTHING
                         RETURNING id",
                            params,
                        )
                        .await
                    {
                        // A returned row means the INSERT landed (Accepted);
                        // zero rows means the id already existed (Rejected).
                        // `DO NOTHING` keeps the transaction alive either way —
                        // release the SAVEPOINT in both cases.
                        Ok(Some(_)) => {
                            // Accepted: materialize a location item
                            // inside the same SAVEPOINT, so a failure
                            // rolls back queue row and cloud copy
                            // together and classifies like any other
                            // per-item error.
                            match dispatch_location_pg(&tx, tenant_id, item).await {
                                Ok(()) => {
                                    let _ = tx
                                        .execute(&format!("RELEASE SAVEPOINT {sp}"), &[])
                                        .await;
                                    PushOutcome::Accepted
                                }
                                Err(PgDispatchError::Malformed(reason)) => {
                                    let _ = tx
                                        .execute(
                                            &format!("ROLLBACK TO SAVEPOINT {sp}"),
                                            &[],
                                        )
                                        .await;
                                    PushOutcome::Rejected { reason }
                                }
                                Err(PgDispatchError::Db(e)) => {
                                    let _ = tx
                                        .execute(
                                            &format!("ROLLBACK TO SAVEPOINT {sp}"),
                                            &[],
                                        )
                                        .await;
                                    let reason = e
                                        .as_db_error()
                                        .map(|d| d.message().to_owned())
                                        .unwrap_or_else(|| e.to_string());
                                    if pg_error_is_store_failure(&e) {
                                        return Err(format!(
                                            "location materialize aborted: {reason}"
                                        ));
                                    }
                                    PushOutcome::Rejected {
                                        reason: format!("database error: {reason}"),
                                    }
                                }
                            }
                        }
                        Ok(None) => {
                            let _ = tx.execute(&format!("RELEASE SAVEPOINT {sp}"), &[]).await;
                            PushOutcome::Rejected {
                                reason: format!(
                                    "{} {}",
                                    kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX,
                                    item.id
                                ),
                            }
                        }
                        Err(e) => {
                            // A non-unique error (trigger, CHECK, NOT NULL)
                            // aborts the transaction — roll back to the
                            // SAVEPOINT so the rest of the batch survives.
                            let _ = tx
                                .execute(&format!("ROLLBACK TO SAVEPOINT {sp}"), &[])
                                .await;
                            // Use the REAL db message, not the generic
                            // tokio-postgres error kind (whose Display is
                            // just "db error").
                            let reason = e
                                .as_db_error()
                                .map(|d| d.message().to_owned())
                                .unwrap_or_else(|| e.to_string());
                            // A store failure (serialization, statement timeout,
                            // dropped connection, disk full) is not a verdict on
                            // THIS row: abort the page so the handler answers 500
                            // and the client keeps every item pending. See
                            // `pg_error_is_store_failure`.
                            if pg_error_is_store_failure(&e) {
                                return Err(format!("offline_queue insert aborted: {reason}"));
                            }
                            PushOutcome::Rejected {
                                reason: format!("database error: {reason}"),
                            }
                        }
                    };
                    results.push(outcome);
                }
                // The write path must COMMIT (drop would roll back the inserts).
                tx.commit().await.map_err(|e| e.to_string())?;
                Ok(results)
            }
        }
    }

    /// Run conflict detection over one push page and log what it found.
    ///
    /// Owns the policy that detection is **best-effort**: every error is
    /// logged and swallowed, because a metadata failure must never cost the
    /// tenant their pushed data. Kept out of `push_batch` so that method
    /// stays the statement family it is documented to be.
    ///
    /// Bodies without a vector belong to peers that predate vector support;
    /// they are skipped rather than guessed at, and the batch call simply
    /// never sees them — so it cannot invent a history for them.
    async fn detect_page(&self, tenant_id: &str, items: &[OfflineQueueItem]) {
        let vectors: Vec<Option<VersionVector>> = items
            .iter()
            .map(|item| extract_vector(&item.payload))
            .collect();
        // The `entity_id` COLUMN each item is stamped under — the same
        // `entity_id_of` the single-item form stamps with, and therefore the
        // exact value the batch read queries for. It is NOT the queue item id:
        // a vector named after the queue row would never be found again.
        let entity_ids: Vec<String> = items
            .iter()
            .map(|item| entity_id_of(&item.payload, &item.id))
            .collect();
        let inputs: Vec<DetectionInput<'_>> = items
            .iter()
            .zip(&vectors)
            .zip(&entity_ids)
            .filter_map(|((item, vector), entity_id)| {
                let vector = vector.as_ref()?;
                Some(DetectionInput {
                    entity_type: &item.action,
                    entity_id,
                    vector,
                    payload: &item.payload,
                })
            })
            .collect();
        match self.detect_conflicts(tenant_id, &inputs).await {
            Ok(decisions) => {
                for (input, decision) in inputs.iter().zip(decisions) {
                    if let Some(Decision::Flag { severity }) = decision {
                        tracing::warn!(
                            action = %input.entity_type,
                            entity_id = %input.entity_id,
                            severity = severity.as_str(),
                            "concurrent sync mutation flagged for review"
                        );
                    }
                }
            }
            Err(e) => {
                // One line for the page rather than one per item: the failure
                // is the page's, and its scope is what an operator needs.
                tracing::error!(
                    "conflict detection failed for a {} item push: {e}",
                    inputs.len()
                );
            }
        }
    }

    /// Fetch up to `limit` offline queue items for a tenant, ordered by
    /// `(created_at ASC, id ASC)`, respecting an optional `since` anchor and
    /// an optional `(cursor_ts, cursor_id)` pagination cursor.
    ///
    /// C3 S5: `origin_terminal_id` is the caller's own terminal identity from
    /// the verified token claims. Both backends exclude rows that identity
    /// originated, so a terminal is never handed back its own pushes — the
    /// defence-in-depth half of the per-effect receipt, which matters on the
    /// desktop shell where the daemons apply against the global database while
    /// checkout wrote a per-store one, so the identity comparison at the
    /// client is not the whole story. `None` (an admin-minted token, an
    /// unpaired install) reproduces the unfiltered pull exactly, and a NULL
    /// origin is never suppressed.
    pub async fn pull_items(
        &self,
        tenant_id: &str,
        origin_terminal_id: Option<&str>,
        since: Option<&str>,
        cursor: Option<(&str, &str)>,
        limit: i64,
    ) -> Result<Vec<OfflineQueueItem>, String> {
        // Stored stamps are canonical UTC millis and the query
        // compares TEXT, so an anchor in any other spelling
        // (second precision, offset) must canonicalize here or it
        // misorders against every row: `...:00Z` sorts above
        // `...:00.000Z` and would skip the row at its own instant.
        // Unparseable anchors pass through unchanged — refusing
        // them is the handler's verdict, not the store's.
        let since_owned = since.and_then(foundation::timestamp::normalize_stamp);
        let since = since_owned.as_deref().or(since);
        let cursor_owned = cursor.and_then(|(ts, id)| {
            foundation::timestamp::normalize_stamp(ts).map(|ts| (ts, id.to_owned()))
        });
        let cursor = match (&cursor_owned, cursor) {
            (Some((ts, id)), _) => Some((ts.as_str(), id.as_str())),
            (None, raw) => raw,
        };
        match self {
            Self::Sqlite(conn) => {
                let conn = conn.lock().await;
                sqlite_pull_items(&conn, tenant_id, origin_terminal_id, since, cursor, limit)
            }
            Self::Postgres(pool) => {
                let mut client = pool.get().await.map_err(|e| e.to_string())?;
                let mut tx = client.transaction().await.map_err(|e| e.to_string())?;
                tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
                    .await
                    .map_err(|e| e.to_string())?;
                pg_pull_items(&mut tx, tenant_id, origin_terminal_id, since, cursor, limit).await
            }
        }
    }

    /// Product rows for a tenant's snapshot (reference-data baseline).
    /// Fetch all snapshot data (products + tax_rates + users) in a single
    /// transaction. On PostgreSQL this reduces 3 pool acquisitions + 3
    /// transactions + 3 GUC sets + 3 queries to 1 + 1 + 1 + 3 = 6 round-trips
    /// (saves 3 round-trips, ~1.5 ms per snapshot).
    pub async fn snapshot_all(
        &self,
        tenant_id: &str,
    ) -> Result<
        (
            Vec<serde_json::Value>,
            Vec<serde_json::Value>,
            Vec<serde_json::Value>,
        ),
        String,
    > {
        let (mut products, mut tax_rates, mut users) = match self {
            Self::Sqlite(conn) => {
                let conn = conn.lock().await;
                let products = sqlite_snapshot_products(&conn, tenant_id)?;
                let tax_rates = sqlite_snapshot_tax_rates(&conn, tenant_id)?;
                let users = sqlite_snapshot_users(&conn, tenant_id)?;
                (products, tax_rates, users)
            }
            Self::Postgres(pool) => {
                let mut client = pool.get().await.map_err(|e| e.to_string())?;
                let mut tx = client.transaction().await.map_err(|e| e.to_string())?;
                tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
                    .await
                    .map_err(|e| e.to_string())?;
                let products = pg_snapshot_products(&mut tx, tenant_id).await?;
                let tax_rates = pg_snapshot_tax_rates(&mut tx, tenant_id).await?;
                let users = pg_snapshot_users(&mut tx, tenant_id).await?;
                (products, tax_rates, users)
            }
        };
        // Snapshot stamps are stored verbatim by the importing
        // terminal and compared as text thereafter, so a garbage,
        // offset-spelled, or far-future stamp in a cloud row would
        // poison every branch that recovers from this snapshot.
        // Bound and canonicalize here, at the one seat both backends
        // pass through; an unbelieved stamp fails the snapshot
        // (500, retryable and visible) instead of being served.
        for rows in [&mut products, &mut tax_rates, &mut users] {
            for row in rows.iter_mut() {
                bound_snapshot_row_stamps(row)?;
            }
        }
        Ok((products, tax_rates, users))
    }
}

/// Bound + canonicalize the stamp fields of one snapshot row in
/// place. Absent/null stays absent (legacy rows); a present stamp
/// must parse, sit at/after the floor, and not be beyond the future
/// skew tolerance. `effective_from` / `effective_to` are statutory
/// validity dates, not stamps, and are not touched here.
fn bound_snapshot_row_stamps(row: &mut serde_json::Value) -> Result<(), String> {
    let Some(obj) = row.as_object_mut() else {
        return Err("snapshot row is not an object".to_string());
    };
    for field in ["created_at", "updated_at", "price_updated_at"] {
        match obj.get(field) {
            None | Some(serde_json::Value::Null) => {}
            Some(serde_json::Value::String(stamp)) if stamp.trim().is_empty() => {
                // Blank is the schema-default legacy spelling of
                // "unstamped" (`price_updated_at TEXT DEFAULT ''`):
                // serve it as absent, never as a stamp.
                obj.insert(field.to_string(), serde_json::Value::Null);
            }
            Some(serde_json::Value::String(stamp)) => {
                let canonical = foundation::timestamp::bounded_stamp(stamp).map_err(|fault| {
                    format!("snapshot {field} {stamp:?} {fault}; refusing to serve it")
                })?;
                obj.insert(field.to_string(), serde_json::Value::String(canonical));
            }
            Some(_) => {
                return Err(format!("snapshot {field} is not a string stamp"));
            }
        }
    }
    Ok(())
}

// ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "sync_store_tests.rs"]
mod tests;
