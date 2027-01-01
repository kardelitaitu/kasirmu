//! The SQLite arms of the cloud sync store: every statement that runs against
//! the local `rusqlite` connection, kept behind one seam so the parent stays
//! dispatch only. Moved verbatim out of [`super`] by the 2026-09-15 split.
//!
//! Seven helpers: the multi-row push fast path, the three pull shapes with
//! their fail-loud row decode (SYNC-10), and the three snapshot readers. The
//! parent calls five of them, which is why exactly those five are
//! `pub(super)`; the other two stay private to this module.
//!
//! Carried invariants: every statement is tenant-scoped, and every write runs
//! inside a `rusqlite` transaction — the multi-row path opens its own, so a
//! statement error rolls back and lets the caller fall back to the per-item
//! SAVEPOINT loop. `MULTIROW_CHUNK` stays the parent's and is read via
//! `use super::`, needing no widened visibility.

use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus, SyncPriority};
use platform_sync::transport::PushOutcome;
use rusqlite::{Connection, params};

use super::MULTIROW_CHUNK;
use super::materialize::{
    LocationMaterialize, materialize_ledger_account_sqlite, materialize_ledger_journal_sqlite,
    materialize_ledger_mapping_sqlite, materialize_ledger_period_sqlite, parse_ledger_account_item,
    parse_ledger_journal_item, parse_ledger_mapping_item, parse_ledger_period_item,
    parse_location_item,
};

/// Exact boolean from a stored SQLite integer, the `pg_bool` twin:
/// rusqlite's bool conversion is `i != 0`, so a corrupt 2/-1 would
/// snapshot as true while `= 1` gates treat the row inactive. The
/// 20261229 CHECK refuses such rows at write; this refusal is defense
/// in depth for tampered/restored material, naming the column.
fn sqlite_bool(row: &rusqlite::Row<'_>, column: &'static str) -> rusqlite::Result<bool> {
    foundation::boolean::exact(column, row.get(column)?).map_err(|e| {
        rusqlite::Error::ToSqlConversionFailure(
            std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()).into(),
        )
    })
}

// ── Multi-row push fast path ────────────────────────────────────────────

/// SQLite multi-row fast path for
/// [`SyncStore::push_batch`](super::SyncStore::push_batch).
///
/// Builds one `INSERT … VALUES (…),(…),… ON CONFLICT (id) DO NOTHING
/// RETURNING id` statement per [`MULTIROW_CHUNK`] rows, so a whole push page
/// costs a handful of statements instead of N. Duplicate ids within the
/// batch are skipped by `DO NOTHING` (the first occurrence wins) and
/// reported as `Rejected` via a returned-id multiset consumed in input
/// order — preserving the exact per-item semantics of the old loop.
///
/// Opens and commits its own transaction; on any statement error the
/// transaction is rolled back (drop) and `Err` is returned so the caller
/// can fall back to the per-item loop.
pub(super) fn sqlite_push_batch_multirow(
    conn: &Connection,
    items: &[OfflineQueueItem],
    status: &str,
    tenant_id: &str,
) -> Result<Vec<PushOutcome>, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let mut results = Vec::with_capacity(items.len());

    for chunk in items.chunks(MULTIROW_CHUNK) {
        let n = chunk.len();
        let values = vec!["(?,?,?,?,?,?,?,?,?,?,?,?)"; n].join(",");
        let sql = format!(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, \
             last_error, created_at, synced_at, tenant_id, origin_terminal_id, sale_id, v) \
             VALUES {values} \
             ON CONFLICT (id) DO NOTHING RETURNING id"
        );

        let mut params: Vec<rusqlite::types::Value> = Vec::with_capacity(n * 12);
        for item in chunk {
            params.push(rusqlite::types::Value::Text(item.id.clone()));
            params.push(rusqlite::types::Value::Text(item.action.clone()));
            params.push(rusqlite::types::Value::Text(item.payload.clone()));
            params.push(rusqlite::types::Value::Text(status.to_string()));
            params.push(rusqlite::types::Value::Integer(item.retry_count));
            params.push(match &item.last_error {
                Some(e) => rusqlite::types::Value::Text(e.clone()),
                None => rusqlite::types::Value::Null,
            });
            params.push(rusqlite::types::Value::Text(item.created_at.clone()));
            params.push(match &item.synced_at {
                Some(s) => rusqlite::types::Value::Text(s.clone()),
                None => rusqlite::types::Value::Null,
            });
            params.push(rusqlite::types::Value::Text(tenant_id.to_string()));
            // NULL stays NULL — an unset origin is "unknown", not "".
            params.push(match &item.origin_terminal_id {
                Some(o) => rusqlite::types::Value::Text(o.clone()),
                None => rusqlite::types::Value::Null,
            });
            params.push(match &item.sale_id {
                Some(s) => rusqlite::types::Value::Text(s.clone()),
                None => rusqlite::types::Value::Null,
            });
            // G3.1: forwarded opaquely — stored and returned as given,
            // never interpreted or refused by the server.
            params.push(rusqlite::types::Value::Integer(i64::from(item.v)));
        }

        let mut stmt = tx.prepare(&sql).map_err(|e| e.to_string())?;
        let mut inserted: std::collections::HashMap<String, usize> =
            std::collections::HashMap::with_capacity(n);
        let rows = stmt
            .query_map(rusqlite::params_from_iter(params.iter()), |row| {
                row.get::<_, String>(0)
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let id = row.map_err(|e| e.to_string())?;
            *inserted.entry(id).or_insert(0) += 1;
        }

        // Consume returned-id counts in input order: the first occurrence
        // of a duplicate was the one inserted, later ones are Rejected.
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
        // Location materialize rides the same transaction, Accepted rows
        // only: a duplicate replay must not re-apply, and a failure here
        // rolls the whole fast path back so the per-item fallback can
        // classify it (row verdict vs store failure) item by item.
        for (item, outcome) in chunk.iter().zip(&chunk_results) {
            if matches!(outcome, PushOutcome::Accepted) {
                dispatch_location_sqlite(&tx, tenant_id, item).map_err(|e| e.to_string())?;
            }
        }
        results.extend(chunk_results);
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(results)
}

