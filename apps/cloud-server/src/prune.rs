//! Background pruning task for the cloud sync server.
//!
//! Runs on an hourly interval, calling [`Store::archive_stock_movements`]
//! to consolidate delta ledger rows older than 90 days into the archive
//! table (ADR #6 Q4 / P-1 Ledger Retention).
//!
//! Also prunes the `offline_queue` table — deleting items older than
//! 90 days regardless of status (P-1 Retention).

use std::sync::Arc;
use std::time::Duration;

use crate::metrics;
use kasirmu_core::db::Store;
use rusqlite::Connection;
use tokio::sync::Mutex;
use tracing::{error, info};

/// The retention horizon for sync data (P-1): 90 days.
pub(crate) const RETENTION_DAYS: i64 = 90;

/// Does a pull anchor (`since`) predate the retention horizon?
///
/// The pull endpoint can prove a client is current only when it has retained
/// rows to compare against. When the tenant's queue is EMPTY, rows the client
/// would need may already have been pruned, so an anchor older than the
/// horizon cannot be vouched for and must answer `410 anchor_expired`
/// (fail closed). An anchor that is younger than the horizon proves every
/// row it could be missing is still retained, so an empty queue really means
/// "nothing new".
///
/// A non-parseable anchor is treated as expired: the same fail-closed
/// direction, and the wire comparison elsewhere is lexical so a garbage
/// anchor would otherwise sort above every real stamp.
pub(crate) fn anchor_predates_retention(since: &str) -> bool {
    let Ok(anchor) = chrono::DateTime::parse_from_rfc3339(since) else {
        return true;
    };
    let cutoff = chrono::Utc::now() - chrono::Duration::days(RETENTION_DAYS);
    anchor.with_timezone(&chrono::Utc) < cutoff
}
/// Rows deleted per batch, so neither backend holds a long DELETE transaction.
const PRUNE_BATCH_SIZE: i64 = 500;

/// ISO-8601 cutoff timestamp (seconds precision) for the retention horizon.
fn retention_cutoff() -> String {
    let cutoff = chrono::Utc::now() - chrono::Duration::days(RETENTION_DAYS);
    cutoff.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Start the background prune loop on a shared database connection.
///
/// Spawns a `tokio` task that runs every hour. Each cycle:
/// 1. Archives `stock_movements` rows older than 90 days via rollup consolidation.
/// 2. Deletes `offline_queue` rows older than 90 days, regardless of status.
///
/// The task runs independently of the HTTP server and does not block requests.
/// The `DbConnection` type must match the one used by the sync daemon.
pub fn start_prune_loop(db: Arc<Mutex<Connection>>) {
    tokio::spawn(async move {
        info!("prune loop started (interval = 1 hour)");

        // Run immediately on startup so old data doesn't accumulate.
        run_prune_cycle(&db).await;

        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        // The first tick of `interval` fires immediately; skip it since we
        // already ran one cycle above.
        interval.tick().await;

        loop {
            interval.tick().await;
            run_prune_cycle(&db).await;
        }
    });
}

/// Execute a single prune cycle: archive stock movements + delete old offline queue items.
async fn run_prune_cycle(db: &Arc<Mutex<Connection>>) {
    let db = db.clone();

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        let store = Store::new(&conn);

        // Archive old stock movements (ADR #6 Q4).
        let stock_archived = match store.archive_stock_movements(90, 50) {
            Ok(count) => count,
            Err(e) => {
                error!(error = %e, "prune: archive_stock_movements failed");
                0
            }
        };

        // Delete old offline queue items in cursor-based batches
        // (P-1 Retention). This avoids long-running DELETE transactions
        // on large tables and lets incremental_vacuum reclaim space
        // between batches.
        let mut queue_deleted: usize = 0;
        let cutoff_str = retention_cutoff();
        loop {
            // Select up to 500 old IDs in a stable order.
            let mut stmt = match conn.prepare(
                "SELECT id FROM offline_queue
                 WHERE created_at < ?1
                 ORDER BY id
                 LIMIT 500",
            ) {
                Ok(s) => s,
                Err(e) => {
                    error!(error = %e, "prune: failed to prepare batch select");
                    break;
                }
            };

            // `filter_map(|r| r.ok())` silently DROPPED a row whose id could not
            // be read. That row is then never deleted, and worse, the loss is
            // invisible: every other failure in this loop logs and breaks, and
            // the counter at :124-127 is the signal operators are told to watch --
            // a flat `PRUNE_QUEUE_DELETED_TOTAL` means retention is not covering
            // rows, but nothing would say why. A batch that fails entirely also
            // hit the `ids.is_empty()` break below, ending the cycle as though the
            // queue were drained.
            //
            // A cursor that cannot be read is not an empty batch, so it is now an
            // error like every other read failure in this function.
            let ids: Vec<String> =
                match stmt.query_map(rusqlite::params![cutoff_str], |row| row.get(0)) {
                    Ok(rows) => {
                        let mut ids = Vec::new();
                        let mut failed = false;
                        for r in rows {
                            match r {
                                Ok(id) => ids.push(id),
                                Err(e) => {
                                    error!(
                                        error = %e,
                                        "prune: failed to read an offline_queue id; aborting the cycle so the retention backlog is not silently skipped"
                                    );
                                    failed = true;
                                    break;
                                }
                            }
                        }
                        if failed {
                            break;
                        }
                        ids
                    }
                    Err(e) => {
                        error!(error = %e, "prune: failed to query batch");
                        break;
                    }
                };

            if ids.is_empty() {
                break;
            }

            // Delete the batch. The ids are bound as parameters — never
            // interpolated — because they originate from client pushes and
            // must always be treated as data, never SQL. Each DELETE runs
            // in its own implicit transaction, so a failure won't leave a
            // dangling transaction on the shared connection.
            let placeholders = vec!["?"; ids.len()].join(", ");
            let sql = format!("DELETE FROM offline_queue WHERE id IN ({placeholders})");
            let deleted = match conn.execute(&sql, rusqlite::params_from_iter(ids.iter())) {
                Ok(count) => count,
                Err(e) => {
                    error!(error = %e, "prune: batch delete failed");
                    break;
                }
            };

            queue_deleted += deleted;
            // Retention observability (round 123): surface the deleted count
            // on a counter so operators can confirm old rows are being aged
            // out — a flat counter while rows age past the horizon signals
            // the retention path is not covering them.
            metrics::PRUNE_QUEUE_DELETED_TOTAL.inc_by(deleted as f64);

            // Reclaim freed pages (P-1: incremental_vacuum after each batch).
            if let Err(e) = conn.execute_batch("PRAGMA incremental_vacuum(50);") {
                error!(error = %e, "prune: incremental_vacuum failed");
            }

            // Yield briefly between batches to avoid monopolizing CPU thread.
            std::thread::sleep(Duration::from_millis(50));
        }

        (stock_archived, queue_deleted)
    })
    .await;

    match result {
        Ok((stock, queue)) => {
            if stock > 0 || queue > 0 {
                info!(
                    stock_archived = stock,
                    queue_deleted = queue,
                    "prune cycle completed"
                );
            }
        }
        Err(e) => {
            error!(error = %e, "prune spawn_blocking panicked");
        }
    }
}

