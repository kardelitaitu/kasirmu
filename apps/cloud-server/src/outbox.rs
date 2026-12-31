/*
last audited 2026-09-02 by Architecture Team
crate: cloud-server | status: PROPOSED | lint: CLEAN
findings: D7 — transactional outbox for async email/webhook delivery
next: none
DONE 2026-10-04: the email report sender enqueues into the outbox
(email.rs:168, ADR #43 D7) and a PG variant exists (enqueue_pg at
outbox.rs:101, start_drainer_pg at outbox.rs:376).
*/

//! Transactional outbox for async delivery (ADR #43 D7).
//!
//! The outbox table holds delivery tasks that are written in the same
//! transaction as the source event.  A background drainer polls for due
//! entries, dispatches them to a topic-specific handler, and records the
//! outcome (success, retry with exponential backoff, or dead-letter).
//!
//! # Topics
//!
//! - `email_report` — scheduled email report delivery (SMTP via lettre).
//!   The handler reads SMTP config from the store at delivery time.
//! - `webhook` — outbound HTTP POST (placeholder for future use).
//!
//! # Lifecycle
//!
//! pending → delivering → delivered
//!                    → failed → (retry: backoff + pending)
//!                    → dead_letter (after max_attempts)
//!
//! A `delivering` row carries a lease (`next_attempt_at` = claim deadline).
//! A claim whose lease expires without an outcome — the process died between
//! the claim and the status update, which every redeploy can do — is
//! reclaimed by the next drain cycle as one more attempt (OUTBOX-01).

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use deadpool_postgres::Pool;
use rusqlite::params;
use tokio::sync::Mutex;
use uuid::Uuid;

/// A boxed future returned by an outbox delivery handler.
pub type DeliverFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// Shared SQLite connection handle used by the outbox.
pub type SharedSqliteConn = Arc<Mutex<rusqlite::Connection>>;

/// Maximum number of delivery attempts before dead-lettering.
#[allow(dead_code)]
const DEFAULT_MAX_ATTEMPTS: i64 = 5;

/// Base backoff: 2^n minutes (first retry ≈ 2 min, then 4, 8, 16, 32…).
const BACKOFF_BASE_SECS: u64 = 120; // 2 minutes

/// Absolute cap on backoff (1 hour).
const BACKOFF_CAP_SECS: u64 = 3600;

/// How long a `delivering` claim stays authoritative before another drain
/// cycle may reclaim it.
///
/// A claim is written as `status = 'delivering'` with `next_attempt_at` set to
/// this deadline. If the process dies between the claim and the outcome
/// UPDATE (a redeploy kills the task at its await point, a panic unwinds it),
/// nothing else would ever look at the row again: the claim predicate selects
/// `pending` only, and no admin route lists outbox rows. The lease is what
/// makes a claim recoverable, so it must be longer than any delivery can
/// plausibly take (both the SMTP transport and the webhook client time out
/// well under it).
const DELIVERY_LEASE_SECS: i64 = 600;

/// Requeue rows whose delivery lease expired without an outcome (OUTBOX-01).
///
/// `delivering` is a CLAIM, not a terminal state. A row that reached
/// `delivering` and then lost its process is still owed a delivery, so the
/// attempt is counted and the row returns to `pending` — or to `dead_letter`
/// when that attempt was its last, so a handler that kills the process cannot
/// loop forever. The two backends differ only in their placeholder syntax.
const RECLAIM_STALE_CLAIMS_SQL: &str = "UPDATE outbox SET \
     status = CASE WHEN attempts + 1 >= max_attempts THEN 'dead_letter' ELSE 'pending' END, \
     attempts = attempts + 1, \
     next_attempt_at = ?1, \
     last_error = 'delivery lease expired before an outcome was recorded' \
     WHERE status = 'delivering' AND next_attempt_at <= ?1";

/// [`RECLAIM_STALE_CLAIMS_SQL`] for the Postgres arm.
const RECLAIM_STALE_CLAIMS_PG_SQL: &str = "UPDATE outbox SET \
     status = CASE WHEN attempts + 1 >= max_attempts THEN 'dead_letter' ELSE 'pending' END, \
     attempts = attempts + 1, \
     next_attempt_at = $1, \
     last_error = 'delivery lease expired before an outcome was recorded' \
     WHERE status = 'delivering' AND next_attempt_at <= $1";

