//! The Postgres half of [`crate::sync_store`] — the `tokio_postgres` arms of the
//! sync data layer, moved out of `sync_store.rs` with their bodies unchanged.
//! The SQLite mirrors of these functions, [`SyncStore`](super::SyncStore) itself
//! and the public API stay in `sync_store.rs`, which still owns the
//! [`super::MULTIROW_CHUNK`] constant this module batches with.
//!
//! Covers the Postgres surface the sync handlers touch: `offline_queue`
//! push/pull, the `products` / `tax_rates` / `users` snapshot queries, and the
//! shared row decoders.
//!
//! # Invariants carried over
//!
//! - Every write/pull path runs in a transaction that sets the `oz.tenant_id` GUC
//!   **locally** (`set_config(..., true)`), so it resets when the transaction ends;
//!   RLS keys on it at cutover.
//! - The multi-row INSERT keeps `ON CONFLICT (id) DO NOTHING RETURNING id` and the
//!   [`MULTIROW_CHUNK`] batching; per-item outcomes are still rebuilt from the
//!   returned-id multiset consumed in input order.
//! - Row-decode failures are fail-loud (SYNC-10): [`pg_pull_items`] bumps
//!   `SYNC_PULL_ROW_DECODE_FAILURES_TOTAL` and the caller answers 500.
//! - `BIGINT`-as-boolean columns go through [`pg_bool`] (exact 0/1;
//!   anything else refuses by column name).

use deadpool_postgres::Pool;
use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus, SyncPriority};
use platform_sync::transport::PushOutcome;

use super::MULTIROW_CHUNK;
use super::materialize::{
    LocationMaterialize, materialize_ledger_account_pg, materialize_ledger_journal_pg,
    materialize_ledger_mapping_pg, materialize_ledger_period_pg, parse_ledger_account_item,
    parse_ledger_journal_item, parse_ledger_mapping_item, parse_ledger_period_item,
    parse_location_item,
};

/// PostgreSQL multi-row fast path for
/// [`SyncStore::push_batch`](super::SyncStore::push_batch).
///
/// Same shape as the SQLite fast path but with `$n` numbered placeholders
/// (Postgres has no `?`). Opens and commits its own transaction; a
/// statement failure rolls back (drop) and returns `Err` for the caller's
/// per-item SAVEPOINT fallback.
pub(super) async fn pg_push_batch_multirow(
    pool: &Pool,
    items: &[OfflineQueueItem],
    status: &str,
    tenant_id: &str,
) -> Result<Vec<PushOutcome>, String> {
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| e.to_string())?;

    // SYNC-PUSH-STALE-MARK-01: the delivery stamp is computed HERE, inside the
    // transaction that stores the rows and behind a per-tenant advisory lock.
    //
    // `push_batch` already restamped the page from a mark it read in its own
    // transaction (`super::SyncStore::restamp_for_delivery`). That read is a
    // snapshot, and reading the mark inside this transaction alone would not
    // close the gap either: at READ COMMITTED two transactions can both read the
    // old MAX, and their INSERTs do not conflict on different ids. The advisory
    // lock serialises pushes for one tenant, so the mark this statement
    // restamps against is the last one any committed push left behind - a row
    // stamped below a peer's cursor is exactly what the lock now prevents.
    //
    // `pg_advisory_xact_lock` is released at COMMIT/ROLLBACK, so a failed
    // statement does not strand the tenant.
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
        &[&tenant_id],
    )
    .await
    .map_err(|e| e.to_string())?;
    let in_tx_mark: Option<String> = tx
        .query_opt(
            "SELECT MAX(created_at) FROM offline_queue WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .and_then(|row| row.get::<_, Option<String>>(0));
    let items =
        super::restamp_against_mark(items, in_tx_mark.as_deref(), super::delivery_ceiling());
    let items = items.as_slice();

    let mut results = Vec::with_capacity(items.len());

    for chunk in items.chunks(MULTIROW_CHUNK) {
        let n = chunk.len();
        // Build "($1,...,$12),($13,...,$24),…" numbered placeholders.
        let mut sql = String::from(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, \
             last_error, created_at, synced_at, tenant_id, origin_terminal_id, sale_id, v) VALUES ",
        );
        // G3.1: `v` forwarded opaquely; owned here because the bind
        // list borrows and `item.v` needs widening to BIGINT.
        let envelope_vs: Vec<i64> = chunk.iter().map(|item| i64::from(item.v)).collect();
        let mut params: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
            Vec::with_capacity(n * 12);
        for (r, item) in chunk.iter().enumerate() {
            if r > 0 {
                sql.push(',');
            }
            let base = r * 12;
            sql.push_str(&format!(
                "(${},${},${},${},${},${},${},${},${},${},${},${})",
                base + 1,
                base + 2,
                base + 3,
                base + 4,
                base + 5,
                base + 6,
                base + 7,
                base + 8,
                base + 9,
                base + 10,
                base + 11,
                base + 12
            ));
            params.extend_from_slice(&[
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
                &envelope_vs[r],
            ]);
        }
        sql.push_str(" ON CONFLICT (id) DO NOTHING RETURNING id");

        let rows = tx.query(&sql, &params).await.map_err(|e| e.to_string())?;
        let mut inserted: std::collections::HashMap<String, usize> =
            std::collections::HashMap::with_capacity(n);
        for row in rows {
            let id: String = row.try_get::<_, String>(0).map_err(|e| e.to_string())?;
            *inserted.entry(id).or_insert(0) += 1;
        }

        let mut remaining = inserted;
        let mut chunk_results = Vec::with_capacity(chunk.len());
        for item in chunk {
            match remaining.get_mut(&item.id) {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    chunk_results.push(PushOutcome::Accepted);
                }
                _ => chunk_results.push(PushOutcome::Rejected {
                    reason: format!(
                        "{} {}",
                        kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX,
                        item.id
                    ),
                }),
            }
        }
        // Location materialize rides the same transaction (tenant GUC
        // already set, so RLS sees the authenticated tenant), Accepted
        // rows only. A failure aborts the fast path and the SAVEPOINT
        // fallback classifies it item by item.
        for (item, outcome) in chunk.iter().zip(&chunk_results) {
            if matches!(outcome, PushOutcome::Accepted) {
                dispatch_location_pg(&tx, tenant_id, item)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        results.extend(chunk_results);
    }

    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(results)
}