/// Start the background prune loop on a Postgres pool (Phase 1.5).
///
/// The Postgres loop only applies P-1 offline-queue retention. The
/// `archive_stock_movements` rollup and SQLite's `incremental_vacuum` are
/// SQLite-specific: Postgres reclaims space via autovacuum, and the stock
/// movement rollup has no Postgres port yet (tracked in the plan).
pub fn start_prune_loop_pg(pool: deadpool_postgres::Pool) {
    tokio::spawn(async move {
        info!("prune loop (Postgres) started (interval = 1 hour)");

        // Run immediately on startup so old data doesn't accumulate.
        if let Err(e) = run_prune_cycle_pg(&pool).await {
            error!(error = %e, "prune cycle (Postgres) failed");
        }

        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        interval.tick().await;

        loop {
            interval.tick().await;
            if let Err(e) = run_prune_cycle_pg(&pool).await {
                error!(error = %e, "prune cycle (Postgres) failed");
            }
        }
    });
}

/// Scope the transaction to the dedicated BYPASSRLS discovery role when the
/// session user is a member of it.
///
/// Post-cutover the app connects as `oz_app` (FORCE RLS) and the prune is a
/// global maintenance task that must see and delete rows across ALL tenants.
/// The role already has SELECT, DELETE on offline_queue and sent_reports
/// (granted by the cutover script 2d).
///
/// Both steps fail closed: a membership query that could not run is not
/// "not a member", and a `SET LOCAL ROLE` that was refused is not "unscoped
/// is fine". A failed membership check used to be `.unwrap_or(false)`, so a
/// database fault or missing grant silently ran the sweep unscoped — where
/// RLS hides every row, the prune deletes nothing, and the only symptom is a
/// flat retention counter. Returning `Err` lets the caller log and retry on
/// the next hourly tick instead of pretending the cycle succeeded.
async fn scope_to_discovery_role(
    tx: &tokio_postgres::Transaction<'_>,
    phase: &str,
) -> Result<(), String> {
    let is_discovery_member: bool = tx
        .query_one(
            "SELECT EXISTS(
                SELECT 1 FROM pg_roles r
                JOIN pg_auth_members m ON m.roleid = r.oid
                WHERE r.rolname = 'oz_email_discovery'
                  AND m.member = (SELECT oid FROM pg_roles WHERE rolname = current_user)
             )",
            &[],
        )
        .await
        .map_err(|e| format!("{phase}: membership check failed: {e}"))?
        .get(0);
    if is_discovery_member {
        tx.execute("SET LOCAL ROLE oz_email_discovery", &[])
            .await
            .map_err(|e| format!("{phase}: failed to scope to oz_email_discovery: {e}"))?;
    }
    Ok(())
}