/// How often the drainer polls for due entries.
const DRAIN_INTERVAL: Duration = Duration::from_secs(30);

/// How many entries to claim in one drain cycle.
const DRAIN_BATCH_SIZE: i64 = 10;

/// A single outbox entry.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct OutboxEntry {
    pub id: String,
    pub topic: String,
    pub payload: String,
    pub status: String,
    pub max_attempts: i64,
    pub attempts: i64,
    pub next_attempt_at: String,
    pub created_at: String,
    pub last_error: Option<String>,
}

// ── Enqueue ─────────────────────────────────────────────────────────

/// Enqueue a delivery task (SQLite backend).
///
/// The caller is responsible for the transaction — the INSERT runs inside
/// whichever transaction `conn` is currently in.
pub fn enqueue_sqlite(
    conn: &rusqlite::Connection,
    topic: &str,
    payload: &str,
    max_attempts: i64,
    priority: i64,
) -> Result<String, String> {
    let id = Uuid::now_v7().to_string();
    let now = now_rfc3339();
    conn.execute(
        "INSERT INTO outbox (id, topic, payload, status, priority, max_attempts, attempts, \
         next_attempt_at, created_at) \
         VALUES (?1, ?2, ?3, 'pending', ?4, ?5, 0, ?6, ?6)",
        params![id, topic, payload, priority, max_attempts, now],
    )
    .map_err(|e| format!("outbox enqueue failed: {e}"))?;
    Ok(id)
}

/// Enqueue a delivery task (PostgreSQL backend).
#[allow(dead_code)]
pub async fn enqueue_pg(
    tx: &tokio_postgres::Transaction<'_>,
    topic: &str,
    payload: &str,
    max_attempts: i64,
    priority: i64,
) -> Result<String, String> {
    let id = Uuid::now_v7().to_string();
    let now = now_rfc3339();
    tx.execute(
        "INSERT INTO outbox (id, topic, payload, status, priority, max_attempts, attempts, \
         next_attempt_at, created_at) \
         VALUES ($1, $2, $3, 'pending', $4, $5, 0, $6, $6)",
        &[&id, &topic, &payload, &priority, &max_attempts, &now],
    )
    .await
    .map_err(|e| format!("outbox enqueue failed: {e}"))?;
    Ok(id)
}

// ── Drain ───────────────────────────────────────────────────────────

/// Run one drain cycle on a SQLite backend.
///
/// Claims up to [`DRAIN_BATCH_SIZE`] due entries, delivers each via
/// `deliver_fn(conn, topic, payload)` (async), and updates the status.
///
/// Returns the number of entries processed.
pub async fn drain_sqlite(
    conn: &SharedSqliteConn,
    deliver_fn: &(dyn Fn(SharedSqliteConn, &str, &str) -> DeliverFuture + Send + Sync),
) -> Result<usize, String> {
    let entries = claim_due_entries_sqlite(conn).await?;
    let mut processed = 0;
    for (index, entry) in entries.iter().enumerate() {
        let result = deliver_fn(conn.clone(), &entry.topic, &entry.payload).await;
        if let Err(e) = record_delivery_outcome_sqlite(conn, entry, result).await {
            // The attempted row's outcome is unknown, so its lease
            // governs it. The rows after it were claimed but never
            // attempted: hand them back to `pending` now instead of
            // stranding them in `delivering` until lease expiry --
            // a persistently failing head row would otherwise starve
            // the whole batch cycle after cycle.
            release_unattempted_claims_sqlite(conn, &entries[index + 1..]).await;
            return Err(e);
        }
        processed += 1;
    }
    refresh_dead_letter_gauge(conn).await;
    Ok(processed)
}