/// Postgres twin of `sqlite::dispatch_location_sqlite`: materialize
/// one Accepted location item inside the caller's push transaction.
/// Malformed payloads are pre-filtered by `push_batch`; the error here
/// is a plain string so the SAVEPOINT fallback can report it as the
/// per-item Rejected verdict it is.
pub(super) async fn dispatch_location_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    item: &OfflineQueueItem,
) -> Result<(), PgDispatchError> {
    if let Some(parsed) = parse_ledger_account_item(&item.action, &item.payload) {
        let p = parsed.map_err(PgDispatchError::Malformed)?;
        return materialize_ledger_account_pg(tx, tenant_id, &p)
            .await
            .map_err(PgDispatchError::Db);
    }
    if let Some(parsed) = parse_ledger_mapping_item(&item.action, &item.payload) {
        let p = parsed.map_err(PgDispatchError::Malformed)?;
        return materialize_ledger_mapping_pg(tx, tenant_id, &p)
            .await
            .map_err(PgDispatchError::Db);
    }
    if let Some(parsed) = parse_ledger_period_item(&item.action, &item.payload) {
        let p = parsed.map_err(PgDispatchError::Malformed)?;
        return materialize_ledger_period_pg(tx, tenant_id, &p)
            .await
            .map_err(PgDispatchError::Db);
    }
    if let Some(parsed) = parse_ledger_journal_item(&item.action, &item.payload) {
        let journal = parsed.map_err(PgDispatchError::Malformed)?;
        return materialize_ledger_journal_pg(tx, tenant_id, &journal)
            .await
            .map_err(PgDispatchError::Db);
    }
    let Some(parsed) = parse_location_item(&item.action, &item.payload) else {
        return Ok(());
    };
    let materialize = parsed
        .map_err(|e| PgDispatchError::Malformed(format!("location payload rejected: {e}")))?;
    materialize_location_pg(tx, tenant_id, &materialize)
        .await
        .map_err(PgDispatchError::Db)
}

