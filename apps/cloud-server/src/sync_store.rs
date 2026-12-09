/*
last audited 25-07-26 by RSA-Agent (cloud-server slice B: sync_store verified)
crate: cloud-server | status: SAFE | lint: CLEAN
findings: all queue reads tenant-scoped in SQL (WHERE tenant_id = ?1); push per-item outcomes with duplicate detection; CS-3 FIXED — the SQLite push_batch arm now runs in one transaction. PERF 2026-09: push_batch multi-row fast path — INSERT … ON CONFLICT (id) DO NOTHING RETURNING id in MULTIROW_CHUNK-sized statements (PG + SQLite), falling back to the per-item SAVEPOINT loop only when a non-unique data error aborts the statement; per-item outcomes preserved via returned-id multiset consumed in input order
next: none | perf: push_batch multi-row fast path collapses N round trips into ~ceil(N/500); O-H10 conflict detection runs ONCE per page (one transaction, one GUC set, one chunked ANY/IN read, one chunked upsert) instead of once per item with three helpers each paying their own checkout — see sync_store/conflicts.rs
*/
//! Sync data-store abstraction for the cloud server's sync function.
//!
//! This is the foundation of Phase 1.2 in
//! `docs/records/audits/2026-08-15-unify-auth-and-sync.md`: the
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
use pg::{
    pg_pull_items, pg_push_batch_multirow, pg_snapshot_products, pg_snapshot_tax_rates,
    pg_snapshot_users,
};
use platform_sync::transport::PushOutcome;
use sqlite::{
    sqlite_pull_items, sqlite_push_batch_multirow, sqlite_snapshot_products,
    sqlite_snapshot_tax_rates, sqlite_snapshot_users,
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
/// (`58`), or PostgreSQL hit an internal error (`XX`). A row that was never
/// examined cannot have been refused.
///
/// Deliberately ABSENT: class `23` (integrity constraint violation) and `P0`
/// (`RAISE EXCEPTION` from a trigger), which are the two shapes that are a
/// verdict on the row itself. See [`pg_error_is_store_failure`] for why the
/// difference decides whether a queued sale can ever be pushed again.
const PG_STORE_FAILURE_CLASSES: [&str; 7] = ["08", "25", "40", "53", "57", "58", "XX"];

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
/// borrower's tenant once RLS is FORCEd (see `scripts/rls-cutover.sql`).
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
    pub async fn push_batch(
        &self,
        items: &[OfflineQueueItem],
        tenant_id: &str,
    ) -> Result<Vec<PushOutcome>, String> {
        let status = OfflineQueueStatus::Pending.as_stored_str();
        if items.is_empty() {
            return Ok(Vec::new());
        }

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
                         last_error, created_at, synced_at, tenant_id, origin_terminal_id, sale_id)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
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
                        ],
                    ) {
                        Ok(_) => PushOutcome::Accepted,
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
                    ];
                    let outcome = match tx
                        .query_opt(
                            "INSERT INTO offline_queue (id, action, payload, status, retry_count, \
                         last_error, created_at, synced_at, tenant_id, origin_terminal_id, sale_id)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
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
                            let _ = tx.execute(&format!("RELEASE SAVEPOINT {sp}"), &[]).await;
                            PushOutcome::Accepted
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
        match self {
            Self::Sqlite(conn) => {
                let conn = conn.lock().await;
                let products = sqlite_snapshot_products(&conn, tenant_id)?;
                let tax_rates = sqlite_snapshot_tax_rates(&conn, tenant_id)?;
                let users = sqlite_snapshot_users(&conn, tenant_id)?;
                Ok((products, tax_rates, users))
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
                Ok((products, tax_rates, users))
            }
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "sync_store_tests.rs"]
mod tests;