/// Claim up to [`DRAIN_BATCH_SIZE`] due entries for one [`drain_sqlite`]
/// cycle, atomically, as `delivering` (C19).
async fn claim_due_entries_sqlite(conn: &SharedSqliteConn) -> Result<Vec<OutboxEntry>, String> {
    // ── CLAIM, atomically, as `delivering` (C19) ─────────────────────────
    // The SELECT and the claim are ONE transaction so a concurrent drainer
    // cannot see a row this cycle has taken. Before this, the read left the
    // row `pending` and the connection was released across `deliver_fn`, so
    // two drains overlapping in that window both selected the SAME row and
    // both delivered it -- the duplicate send the `delivering` state exists
    // to prevent. `drain_pg` has always been safe here via `FOR UPDATE SKIP
    // LOCKED`; this arms the SQLite backend with the state the module doc
    // already promised (`pending -> delivering -> delivered`).
    //
    // The UPDATE is driven by the same predicate as the SELECT and its
    // `rows_affected` bounds the batch: a row another drainer claimed between
    // the two statements is simply not ours, so it is not counted and not
    // delivered. `changes()` after the loop is the honest batch size.
    let entries = {
        let mut db = conn.lock().await;
        let now = now_rfc3339();
        let tx = db
            .transaction()
            .map_err(|e| format!("outbox drain claim tx failed: {e}"))?;
        // OUTBOX-01: give back any claim whose lease expired. This runs
        // inside the same transaction as the claim below, so a row reclaimed
        // here is immediately eligible in this very cycle.
        let reclaimed = tx
            .execute(RECLAIM_STALE_CLAIMS_SQL, params![now])
            .map_err(|e| format!("outbox drain reclaim failed: {e}"))?;
        if reclaimed > 0 {
            tracing::warn!(
                reclaimed,
                "reclaimed outbox rows whose delivery lease expired without an outcome"
            );
        }
        let ids: Vec<String> = {
            let mut stmt = tx
                .prepare(
                    "SELECT id FROM outbox WHERE status = 'pending' \
                     AND next_attempt_at <= ?1 \
                     ORDER BY priority DESC, next_attempt_at ASC LIMIT ?2",
                )
                .map_err(|e| format!("outbox drain prepare failed: {e}"))?;
            let rows = stmt
                .query_map(params![now, DRAIN_BATCH_SIZE], |row| {
                    row.get::<_, String>(0)
                })
                .map_err(|e| format!("outbox drain query failed: {e}"))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row.map_err(|e| format!("outbox drain row decode: {e}"))?);
            }
            ids
        };

        // Claim each id by a compare-and-set on `pending`, so only the drainer
        // that actually flipped the row proceeds to deliver it. The claim also
        // stamps the lease deadline, which is what makes it reclaimable after a
        // crash (OUTBOX-01).
        let lease = lease_deadline(DELIVERY_LEASE_SECS);
        let mut entries = Vec::new();
        for id in &ids {
            let claimed = tx
                .execute(
                    "UPDATE outbox SET status = 'delivering', next_attempt_at = ?2 \
                     WHERE id = ?1 AND status = 'pending'",
                    params![id, lease],
                )
                .map_err(|e| format!("outbox drain claim failed: {e}"))?;
            if claimed == 0 {
                continue;
            }
            let entry = tx
                .query_row(
                    "SELECT id, topic, payload, status, max_attempts, attempts, \
                     next_attempt_at, created_at, last_error \
                     FROM outbox WHERE id = ?1",
                    params![id],
                    |row| {
                        Ok(OutboxEntry {
                            id: row.get(0)?,
                            topic: row.get(1)?,
                            payload: row.get(2)?,
                            status: row.get(3)?,
                            max_attempts: row.get(4)?,
                            attempts: row.get(5)?,
                            next_attempt_at: row.get(6)?,
                            created_at: row.get(7)?,
                            last_error: row.get(8)?,
                        })
                    },
                )
                .map_err(|e| format!("outbox drain claim read failed: {e}"))?;
            entries.push(entry);
        }
        tx.commit()
            .map_err(|e| format!("outbox drain claim commit failed: {e}"))?;
        entries
    };
    Ok(entries)
}