/// Why a PG location dispatch failed: a malformed payload (row
/// verdict) or a database error (classified by the caller through
/// `pg_error_is_store_failure`).
pub(super) enum PgDispatchError {
    /// Malformed location payload; terminal per-item Rejected.
    Malformed(String),
    /// Database error from the materialize statement.
    Db(tokio_postgres::Error),
}

impl std::fmt::Display for PgDispatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(reason) => f.write_str(reason),
            Self::Db(e) => write!(f, "{e}"),
        }
    }
}

/// Upsert/delete the namespaced cloud copy on Postgres: authenticated
/// tenant stamped here (the transaction's `oz.tenant_id` GUC already
/// carries it for RLS), `is_primary` forced 0, legal-entity/index/
/// ticket columns omitted, monotonic `updated_at` guard, tenant guard
/// on conflict. See `materialize::LocationMaterialize::cloud_id`.
pub(super) async fn materialize_location_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    materialize: &LocationMaterialize,
) -> Result<(), tokio_postgres::Error> {
    let cloud_id = materialize.cloud_id(tenant_id);
    match materialize {
        LocationMaterialize::Upsert(p) => {
            let address = p.address.as_deref().unwrap_or_default();
            let tax_id = p.tax_id.as_deref().unwrap_or_default();
            let currency = p.currency.as_deref().unwrap_or("USD");
            let timezone = p.timezone.as_deref().unwrap_or("UTC");
            let created_at = p.created_at.as_deref().unwrap_or(&p.updated_at);
            let locale = p.locale.as_deref().unwrap_or_default();
            tx.execute(
                "INSERT INTO locations (id, name, address, tax_id, currency, timezone, \
                 is_primary, created_at, updated_at, tenant_id, locale) \
                 VALUES ($1, $2, $3, $4, $5, $6, 0, $7, $8, $9, $10) \
                 ON CONFLICT (id) DO UPDATE SET \
                   name = EXCLUDED.name, address = EXCLUDED.address, \
                   tax_id = EXCLUDED.tax_id, currency = EXCLUDED.currency, \
                   timezone = EXCLUDED.timezone, is_primary = 0, \
                   updated_at = EXCLUDED.updated_at, locale = EXCLUDED.locale \
                 WHERE locations.tenant_id = EXCLUDED.tenant_id \
                   AND locations.updated_at <= EXCLUDED.updated_at",
                &[
                    &cloud_id,
                    &p.name,
                    &address,
                    &tax_id,
                    &currency,
                    &timezone,
                    &created_at,
                    &p.updated_at,
                    &tenant_id,
                    &locale,
                ],
            )
            .await?;
        }
        LocationMaterialize::Delete(p) => {
            tx.execute(
                "DELETE FROM locations WHERE id = $1 AND tenant_id = $2 \
                 AND ($3::text IS NULL OR updated_at <= $3)",
                &[&cloud_id, &tenant_id, &p.updated_at],
            )
            .await?;
        }
    }
    Ok(())
}

// ── Postgres implementations ──────────────────────────────────────────────

/// Build the Postgres origin-filter clause for placeholder number `n`.
///
/// C3 S5, Postgres arm of the same contract as the SQLite store: a pull must
/// never hand a terminal back its own pushes. The clause is a pure ADDITION
/// to the WHERE list and nothing else — the anchor, the cursor tiebreak,
/// `ORDER BY` and `LIMIT` keep their exact semantics.
///
/// The `::text` cast is explicit because a bare `$n IS NULL` gives
/// PostgreSQL no type to infer; the cast also lets a caller with no terminal
/// identity (an admin-minted token, an unpaired install) bind SQL NULL, which
/// makes the first disjunct true and the row set byte-identical to the
/// unfiltered pull. A NULL origin always matches — an unstamped or legacy row
/// is "unknown origin", never "mine", and is never suppressed.
fn pg_origin_filter(n: u8) -> String {
    format!(" AND (${n}::text IS NULL OR origin_terminal_id IS NULL OR origin_terminal_id <> ${n})")
}

