//! Postgres arm of the ADR-87 D2 stock snapshot
//! (`GET /api/v1/inventory/stock`). Shares the query/DTO/envelope
//! types with the SQLite arm in `routes::inventory`, so the two
//! engines cannot drift in contract shape.
//!
//! Invariant: one transaction, `oz.tenant_id` set LOCAL first, and
//! the tenant predicate on the product row of BOTH queries —
//! `stock_summary` and `inventory_locations` carry no tenant
//! column, so scoping rides the product join exactly as the
//! SQLite arm does.
//!
//! The aggregate mirrors `pg::products`' lateral form, including
//! the has-rows distinction resolved by the same
//! `product_stock_qty`: location rows present means their SUM
//! (inactive locations included — the SUM has no `is_active`
//! filter, matching SQLite), no location rows means the legacy
//! `inventory.qty`, neither means `null`.

use deadpool_postgres::Pool;

use super::PgError;
use super::helpers::pg_bool;
use super::products::{ProductStock, product_stock_qty};
use crate::routes::inventory::{
    StockLocationEntry, StockProductRow, StockQuery, StockSnapshotEntry, StockSnapshotResponse,
    attach_locations, stock_envelope,
};

/// Postgres arm of `GET /api/v1/inventory/stock`: one page
/// (`limit + 1` fetched to prove `has_more`), `sku` ascending,
/// per-location breakdown attached for the served page only.
pub async fn stock_snapshot_pg(
    pool: &Pool,
    tenant_id: &str,
    query: &StockQuery,
) -> Result<StockSnapshotResponse, PgError> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    let fetch = query.limit as i64 + 1;
    let rows = tx
        .query(
            "SELECT p.id, p.sku, p.name, \
                    COALESCE(sk.ss_qty, i.qty) AS stock_qty, \
                    sk.ss_has_rows AS stock_has_location_rows, \
                    sk.ss_qty AS ss_qty \
             FROM products p \
             LEFT JOIN inventory i ON i.product_id = p.id \
             LEFT JOIN LATERAL ( \
                 SELECT bool_or(true) AS ss_has_rows, SUM(ss.qty)::bigint AS ss_qty \
                 FROM stock_summary ss WHERE ss.item_id = p.id \
             ) sk ON TRUE \
             WHERE p.tenant_id = $1 AND ($2::text IS NULL OR p.sku > $2) \
             ORDER BY p.sku ASC LIMIT $3",
            &[&tenant_id, &query.after, &fetch],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    let mut products: Vec<StockProductRow> = Vec::with_capacity(rows.len());
    for row in &rows {
        // Which qty wins is decided ONCE, in `product_stock_qty`
        // (shared with the product reads) — the row carries the
        // two facts, not the merged answer.
        let has_location_rows: Option<bool> = row
            .try_get("stock_has_location_rows")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
        let ss_qty: Option<i64> = row
            .try_get("ss_qty")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
        let stock_qty = product_stock_qty(match has_location_rows {
            Some(true) => ProductStock::LocationRows(ss_qty.unwrap_or(0)),
            _ => ProductStock::NoLocationRows(
                row.try_get("stock_qty")
                    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            ),
        });
        products.push(StockProductRow {
            id: row
                .try_get("id")
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            entry: StockSnapshotEntry {
                sku: row
                    .try_get("sku")
                    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                name: row
                    .try_get("name")
                    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                stock_qty,
                locations: Vec::new(),
            },
        });
    }

    // Breakdown for the served page only (never the limit+1 probe
    // row), tenant re-asserted through the product join.
    let page_len = products.len().min(query.limit);
    if page_len > 0 {
        let ids: Vec<String> = products[..page_len].iter().map(|p| p.id.clone()).collect();
        let rows = tx
            .query(
                "SELECT ss.item_id, ss.location_id, l.name AS location_name, \
                        l.type AS location_type, l.is_active, ss.qty, ss.updated_at \
                 FROM stock_summary ss \
                 JOIN products p ON p.id = ss.item_id \
                 JOIN inventory_locations l ON l.id = ss.location_id \
                 WHERE p.tenant_id = $1 AND ss.item_id = ANY($2::text[]) \
                   AND ($3::text IS NULL OR ss.location_id = $3) \
                 ORDER BY ss.item_id ASC, ss.location_id ASC",
                &[&tenant_id, &ids, &query.location_id],
            )
            .await
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
        let mut locations: Vec<(String, StockLocationEntry)> = Vec::with_capacity(rows.len());
        for row in &rows {
            locations.push((
                row.try_get("item_id")
                    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                StockLocationEntry {
                    location_id: row
                        .try_get("location_id")
                        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                    location_name: row
                        .try_get("location_name")
                        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                    location_type: row
                        .try_get("location_type")
                        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                    is_active: pg_bool(row, "is_active")?,
                    qty: row
                        .try_get("qty")
                        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                    updated_at: row
                        .try_get("updated_at")
                        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                },
            ));
        }
        attach_locations(&mut products[..page_len], locations);
    }

    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(stock_envelope(
        products.into_iter().map(|p| p.entry).collect(),
        query.limit,
    ))
}

#[cfg(test)]
#[path = "inventory_tests.rs"]
mod tests;