/// Record one delivery outcome for [`drain_sqlite`]: delivered, retry with
/// backoff, or dead-letter once the attempt budget is spent.
async fn record_delivery_outcome_sqlite(
    conn: &SharedSqliteConn,
    entry: &OutboxEntry,
    result: Result<(), String>,
) -> Result<(), String> {
    let db = conn.lock().await;
    if let Err(e) = result {
        let new_attempts = entry.attempts + 1;
        let dead = new_attempts >= entry.max_attempts;
        let next_at = if dead {
            now_rfc3339()
        } else {
            backoff_deadline(new_attempts as u64)
        };
        // Guarded on the claim this outcome belongs to: `delivering` at
        // the attempts count the claim read. If the lease expired
        // mid-delivery (paused process, stepped clock, hung handler) a
        // newer claim has already counted this attempt and recorded
        // its own outcome; this stale outcome must not overwrite it --
        // a stale failure resurrecting a delivered row re-sends the
        // webhook/email, a stale success erases a dead-letter.
        let recorded = db
            .execute(
                "UPDATE outbox SET status = ?1, attempts = ?2, next_attempt_at = ?3, \
                 last_error = ?4 WHERE id = ?5 AND status = 'delivering' \
                 AND attempts = ?6",
                params![
                    if dead { "dead_letter" } else { "pending" },
                    new_attempts,
                    next_at,
                    e,
                    entry.id,
                    entry.attempts
                ],
            )
            .map_err(|e| format!("outbox update failed: {e}"))?;
        if recorded == 0 {
            tracing::warn!(
                entry_id = %entry.id,
                topic = %entry.topic,
                "stale outbox delivery outcome discarded; a newer claim owns the row"
            );
            return Ok(());
        }
        if dead {
            // A dead letter will NEVER be delivered and no admin route lists
            // outbox rows: this line and the metrics are the only signal.
            crate::metrics::OUTBOX_DEAD_LETTERED_TOTAL
                .with_label_values(&[&entry.topic])
                .inc();
            tracing::error!(
                entry_id = %entry.id,
                topic = %entry.topic,
                attempts = new_attempts,
                last_error = %e,
                "outbox entry dead-lettered after exhausting its delivery attempts"
            );
        }
    } else {
        // Same claim guard as the failure arm above.
        let recorded = db
            .execute(
                "UPDATE outbox SET status = 'delivered', attempts = ?1, last_error = NULL \
                 WHERE id = ?2 AND status = 'delivering' AND attempts = ?3",
                params![entry.attempts + 1, entry.id, entry.attempts],
            )
            .map_err(|e| format!("outbox deliver update failed: {e}"))?;
        if recorded == 0 {
            tracing::warn!(
                entry_id = %entry.id,
                topic = %entry.topic,
                "stale outbox delivery outcome discarded; a newer claim owns the row"
            );
        }
    }
    Ok(())
}

/// Hand claimed-but-unattempted rows back to `pending`, due
/// immediately, without consuming an attempt. Guarded on the claim
/// (`delivering` at the attempts count the claim read) so a row a
/// newer claim already owns is never touched. Best effort: if the
/// release write itself fails, the lease remains the fallback and
/// the original outcome error is what the caller returns.
async fn release_unattempted_claims_sqlite(conn: &SharedSqliteConn, entries: &[OutboxEntry]) {
    if entries.is_empty() {
        return;
    }
    let db = conn.lock().await;
    let now = now_rfc3339();
    for entry in entries {
        match db.execute(
            "UPDATE outbox SET status = 'pending', next_attempt_at = ?1 \
             WHERE id = ?2 AND status = 'delivering' AND attempts = ?3",
            params![now, entry.id, entry.attempts],
        ) {
            Ok(0) => tracing::warn!(
                entry_id = %entry.id,
                topic = %entry.topic,
                "unattempted outbox claim not released; a newer claim owns the row"
            ),
            Ok(_) => {}
            Err(e) => tracing::warn!(
                entry_id = %entry.id,
                topic = %entry.topic,
                error = %e,
                "failed to release unattempted outbox claim; its lease is the fallback"
            ),
        }
    }
}

/// [`release_unattempted_claims_sqlite`] for the Postgres arm.
async fn release_unattempted_claims_pg(
    client: &deadpool_postgres::Client,
    entries: &[OutboxEntry],
) {
    if entries.is_empty() {
        return;
    }
    let now = now_rfc3339();
    for entry in entries {
        match client
            .execute(
                "UPDATE outbox SET status = 'pending', next_attempt_at = $1 \
                 WHERE id = $2 AND status = 'delivering' AND attempts = $3",
                &[&now, &entry.id, &entry.attempts],
            )
            .await
        {
            Ok(0) => tracing::warn!(
                entry_id = %entry.id,
                topic = %entry.topic,
                "unattempted outbox claim not released; a newer claim owns the row"
            ),
            Ok(_) => {}
            Err(e) => tracing::warn!(
                entry_id = %entry.id,
                topic = %entry.topic,
                error = %e,
                "failed to release unattempted outbox claim; its lease is the fallback"
            ),
        }
    }
}