/// Materialize one Accepted queue item into the cloud `locations`
/// copy, when it is a location action. Runs inside the caller's push
/// transaction. A malformed payload cannot reach here through
/// `push_batch` (pre-filtered as a per-item Rejected); if one ever
/// does, it surfaces as a constraint-shaped error so the fallback
/// classification treats it as a row verdict, never a store failure.
pub(super) fn dispatch_location_sqlite(
    conn: &Connection,
    tenant_id: &str,
    item: &OfflineQueueItem,
) -> Result<(), rusqlite::Error> {
    if let Some(parsed) = parse_ledger_account_item(&item.action, &item.payload) {
        let p = parsed.map_err(rusqlite::Error::InvalidParameterName)?;
        return materialize_ledger_account_sqlite(conn, tenant_id, &p);
    }
    if let Some(parsed) = parse_ledger_mapping_item(&item.action, &item.payload) {
        let p = parsed.map_err(rusqlite::Error::InvalidParameterName)?;
        return materialize_ledger_mapping_sqlite(conn, tenant_id, &p);
    }
    if let Some(parsed) = parse_ledger_period_item(&item.action, &item.payload) {
        let p = parsed.map_err(rusqlite::Error::InvalidParameterName)?;
        return materialize_ledger_period_sqlite(conn, tenant_id, &p);
    }
    if let Some(parsed) = parse_ledger_journal_item(&item.action, &item.payload) {
        let journal = parsed.map_err(|e| rusqlite::Error::InvalidParameterName(e))?;
        return materialize_ledger_journal_sqlite(conn, tenant_id, &journal);
    }
    let Some(parsed) = parse_location_item(&item.action, &item.payload) else {
        return Ok(());
    };
    let materialize = parsed.map_err(|e| {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
            Some(format!("location payload rejected: {e}")),
        )
    })?;
    materialize_location_sqlite(conn, tenant_id, &materialize)
}

