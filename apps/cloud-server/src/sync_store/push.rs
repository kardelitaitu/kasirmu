//! Per-backend push execution for [`super::SyncStore::push_batch`].
//!
//! Split out of `sync_store.rs` so the orchestrator (empty-page check,
//! restamp, conflict detection, backend dispatch) and each backend's
//! write path are separate, individually reviewable functions: the
//! multi-row fast path first, then the per-item fallback loop that
//! preserves one outcome per item when a statement aborts.
//!
//! The outcome contract is unchanged and load-bearing — see
//! [`super::pg_error_is_store_failure`] for why a store failure must
//! surface as `Err` (handler answers 500, the terminal keeps every row
//! pending) while a row verdict is a terminal per-item `Rejected`.

use deadpool_postgres::Pool;
use kasirmu_core::offline::OfflineQueueItem;
use platform_sync::transport::PushOutcome;
use rusqlite::{Connection, params};

use super::pg::{PgDispatchError, dispatch_location_pg, pg_push_batch_multirow};
use super::sqlite::{dispatch_location_sqlite, sqlite_push_batch_multirow};
use super::{pg_error_is_store_failure, sqlite_error_is_row_verdict};

/// The terminal rejection both backends report for an id that is
/// already stored. The prefix is the contract the terminal matches on
/// to tell a duplicate apart from a row verdict.
fn duplicate_outcome(item: &OfflineQueueItem) -> PushOutcome {
    PushOutcome::Rejected {
        reason: format!(
            "{} {}",
            kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX,
            item.id
        ),
    }
}

/// Persist a batch on SQLite in one transaction.
///
/// Fast path: multi-row INSERT … ON CONFLICT DO NOTHING RETURNING id,
/// chunked to stay under the parameter cap. Only when a non-unique
/// data error (trigger / CHECK / NOT NULL) aborts the multi-row
/// statement does it fall back to the per-item loop, preserving
/// per-item outcomes exactly: UNIQUE failures roll back only their
/// own statement in SQLite, so siblings are unaffected.
pub(super) fn sqlite_push_batch(
    conn: &Connection,
    items: &[OfflineQueueItem],
    status: &str,
    tenant_id: &str,
) -> Result<Vec<PushOutcome>, String> {
    if let Ok(outcomes) = sqlite_push_batch_multirow(conn, items, status, tenant_id) {
        return Ok(outcomes);
    }
    // Fallback: CS-3 single-transaction per-item loop.
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let mut results = Vec::with_capacity(items.len());
    for item in items {
        results.push(sqlite_push_one(&tx, item, status, tenant_id)?);
    }
    // The write path must COMMIT (drop would roll back the inserts).
    tx.commit().map_err(|e| e.to_string())?;
    Ok(results)
}

/// One item of the SQLite fallback loop. `Err` is reserved for a store
/// failure that examined no row; every verdict on the row itself is a
/// per-item outcome.
fn sqlite_push_one(
    tx: &rusqlite::Transaction<'_>,
    item: &OfflineQueueItem,
    status: &str,
    tenant_id: &str,
) -> Result<PushOutcome, String> {
    match tx.execute(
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
        Ok(_) => sqlite_materialize_outcome(tx, item, tenant_id),
        Err(e) if e.to_string().contains("UNIQUE") => Ok(duplicate_outcome(item)),
        // Remaining row verdict: a row this store examined and refused
        // (a future CHECK / NOT NULL / trigger — the duplicate case is
        // already handled above).
        Err(e) if sqlite_error_is_row_verdict(&e) => Ok(PushOutcome::Rejected {
            reason: format!("database error: {e}"),
        }),
        // The store itself failed (busy / locked / read-only / full /
        // I/O). No row was examined, so no item earned a verdict:
        // abort the page so the handler answers 500 and the client
        // keeps every row pending for the next retry cycle. See
        // `sqlite_error_is_row_verdict`.
        Err(e) => Err(format!("offline_queue insert aborted: {e}")),
    }
}

/// Materialize an Accepted SQLite item's location payload in the same
/// transaction. A row-verdict failure removes the just-queued row
/// again (the item earned a terminal Rejected, so it must not relay);
/// a store failure aborts the page as `Err`.
fn sqlite_materialize_outcome(
    tx: &rusqlite::Transaction<'_>,
    item: &OfflineQueueItem,
    tenant_id: &str,
) -> Result<PushOutcome, String> {
    match dispatch_location_sqlite(tx, tenant_id, item) {
        Ok(()) => Ok(PushOutcome::Accepted),
        Err(e) if sqlite_error_is_row_verdict(&e) => {
            let _ = tx.execute(
                "DELETE FROM offline_queue WHERE id = ?1 AND tenant_id = ?2",
                params![item.id, tenant_id],
            );
            Ok(PushOutcome::Rejected {
                reason: format!("database error: {e}"),
            })
        }
        Err(e) => Err(format!("location materialize aborted: {e}")),
    }
}