/// Record the standing dead-letter backlog as a gauge (all topics).
///
/// Best effort: a metrics read must never fail a drain cycle.
async fn refresh_dead_letter_gauge(conn: &SharedSqliteConn) {
    let db = conn.lock().await;
    if let Ok(count) = db.query_row(
        "SELECT COUNT(*) FROM outbox WHERE status = 'dead_letter'",
        [],
        |row| row.get::<_, i64>(0),
    ) {
        crate::metrics::OUTBOX_DEAD_LETTER_ROWS.set(count);
    }
}

/// Start the background outbox drainer for SQLite.
///
/// Spawns a tokio task that polls the outbox every [`DRAIN_INTERVAL`] and
/// dispatches entries via `deliver_fn`.
pub fn start_drainer_sqlite(
    conn: SharedSqliteConn,
    deliver_fn: &'static (dyn Fn(SharedSqliteConn, &str, &str) -> DeliverFuture + Send + Sync),
) {
    tokio::spawn(async move {
        tracing::info!(
            "Outbox drainer started (SQLite, interval: {:?})",
            DRAIN_INTERVAL
        );
        loop {
            tokio::time::sleep(DRAIN_INTERVAL).await;
            if let Err(e) = drain_sqlite(&conn, deliver_fn).await {
                tracing::error!("Outbox drain cycle failed: {e}");
            }
        }
    });
}