/// Pull rows via Postgres, mirroring the three SQLite query shapes with
/// `$n` placeholders. Row decode failures fail the whole pull (SYNC-10).
///
/// `origin_terminal_id` is the caller's own terminal identity, taken from the
/// verified token claims. Rows it originated are excluded from the pull;
/// `None` reproduces the unfiltered pull exactly.
///
/// Generic over `deadpool_postgres::GenericClient` so the same code runs on
/// the tenant-scoped transaction (the `oz.tenant_id` GUC from `tenant_tx`)
/// or on a plain pooled client (tests).
pub(super) async fn pg_pull_items(
    client: &mut impl deadpool_postgres::GenericClient,
    tenant_id: &str,
    origin_terminal_id: Option<&str>,
    since: Option<&str>,
    cursor: Option<(&str, &str)>,
    limit: i64,
) -> Result<Vec<OfflineQueueItem>, String> {
    const SELECT: &str = "SELECT id, action, payload, status, retry_count, last_error, \
                          created_at, synced_at, tenant_id, priority, origin_terminal_id, \
                          sale_id, v \
                          FROM offline_queue";

    // D1 (ADR #43): prepare each query shape once; the connection-level
    // plan cache makes repeated identical pulls skip re-parsing.
    let rows = if let Some((ts, cid)) = cursor {
        let origin = pg_origin_filter(5);
        let stmt = client
            .prepare_cached(&format!(
                "{SELECT} WHERE tenant_id = $1 AND created_at >= $2 \
                 AND (created_at > $3 OR (created_at = $3 AND id > $4)){origin} \
                 ORDER BY created_at ASC, id ASC LIMIT $6"
            ))
            .await
            .map_err(|e| e.to_string())?;
        client
            .query(
                &stmt,
                &[
                    &tenant_id,
                    &since.unwrap_or(""),
                    &ts,
                    &cid,
                    &origin_terminal_id,
                    &limit,
                ],
            )
            .await
            .map_err(|e| e.to_string())?
    } else if let Some(since) = since {
        let origin = pg_origin_filter(3);
        let stmt = client
            .prepare_cached(&format!(
                "{SELECT} WHERE created_at >= $1 AND tenant_id = $2{origin} \
                 ORDER BY created_at ASC, id ASC LIMIT $4"
            ))
            .await
            .map_err(|e| e.to_string())?;
        client
            .query(&stmt, &[&since, &tenant_id, &origin_terminal_id, &limit])
            .await
            .map_err(|e| e.to_string())?
    } else {
        let origin = pg_origin_filter(2);
        let stmt = client
            .prepare_cached(&format!(
                "{SELECT} WHERE tenant_id = $1{origin} \
                 ORDER BY created_at ASC, id ASC LIMIT $3"
            ))
            .await
            .map_err(|e| e.to_string())?;
        client
            .query(&stmt, &[&tenant_id, &origin_terminal_id, &limit])
            .await
            .map_err(|e| e.to_string())?
    };

    let mut items = Vec::with_capacity(rows.len());
    for row in &rows {
        match pg_row_to_item(row) {
            Ok(item) => items.push(item),
            Err(e) => {
                crate::metrics::SYNC_PULL_ROW_DECODE_FAILURES_TOTAL.inc();
                tracing::error!(tenant_id, error = %e, "pull: row decode failed — returning 500");
                return Err(format!("offline_queue row decode failed: {e}"));
            }
        }
    }
    Ok(items)
}

/// Convert a Postgres row to an `OfflineQueueItem`.
///
/// `priority` is `BIGINT` in Postgres (SQLite stored it as `INTEGER` read as
/// `i32`), so it is narrowed through [`SyncPriority::from`] the same way.
fn pg_row_to_item(row: &tokio_postgres::Row) -> Result<OfflineQueueItem, String> {
    let status_str: String = row.try_get("status").map_err(|e| e.to_string())?;
    let priority: i64 = row.try_get("priority").map_err(|e| e.to_string())?;
    Ok(OfflineQueueItem {
        id: row.try_get("id").map_err(|e| e.to_string())?,
        action: row.try_get("action").map_err(|e| e.to_string())?,
        payload: row.try_get("payload").map_err(|e| e.to_string())?,
        status: OfflineQueueStatus::from_stored_str(&status_str)
            .unwrap_or(OfflineQueueStatus::Pending),
        retry_count: row.try_get("retry_count").map_err(|e| e.to_string())?,
        last_error: row.try_get("last_error").map_err(|e| e.to_string())?,
        created_at: row.try_get("created_at").map_err(|e| e.to_string())?,
        synced_at: row.try_get("synced_at").map_err(|e| e.to_string())?,
        tenant_id: row.try_get("tenant_id").map_err(|e| e.to_string())?,
        priority: SyncPriority::from(priority as i32),
        // NULL stays NULL: "unknown origin", never a default.
        origin_terminal_id: row
            .try_get("origin_terminal_id")
            .map_err(|e| e.to_string())?,
        sale_id: row.try_get("sale_id").map_err(|e| e.to_string())?,
        v: u32::try_from(row.try_get::<_, i64>("v").map_err(|e| e.to_string())?)
            .unwrap_or(u32::MAX),
    })
}