/// Persist a batch on Postgres in one transaction: one pool
/// acquisition, one `oz.tenant_id` GUC, one COMMIT.
///
/// Fast path: multi-row INSERT … ON CONFLICT DO NOTHING RETURNING id,
/// chunked. Only when a non-unique data error (trigger / CHECK / NOT
/// NULL) aborts the multi-row statement does it fall back to the
/// SAVEPOINT-per-item loop, preserving per-item outcomes exactly.
pub(super) async fn pg_push_batch(
    pool: &Pool,
    items: &[OfflineQueueItem],
    status: &str,
    tenant_id: &str,
) -> Result<Vec<PushOutcome>, String> {
    if let Ok(outcomes) = pg_push_batch_multirow(pool, items, status, tenant_id).await {
        return Ok(outcomes);
    }
    // Fallback: SAVEPOINT-per-item loop (see `pg_push_one`).
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| e.to_string())?;
    let mut results = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        results.push(pg_push_one(&tx, i, item, status, tenant_id).await?);
    }
    // The write path must COMMIT (drop would roll back the inserts).
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(results)
}

/// One item of the Postgres fallback loop, inside its own SAVEPOINT so
/// a non-unique data error (trigger, CHECK, NOT NULL) rolls back only
/// that item, NOT the whole batch. Without the SAVEPOINT, ANY
/// statement failure would abort the whole transaction ("current
/// transaction is aborted") and the COMMIT would fail — silently
/// losing the valid items. The SAVEPOINT is released on success
/// (Accepted / Rejected-dup) or rolled back on a true error.
async fn pg_push_one(
    tx: &deadpool_postgres::Transaction<'_>,
    index: usize,
    item: &OfflineQueueItem,
    status: &str,
    tenant_id: &str,
) -> Result<PushOutcome, String> {
    let sp = format!("push_item_{index}");
    if let Err(e) = tx.execute(&format!("SAVEPOINT {sp}"), &[]).await {
        rollback_savepoint(tx, &sp).await;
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
    match tx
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
        // A returned row means the INSERT landed (Accepted); zero rows
        // means the id already existed (Rejected). `DO NOTHING` keeps
        // the transaction alive either way — release the SAVEPOINT in
        // both cases.
        Ok(Some(_)) => pg_materialize_outcome(tx, &sp, item, tenant_id).await,
        Ok(None) => {
            release_savepoint(tx, &sp).await;
            Ok(duplicate_outcome(item))
        }
        Err(e) => {
            // A non-unique error (trigger, CHECK, NOT NULL) aborts the
            // transaction — roll back to the SAVEPOINT so the rest of
            // the batch survives.
            rollback_savepoint(tx, &sp).await;
            // A store failure (serialization, statement timeout,
            // dropped connection, disk full) is not a verdict on THIS
            // row: abort the page so the handler answers 500 and the
            // client keeps every item pending. See
            // `pg_error_is_store_failure`.
            if pg_error_is_store_failure(&e) {
                return Err(format!(
                    "offline_queue insert aborted: {}",
                    pg_db_reason(&e)
                ));
            }
            Ok(PushOutcome::Rejected {
                reason: format!("database error: {}", pg_db_reason(&e)),
            })
        }
    }
}

/// Materialize an Accepted Postgres item's location payload inside
/// the same SAVEPOINT, so a failure rolls back queue row and cloud
/// copy together and classifies like any other per-item error.
async fn pg_materialize_outcome(
    tx: &deadpool_postgres::Transaction<'_>,
    sp: &str,
    item: &OfflineQueueItem,
    tenant_id: &str,
) -> Result<PushOutcome, String> {
    match dispatch_location_pg(tx, tenant_id, item).await {
        Ok(()) => {
            release_savepoint(tx, sp).await;
            Ok(PushOutcome::Accepted)
        }
        Err(PgDispatchError::Malformed(reason)) => {
            rollback_savepoint(tx, sp).await;
            Ok(PushOutcome::Rejected { reason })
        }
        Err(PgDispatchError::Db(e)) => {
            rollback_savepoint(tx, sp).await;
            if pg_error_is_store_failure(&e) {
                return Err(format!(
                    "location materialize aborted: {}",
                    pg_db_reason(&e)
                ));
            }
            Ok(PushOutcome::Rejected {
                reason: format!("database error: {}", pg_db_reason(&e)),
            })
        }
    }
}

/// The REAL db message, not the generic tokio-postgres error kind
/// (whose Display is just "db error").
fn pg_db_reason(e: &tokio_postgres::Error) -> String {
    e.as_db_error()
        .map(|d| d.message().to_owned())
        .unwrap_or_else(|| e.to_string())
}

async fn release_savepoint(tx: &deadpool_postgres::Transaction<'_>, sp: &str) {
    let _ = tx.execute(&format!("RELEASE SAVEPOINT {sp}"), &[]).await;
}

async fn rollback_savepoint(tx: &deadpool_postgres::Transaction<'_>, sp: &str) {
    let _ = tx
        .execute(&format!("ROLLBACK TO SAVEPOINT {sp}"), &[])
        .await;
}