/// Upsert/delete the namespaced cloud copy (see
/// `materialize::LocationMaterialize::cloud_id`): authenticated tenant
/// stamped here, `is_primary` forced 0, legal-entity/index/ticket
/// columns omitted, and a monotonic `updated_at` guard so a stale
/// update or delete never regresses a newer row. The tenant guard on
/// conflict means a namespaced id can never be stolen across tenants.
pub(super) fn materialize_location_sqlite(
    conn: &Connection,
    tenant_id: &str,
    materialize: &LocationMaterialize,
) -> Result<(), rusqlite::Error> {
    let cloud_id = materialize.cloud_id(tenant_id);
    match materialize {
        LocationMaterialize::Upsert(p) => {
            let address = p.address.as_deref().unwrap_or_default();
            let tax_id = p.tax_id.as_deref().unwrap_or_default();
            let currency = p.currency.as_deref().unwrap_or("USD");
            let timezone = p.timezone.as_deref().unwrap_or("UTC");
            let created_at = p.created_at.as_deref().unwrap_or(&p.updated_at);
            let locale = p.locale.as_deref().unwrap_or_default();
            conn.execute(
                "INSERT INTO locations (id, name, address, tax_id, currency, timezone, \
                 is_primary, created_at, updated_at, tenant_id, locale) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10) \
                 ON CONFLICT(id) DO UPDATE SET \
                   name = excluded.name, address = excluded.address, \
                   tax_id = excluded.tax_id, currency = excluded.currency, \
                   timezone = excluded.timezone, is_primary = 0, \
                   updated_at = excluded.updated_at, locale = excluded.locale \
                 WHERE locations.tenant_id = excluded.tenant_id \
                   AND locations.updated_at <= excluded.updated_at",
                params![
                    cloud_id,
                    p.name,
                    address,
                    tax_id,
                    currency,
                    timezone,
                    created_at,
                    p.updated_at,
                    tenant_id,
                    locale,
                ],
            )?;
        }
        LocationMaterialize::Delete(p) => {
            conn.execute(
                "DELETE FROM locations WHERE id = ?1 AND tenant_id = ?2 \
                 AND (?3 IS NULL OR updated_at <= ?3)",
                params![cloud_id, tenant_id, p.updated_at],
            )?;
        }
    }
    Ok(())
}

// ── SQLite implementations ────────────────────────────────────────────────
//
// These are faithful copies of the SQL that previously lived inline in the
// handlers (sync_api.rs). Behaviour — including SYNC-10's fail-loud row
// decode and the metric increment — is preserved exactly.

/// Build the SQLite origin-filter clause for placeholder number `n`.
///
/// C3 S5: a pull must never hand a terminal back its own pushes, so the pull
/// SELECT additionally excludes rows whose origin is the caller. The clause
/// is a pure ADDITION to the WHERE list and nothing else — the anchor, the
/// cursor tiebreak, `ORDER BY` and `LIMIT` keep their exact semantics.
///
/// It is spelled as an "is the bound value NULL" disjunct rather than being
/// omitted when the identity is absent, so each of the three shapes stays a
/// single prepared statement: a caller with no terminal identity (an
/// admin-minted token, an unpaired install) binds SQL NULL, the first
/// disjunct is true, and the row set is byte-identical to the unfiltered
/// pull. A NULL origin always matches — an unstamped or legacy row is
/// "unknown origin", never "mine", and is never suppressed.
fn sqlite_origin_filter(n: u8) -> String {
    format!(" AND (?{n} IS NULL OR origin_terminal_id IS NULL OR origin_terminal_id <> ?{n})")
}