/// Run one drain cycle on a PostgreSQL backend.
///
/// Claims up to [`DRAIN_BATCH_SIZE`] due entries with `FOR UPDATE SKIP
/// LOCKED` so concurrent instances never double-claim the same row, then
/// delivers each via `deliver_fn(pool, topic, payload)` (async).
///
/// Returns the number of entries processed.
#[allow(dead_code)]
pub async fn drain_pg(
    pool: &Pool,
    deliver_fn: &(dyn Fn(Pool, &str, &str) -> DeliverFuture + Send + Sync),
) -> Result<usize, String> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| format!("outbox drain pool get: {e}"))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| format!("outbox drain tx: {e}"))?;
    let now = now_rfc3339();

    // OUTBOX-01: reclaim claims whose lease expired without an outcome, so a
    // row stranded by a killed process is retried (or dead-lettered) instead
    // of sitting in `delivering` forever.
    let reclaimed = tx
        .execute(RECLAIM_STALE_CLAIMS_PG_SQL, &[&now])
        .await
        .map_err(|e| format!("outbox drain reclaim failed: {e}"))?;
    if reclaimed > 0 {
        tracing::warn!(
            reclaimed,
            "reclaimed outbox rows whose delivery lease expired without an outcome"
        );
    }

    // Select due entries, locking them for this transaction. SKIP LOCKED
    // makes the selection safe across instances.
    let rows = tx
        .query(
            "SELECT id, topic, payload, status, max_attempts, attempts, next_attempt_at, \
             created_at, last_error FROM outbox \
             WHERE status = 'pending' AND next_attempt_at <= $1 \
             ORDER BY priority DESC, next_attempt_at ASC LIMIT $2 \
             FOR UPDATE SKIP LOCKED",
            &[&now, &DRAIN_BATCH_SIZE],
        )
        .await
        .map_err(|e| format!("outbox drain claim failed: {e}"))?;

    let entries: Vec<OutboxEntry> = rows
        .iter()
        .map(|row| OutboxEntry {
            id: row.get("id"),
            topic: row.get("topic"),
            payload: row.get("payload"),
            status: row.get("status"),
            max_attempts: row.get("max_attempts"),
            attempts: row.get("attempts"),
            next_attempt_at: row.get("next_attempt_at"),
            created_at: row.get("created_at"),
            last_error: row.get("last_error"),
        })
        .collect();
    let count = entries.len();

    // OUTBOX-01: the claim has to OUTLIVE this transaction. `FOR UPDATE SKIP
    // LOCKED` holds these rows only until the commit below, so committing
    // without flipping the status left them `pending` and a second instance
    // could select and deliver the same row while this one was still sending.
    // Mark every selected row `delivering` with a lease before the locks are
    // released: the state the SQLite arm writes and the one the module doc
    // promises (`pending -> delivering -> delivered`).
    let lease = lease_deadline(DELIVERY_LEASE_SECS);
    for entry in &entries {
        tx.execute(
            "UPDATE outbox SET status = 'delivering', next_attempt_at = $1 WHERE id = $2",
            &[&lease, &entry.id],
        )
        .await
        .map_err(|e| format!("outbox drain claim mark failed: {e}"))?;
    }

    // Commit the claim transaction before delivering, so the claim is durable
    // but the SMTP/HTTP work does not hold a DB transaction.
    tx.commit()
        .await
        .map_err(|e| format!("outbox drain commit: {e}"))?;

    for (index, entry) in entries.iter().enumerate() {
        let result = deliver_fn(pool.clone(), &entry.topic, &entry.payload).await;
        let client = pool
            .get()
            .await
            .map_err(|e| format!("outbox update pool get: {e}"))?;
        if let Err(e) = result {
            let new_attempts = entry.attempts + 1;
            let dead = new_attempts >= entry.max_attempts;
            let next_at = if dead {
                now_rfc3339()
            } else {
                backoff_deadline(new_attempts as u64)
            };
            // Claim guard, as in the SQLite arm: a delivery that
            // outlived its lease must not overwrite the outcome the
            // newer claim recorded.
            let recorded = client
                .execute(
                    "UPDATE outbox SET status = $1, attempts = $2, next_attempt_at = $3, \
                     last_error = $4 WHERE id = $5 AND status = 'delivering' \
                     AND attempts = $6",
                    &[
                        &(if dead { "dead_letter" } else { "pending" }),
                        &new_attempts,
                        &next_at,
                        &e,
                        &entry.id,
                        &entry.attempts,
                    ],
                )
                .await
                .map_err(|e| format!("outbox update failed: {e}"));
            let recorded = match recorded {
                Ok(recorded) => recorded,
                Err(e) => {
                    release_unattempted_claims_pg(&client, &entries[index + 1..]).await;
                    return Err(e);
                }
            };
            if recorded == 0 {
                tracing::warn!(
                    entry_id = %entry.id,
                    topic = %entry.topic,
                    "stale outbox delivery outcome discarded; a newer claim owns the row"
                );
                continue;
            }
            if dead {
                crate::metrics::OUTBOX_DEAD_LETTERED_TOTAL
                    .with_label_values(&[&entry.topic])
                    .inc();
                tracing::error!(
                    entry_id = %entry.id,
                    topic = %entry.topic,
                    attempts = new_attempts,
                    last_error = %e,
                    "outbox entry dead-lettered after exhausting its delivery attempts"
                );
            }
        } else {
            let recorded = client
                .execute(
                    "UPDATE outbox SET status = 'delivered', attempts = $1, last_error = NULL \
                     WHERE id = $2 AND status = 'delivering' AND attempts = $3",
                    &[&(entry.attempts + 1), &entry.id, &entry.attempts],
                )
                .await
                .map_err(|e| format!("outbox deliver update failed: {e}"));
            let recorded = match recorded {
                Ok(recorded) => recorded,
                Err(e) => {
                    release_unattempted_claims_pg(&client, &entries[index + 1..]).await;
                    return Err(e);
                }
            };
            if recorded == 0 {
                tracing::warn!(
                    entry_id = %entry.id,
                    topic = %entry.topic,
                    "stale outbox delivery outcome discarded; a newer claim owns the row"
                );
            }
        }
    }
    // Standing backlog, read after the commit of this cycle's outcomes.
    if let Ok(client) = pool.get().await
        && let Ok(row) = client
            .query_one(
                "SELECT COUNT(*) FROM outbox WHERE status = 'dead_letter'",
                &[],
            )
            .await
    {
        let count: i64 = row.get(0);
        crate::metrics::OUTBOX_DEAD_LETTER_ROWS.set(count);
    }
    Ok(count)
}