/// Execute a single Postgres prune cycle:
/// 1. delete `offline_queue` rows older than the 90-day horizon in
///    cursor-based batches (P-1 Retention);
/// 2. delete `sent_reports` claims older than the same horizon — the dedup
///    table grows one row per (tenant, period) forever, and a claim is only
///    useful while a crash-recovery retry window could still collide.
///
/// Fails closed: every acquire, membership, scope, select, delete and commit
/// error is returned as `Err`, so the loop can log it and retry on the next
/// tick. Answering `Ok` after a failed step used to make an unscoped or
/// aborted sweep indistinguishable from a successful empty one.
async fn run_prune_cycle_pg(pool: &deadpool_postgres::Pool) -> Result<(), String> {
    let cutoff = retention_cutoff();
    let mut queue_deleted: usize = 0;

    loop {
        let mut client = pool
            .get()
            .await
            .map_err(|e| format!("failed to acquire connection: {e}"))?;

        let tx = client
            .transaction()
            .await
            .map_err(|e| format!("offline_queue: failed to begin transaction: {e}"))?;
        scope_to_discovery_role(&tx, "offline_queue").await?;

        // Select up to 500 old IDs in a stable order — runs inside the
        // transaction scoped to the discovery role, so RLS is bypassed.
        let ids: Vec<String> = tx
            .query(
                "SELECT id FROM offline_queue WHERE created_at < $1 ORDER BY id LIMIT $2",
                &[&cutoff, &PRUNE_BATCH_SIZE],
            )
            .await
            .map_err(|e| format!("offline_queue: failed to select batch: {e}"))?
            .iter()
            .map(|r| r.get(0))
            .collect();

        if ids.is_empty() {
            // Commit the idle transaction so the next iteration (or the
            // sent_reports sweep) starts fresh.
            tx.commit()
                .await
                .map_err(|e| format!("offline_queue: failed to commit idle transaction: {e}"))?;
            break;
        }

        // Delete the batch inside the same transaction.
        let deleted = tx
            .execute("DELETE FROM offline_queue WHERE id = ANY($1)", &[&ids])
            .await
            .map_err(|e| format!("offline_queue: batch delete failed: {e}"))?;

        // Commit the batch and release the role/GUC.
        tx.commit()
            .await
            .map_err(|e| format!("offline_queue: commit failed: {e}"))?;

        queue_deleted += deleted as usize;
        metrics::PRUNE_QUEUE_DELETED_TOTAL.inc_by(deleted as f64);

        // Yield execution briefly between batches to prevent CPU starvation on low-core tiers (e.g. 0.2 vCPU).
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Age out `sent_reports` claims. Single DELETE — the table is small.
    let sent_reports_deleted: usize = {
        let mut client = pool
            .get()
            .await
            .map_err(|e| format!("sent_reports: failed to acquire connection: {e}"))?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| format!("sent_reports: failed to begin transaction: {e}"))?;
        scope_to_discovery_role(&tx, "sent_reports").await?;
        let count = tx
            .execute("DELETE FROM sent_reports WHERE sent_at < $1", &[&cutoff])
            .await
            .map_err(|e| format!("sent_reports: sweep failed: {e}"))?;
        tx.commit()
            .await
            .map_err(|e| format!("sent_reports: commit failed: {e}"))?;
        count as usize
    };
    if sent_reports_deleted > 0 {
        metrics::PRUNE_SENT_REPORTS_DELETED_TOTAL.inc_by(sent_reports_deleted as f64);
    }

    if queue_deleted > 0 || sent_reports_deleted > 0 {
        info!(
            queue_deleted = queue_deleted,
            sent_reports_deleted = sent_reports_deleted,
            "prune cycle (Postgres) completed"
        );
    }
    Ok(())
}
#[cfg(test)]
#[path = "prune_tests.rs"]
mod tests;