/// Read a `BIGINT` boolean column as `bool`, exact only: a stored
/// value outside {0, 1} is corrupt/legacy material (no schema CHECK
/// yet -- Boolean B migration slice), so refuse it by column name
/// instead of projecting 2 / -1 as true into the sync snapshot.
fn pg_bool(row: &tokio_postgres::Row, column: &str) -> Result<bool, String> {
    let v: i64 = row.try_get(column).map_err(|e| e.to_string())?;
    match v {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(format!("column {column}: expected boolean 0 or 1, got {v}")),
    }
}

pub(super) async fn pg_snapshot_products(
    client: &mut impl deadpool_postgres::GenericClient,
    tenant_id: &str,
) -> Result<Vec<serde_json::Value>, String> {
    // D1 (ADR #43): prepared statement caching — snapshot_all runs on
    // every cold snapshot miss.
    let stmt = client
        .prepare_cached(
            "SELECT id, sku, name, price_minor, currency, category_id, barcode, created_at, \
             updated_at, price_updated_at, track_serial, store_id, brand, rack_location, notes, \
             unit, is_active FROM products WHERE tenant_id = $1",
        )
        .await
        .map_err(|e| e.to_string())?;
    let rows = client
        .query(&stmt, &[&tenant_id])
        .await
        .map_err(|e| e.to_string())?;

    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        // Build JSON manually, omitting null optional fields.
        // Client uses #[serde(default)] so missing fields deserialize as None.
        // Omitting nulls saves ~30% payload on typical product rows.
        let mut m = serde_json::Map::new();
        m.insert(
            "id".into(),
            serde_json::Value::String(row.try_get("id").map_err(|e| e.to_string())?),
        );
        m.insert(
            "sku".into(),
            serde_json::Value::String(row.try_get("sku").map_err(|e| e.to_string())?),
        );
        m.insert(
            "name".into(),
            serde_json::Value::String(row.try_get("name").map_err(|e| e.to_string())?),
        );
        m.insert(
            "price_minor".into(),
            serde_json::json!(
                row.try_get::<_, i64>("price_minor")
                    .map_err(|e| e.to_string())?
            ),
        );
        m.insert(
            "currency".into(),
            serde_json::Value::String(row.try_get("currency").map_err(|e| e.to_string())?),
        );
        m.insert(
            "track_serial".into(),
            serde_json::json!(pg_bool(row, "track_serial")?),
        );
        m.insert(
            "is_active".into(),
            serde_json::json!(pg_bool(row, "is_active")?),
        );
        // Timestamps — always present.
        m.insert(
            "created_at".into(),
            serde_json::Value::String(row.try_get("created_at").map_err(|e| e.to_string())?),
        );
        m.insert(
            "updated_at".into(),
            serde_json::Value::String(row.try_get("updated_at").map_err(|e| e.to_string())?),
        );
        // The read ERROR and the NULL are handled separately, which is the point:
        // `try_get(..).map_err(..)?` PROPAGATES an unreadable column (same as
        // `created_at`/`updated_at` above), and `unwrap_or_default()` applies only
        // to the `Option` — a NULL becomes `""`, SQLite's spelling of "no
        // timestamp". Collapsing the read error here too would make a broken query
        // look like a product whose price never changed.
        let price_updated: Option<String> =
            row.try_get("price_updated_at").map_err(|e| e.to_string())?;
        m.insert(
            "price_updated_at".into(),
            serde_json::Value::String(price_updated.unwrap_or_default()),
        );
        // Optional fields — only insert if non-null.
        for (key, col) in &[
            ("category_id", "category_id"),
            ("barcode", "barcode"),
            ("store_id", "store_id"),
            ("brand", "brand"),
            ("rack_location", "rack_location"),
            ("notes", "notes"),
            ("unit", "unit"),
        ] {
            // Same rule as the SQLite arm: an unreadable optional column is a
            // snapshot failure, not a silently omitted field.
            if let Some(v) = row
                .try_get::<_, Option<String>>(*col)
                .map_err(|e| e.to_string())?
            {
                m.insert(key.to_string(), serde_json::Value::String(v));
            }
        }
        out.push(serde_json::Value::Object(m));
    }
    Ok(out)
}