/// Start the background outbox drainer for PostgreSQL.
#[allow(dead_code)]
pub fn start_drainer_pg(
    pool: Pool,
    deliver_fn: &'static (dyn Fn(Pool, &str, &str) -> DeliverFuture + Send + Sync),
) {
    tokio::spawn(async move {
        tracing::info!(
            "Outbox drainer started (Postgres, interval: {:?})",
            DRAIN_INTERVAL
        );
        loop {
            tokio::time::sleep(DRAIN_INTERVAL).await;
            if let Err(e) = drain_pg(&pool, deliver_fn).await {
                tracing::error!("Outbox drain cycle failed (Postgres): {e}");
            }
        }
    });
}

// ── Helpers ─────────────────────────────────────────────────────────

/// Timestamp `secs` in the future, RFC 3339 UTC — the lease deadline a claim
/// writes onto its row.
fn lease_deadline(secs: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::seconds(secs))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Current UTC timestamp in RFC 3339 millisecond format.
fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Compute the next attempt timestamp using exponential backoff.
///
/// `attempt` is 1-based (first retry = 1).  Backoff = min(2^attempt × BASE, CAP).
///
/// A clock BEFORE the epoch is refused rather than defaulted. The previous
/// `.unwrap_or_default()` returned `Duration::ZERO`, so the deadline became
/// 1970 + backoff — a time long past. The drain selects on
/// `next_attempt_at <= now` (`:157`), so the entry was immediately eligible
/// again and the outbox re-delivered it in a tight loop until `max_attempts`
/// was exhausted: seconds instead of the intended backoff. That is fail-OPEN
/// on exactly the path backoff exists to slow down.
///
/// A pre-epoch clock is not reachable through normal operation and is not
/// silently repaired either (a wrong clock cannot be corrected from inside a
/// timestamp function). The retry is pushed out by the FULL CAP and the
/// condition is logged, so the entry is delayed rather than hammered and an
/// operator can see why — the fail-closed direction for a retry deadline.
pub fn backoff_deadline(attempt: u64) -> String {
    // Saturating: attempts is a plain INTEGER a bad writer can inflate, and
    // the wrapping form turned attempt >= 63 into a deadline in the PAST
    // (overflow checks are off in the dev profile), re-arming the tight
    // retry loop the pre-epoch guard below exists to prevent.
    let secs = BACKOFF_BASE_SECS
        .saturating_mul(2u64.saturating_pow(attempt.min(u32::MAX as u64) as u32))
        .min(BACKOFF_CAP_SECS);
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(now) => format_deadline(now, secs),
        Err(e) => {
            tracing::error!(
                error = %e,
                cap_secs = BACKOFF_CAP_SECS,
                "system clock is before the UNIX epoch; pushing the outbox retry out by the full \
                 backoff cap instead of retrying immediately"
            );
            format_deadline(Duration::ZERO, pre_epoch_backoff_secs())
        }
    }
}

/// The delay used when the clock cannot be read at all.
///
/// A NAMED function rather than a literal at the branch, because the value is
/// the whole behaviour change: the pre-fix `.unwrap_or_default()` produced a
/// deadline in the PAST (1970 + the attempt's own backoff, already elapsed), so
/// the outbox retried immediately in a loop until `max_attempts` ran out. The
/// cap is the delay that makes a broken clock slow retries down instead.
///
/// Testable directly, which the branch it serves is not -- the clock cannot be
/// moved before the epoch from a test.
fn pre_epoch_backoff_secs() -> u64 {
    BACKOFF_CAP_SECS
}

/// Render `now + secs` as an RFC 3339 deadline.
///
/// Split out of [`backoff_deadline`] so the ARITHMETIC is testable without
/// injecting a clock: the invariant that matters is that the result is derived
/// from the `now` it is handed, never from a fresh reading, which is what makes
/// the pre-epoch branch impossible to satisfy with a past deadline.
fn format_deadline(now: Duration, secs: u64) -> String {
    let next = now + Duration::from_secs(secs);
    chrono::DateTime::from_timestamp(next.as_secs() as i64, 0)
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_else(now_rfc3339)
}

#[cfg(test)]
#[path = "outbox_tests.rs"]
mod tests;