/// Pull rows via SQLite, preserving the three query shapes (cursor / since /
/// bare) and the fail-loud row decode (SYNC-10).
///
/// `origin_terminal_id` is the caller's own terminal identity, taken from the
/// verified token claims. Rows it originated are excluded from the pull;
/// `None` reproduces the unfiltered pull exactly.
pub(super) fn sqlite_pull_items(
    conn: &Connection,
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

    let rows: Vec<rusqlite::Result<OfflineQueueItem>> = if let Some((ts, cid)) = cursor {
        let origin = sqlite_origin_filter(5);
        let mut stmt = conn
            .prepare(&format!(
                "{SELECT} WHERE tenant_id = ?1 AND created_at >= ?2 \
                 AND (created_at > ?3 OR (created_at = ?3 AND id > ?4)){origin} \
                 ORDER BY created_at ASC, id ASC LIMIT ?6"
            ))
            .map_err(|e| e.to_string())?;
        stmt.query_map(
            params![
                tenant_id,
                since.unwrap_or(""),
                ts,
                cid,
                origin_terminal_id,
                limit
            ],
            sqlite_row_to_item,
        )
        .map_err(|e| e.to_string())?
        .collect()
    } else if let Some(since) = since {
        let origin = sqlite_origin_filter(3);
        let mut stmt = conn
            .prepare(&format!(
                "{SELECT} WHERE created_at >= ?1 AND tenant_id = ?2{origin} \
                 ORDER BY created_at ASC, id ASC LIMIT ?4"
            ))
            .map_err(|e| e.to_string())?;
        stmt.query_map(
            params![since, tenant_id, origin_terminal_id, limit],
            sqlite_row_to_item,
        )
        .map_err(|e| e.to_string())?
        .collect()
    } else {
        let origin = sqlite_origin_filter(2);
        let mut stmt = conn
            .prepare(&format!(
                "{SELECT} WHERE tenant_id = ?1{origin} \
                 ORDER BY created_at ASC, id ASC LIMIT ?3"
            ))
            .map_err(|e| e.to_string())?;
        stmt.query_map(
            params![tenant_id, origin_terminal_id, limit],
            sqlite_row_to_item,
        )
        .map_err(|e| e.to_string())?
        .collect()
    };

    sqlite_collect_pull_rows(rows.into_iter(), tenant_id)
}