pub(super) async fn pg_snapshot_tax_rates(
    client: &mut impl deadpool_postgres::GenericClient,
    tenant_id: &str,
) -> Result<Vec<serde_json::Value>, String> {
    // See sqlite_snapshot_tax_rates: scope and window must travel, or a
    // location-scoped rate arrives unscoped and reads as tenant-global.
    let stmt = client
        .prepare_cached(
            "SELECT id, name, rate_bps, is_default, is_inclusive, created_at, updated_at, \
                    legal_entity_id, location_id, effective_from, effective_to, rounding_mode \
             FROM tax_rates WHERE tenant_id = $1",
        )
        .await
        .map_err(|e| e.to_string())?;
    let rows = client
        .query(&stmt, &[&tenant_id])
        .await
        .map_err(|e| e.to_string())?;

    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        out.push(
            serde_json::json!({
                "id": row.try_get::<_, String>("id").map_err(|e| e.to_string())?,
                "name": row.try_get::<_, String>("name").map_err(|e| e.to_string())?,
                "rate_bps": row.try_get::<_, i64>("rate_bps").map_err(|e| e.to_string())?,
                "is_default": pg_bool(row, "is_default")?,
                "is_inclusive": pg_bool(row, "is_inclusive")?,
                "created_at": row.try_get::<_, Option<String>>("created_at").map_err(|e| e.to_string())?,
                "updated_at": row.try_get::<_, Option<String>>("updated_at").map_err(|e| e.to_string())?,
                "legal_entity_id": row.try_get::<_, Option<String>>("legal_entity_id").map_err(|e| e.to_string())?,
                "location_id": row.try_get::<_, Option<String>>("location_id").map_err(|e| e.to_string())?,
                "effective_from": row.try_get::<_, Option<String>>("effective_from").map_err(|e| e.to_string())?,
                "effective_to": row.try_get::<_, Option<String>>("effective_to").map_err(|e| e.to_string())?,
                // Scope/window twins carry their comment in `sqlite.rs`; this
                // column exists for the same reason (D64 (a)) and must not drift
                // between the two backends.
                "rounding_mode": row.try_get::<_, String>("rounding_mode").map_err(|e| e.to_string())?,
            }),
        );
    }
    Ok(out)
}

pub(super) async fn pg_snapshot_users(
    client: &mut impl deadpool_postgres::GenericClient,
    tenant_id: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let stmt = client
        .prepare_cached(
            "SELECT id, username, display_name, role_id, is_active, created_at, updated_at \
             FROM users WHERE tenant_id = $1",
        )
        .await
        .map_err(|e| e.to_string())?;
    let rows = client
        .query(&stmt, &[&tenant_id])
        .await
        .map_err(|e| e.to_string())?;

    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        out.push(
            serde_json::json!({
                "id": row.try_get::<_, String>("id").map_err(|e| e.to_string())?,
                "username": row.try_get::<_, String>("username").map_err(|e| e.to_string())?,
                "display_name": row.try_get::<_, String>("display_name").map_err(|e| e.to_string())?,
                "role_id": row.try_get::<_, String>("role_id").map_err(|e| e.to_string())?,
                "is_active": pg_bool(row, "is_active")?,
                "created_at": row.try_get::<_, Option<String>>("created_at").map_err(|e| e.to_string())?,
                "updated_at": row.try_get::<_, Option<String>>("updated_at").map_err(|e| e.to_string())?,
            }),
        );
    }
    Ok(out)
}