/// Collect SQLite pull rows, failing loudly on decode errors (SYNC-10).
fn sqlite_collect_pull_rows(
    rows: impl Iterator<Item = rusqlite::Result<OfflineQueueItem>>,
    tenant_id: &str,
) -> Result<Vec<OfflineQueueItem>, String> {
    let mut items = Vec::with_capacity(rows.size_hint().0);
    for row in rows {
        match row {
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

/// Convert a SQLite row to an `OfflineQueueItem`.
fn sqlite_row_to_item(row: &rusqlite::Row) -> rusqlite::Result<OfflineQueueItem> {
    let status_str: String = row.get("status")?;
    Ok(OfflineQueueItem {
        id: row.get("id")?,
        action: row.get("action")?,
        payload: row.get("payload")?,
        status: OfflineQueueStatus::from_stored_str(&status_str)
            .unwrap_or(OfflineQueueStatus::Pending),
        retry_count: row.get("retry_count")?,
        last_error: row.get("last_error")?,
        created_at: row.get("created_at")?,
        synced_at: row.get("synced_at")?,
        tenant_id: row.get("tenant_id")?,
        priority: row
            .get::<_, i32>("priority")
            .map(SyncPriority::from)
            .unwrap_or(SyncPriority::Normal),
        // NULL stays NULL: "unknown origin", never a default.
        origin_terminal_id: row.get("origin_terminal_id")?,
        sale_id: row.get("sale_id")?,
        v: u32::try_from(row.get::<_, i64>("v")?).unwrap_or(u32::MAX),
    })
}

pub(super) fn sqlite_snapshot_products(
    conn: &Connection,
    tenant_id: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, sku, name, price_minor, currency, category_id, barcode, created_at, \
             updated_at, price_updated_at, track_serial, store_id, brand, rack_location, notes, \
             unit, is_active FROM products WHERE tenant_id = ?1",
        )
        .map_err(|e| e.to_string())?;
    stmt.query_map(params![tenant_id], |row| {
        // Build JSON manually, omitting null optional fields.
        // Client uses #[serde(default)] so missing fields deserialize as None.
        // Omitting nulls saves ~30% payload on typical product rows.
        let mut m = serde_json::Map::new();
        m.insert("id".into(), serde_json::Value::String(row.get("id")?));
        m.insert("sku".into(), serde_json::Value::String(row.get("sku")?));
        m.insert("name".into(), serde_json::Value::String(row.get("name")?));
        m.insert(
            "price_minor".into(),
            serde_json::json!(row.get::<_, i64>("price_minor")?),
        );
        m.insert(
            "currency".into(),
            serde_json::Value::String(row.get("currency")?),
        );
        m.insert(
            "track_serial".into(),
            serde_json::json!(sqlite_bool(row, "track_serial")?),
        );
        m.insert(
            "is_active".into(),
            serde_json::json!(sqlite_bool(row, "is_active")?),
        );
        // Timestamps — always present.
        m.insert(
            "created_at".into(),
            serde_json::Value::String(row.get("created_at")?),
        );
        m.insert(
            "updated_at".into(),
            serde_json::Value::String(row.get("updated_at")?),
        );
        m.insert(
            "price_updated_at".into(),
            serde_json::Value::String(row.get("price_updated_at")?),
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
            // **SNAP-OPTIONAL-DECODE-01.** An unreadable optional column must
            // fail the snapshot, not vanish: `.ok()` here dropped the decode
            // error, so a corrupt/typed-wrong `barcode`/`category_id` produced
            // a product snapshot with the field silently absent — the terminal
            // then treated the product as having no barcode or no category,
            // and the snapshot still reported success.
            if let Some(v) = row.get::<_, Option<String>>(*col)? {
                m.insert(key.to_string(), serde_json::Value::String(v));
            }
        }
        Ok(serde_json::Value::Object(m))
    })
    .map_err(|e| e.to_string())?
    .collect::<Result<Vec<_>, _>>()
    .map_err(|e| format!("product row decode failed: {e}"))
}

pub(super) fn sqlite_snapshot_tax_rates(
    conn: &Connection,
    tenant_id: &str,
) -> Result<Vec<serde_json::Value>, String> {
    // Scope + validity window travel with the rate. A scoped row emitted
    // WITHOUT its scope arrives at the branch as NULL scope, and NULL scope IS
    // the tenant-global answer — one location's rate would then price every
    // location that pulled it. Absence is not neutral in this table, so the
    // columns are explicit here and the client maps a missing key to
    // tenant-global (which is what every pre-20260921 row already is).
    let mut stmt = conn
        .prepare(
            "SELECT id, name, rate_bps, is_default, is_inclusive, created_at, updated_at, \
                    legal_entity_id, location_id, effective_from, effective_to, \
                    rounding_mode \
             FROM tax_rates WHERE tenant_id = ?1",
        )
        .map_err(|e| e.to_string())?;
    stmt.query_map(params![tenant_id], |row| {
        Ok(serde_json::json!({
            "id": row.get::<_, String>("id")?,
            "name": row.get::<_, String>("name")?,
            "rate_bps": row.get::<_, i64>("rate_bps")?,
            "is_default": sqlite_bool(row, "is_default")?,
            "is_inclusive": sqlite_bool(row, "is_inclusive")?,
            "created_at": row.get::<_, Option<String>>("created_at")?,
            "updated_at": row.get::<_, Option<String>>("updated_at")?,
            "legal_entity_id": row.get::<_, Option<String>>("legal_entity_id")?,
            "location_id": row.get::<_, Option<String>>("location_id")?,
            "effective_from": row.get::<_, Option<String>>("effective_from")?,
            "effective_to": row.get::<_, Option<String>>("effective_to")?,
            // D64 binding condition (a): a hub-authored statutory rounding
            // directive must reach the branch. The column is NOT NULL DEFAULT '',
            // so it is read as a plain String and the empty sentinel travels
            // explicitly -- a MISSING key is not the same message: the client
            // defaults it to "" and `upsert_tax_rates` then writes that over the
            // branch's own statutory mode on every pull.
            "rounding_mode": row.get::<_, String>("rounding_mode")?
        }))
    })
    .map_err(|e| e.to_string())?
    .collect::<Result<Vec<_>, _>>()
    .map_err(|e| format!("tax rate row decode failed: {e}"))
}

pub(super) fn sqlite_snapshot_users(
    conn: &Connection,
    tenant_id: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, username, display_name, role_id, is_active, created_at, updated_at \
             FROM users WHERE tenant_id = ?1",
        )
        .map_err(|e| e.to_string())?;
    stmt.query_map(params![tenant_id], |row| {
        Ok(serde_json::json!({
            "id": row.get::<_, String>("id")?,
            "username": row.get::<_, String>("username")?,
            "display_name": row.get::<_, String>("display_name")?,
            "role_id": row.get::<_, String>("role_id")?,
            "is_active": sqlite_bool(row, "is_active")?,
            "created_at": row.get::<_, Option<String>>("created_at")?,
            "updated_at": row.get::<_, Option<String>>("updated_at")?
        }))
    })
    .map_err(|e| e.to_string())?
    .collect::<Result<Vec<_>, _>>()
    .map_err(|e| format!("user row decode failed: {e}"))
}
