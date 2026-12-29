//! Postgres arm of the ADR-87 D1 sales list and raw-status
//! get-by-id. Kept out of `pg/sales.rs` (already at the file-size
//! ceiling) but reusing its row mappers, so the list, the
//! get-by-id, and the status-update read-back cannot drift in
//! projection.
//!
//! Invariant: one transaction, `oz.tenant_id` set LOCAL first,
//! tenant predicate on the header query AND the batched line query,
//! exactly like `pg::sales::get_sale`.

use std::collections::HashMap;

use deadpool_postgres::Pool;

use kasirmu_core::SaleLine;

use super::PgError;
use super::sales::{pg_row_to_sale_line, sale_header_from_row};
use crate::routes::integration_list::{
    ListQuery, ListSalesResponse, SaleDetailDto, sales_envelope,
};

/// Header projection, identical to `pg::sales::get_sale` and the
/// SQLite arm in `routes::integration_list`.
const SALE_HEADER_COLUMNS: &str = "id, total_minor, currency, line_count, status, \
    payment_method, tendered_minor, discount_percent, discount_label, user_id, \
    created_at, updated_at, subtotal_minor, tax_total_minor, customer_id, version, \
    base_currency, base_total_minor, tender_rate_millionths, tip_minor, \
    service_charge_minor";

/// Attach lines to a page of headers with ONE batched
/// `sale_id = ANY(...)` query, tenant-predicated on the lines.
async fn attach_sale_lines_pg(
    tx: &tokio_postgres::Transaction<'_>,
    tenant_id: &str,
    sales: &mut [SaleDetailDto],
) -> Result<(), PgError> {
    if sales.is_empty() {
        return Ok(());
    }
    let ids: Vec<String> = sales.iter().map(|s| s.id.clone()).collect();
    let rows = tx
        .query(
            "SELECT id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position,
                    tax_minor, tax_rate_id, tax_breakdown_json, serial_number, course,
                    modifiers_json
             FROM sale_lines WHERE tenant_id = $1 AND sale_id = ANY($2::text[])
             ORDER BY sale_id, line_position",
            &[&tenant_id, &ids],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let mut by_sale: HashMap<String, Vec<SaleLine>> = HashMap::new();
    for row in &rows {
        let line = pg_row_to_sale_line(row)?;
        by_sale.entry(line.sale_id.clone()).or_default().push(line);
    }
    for sale in sales.iter_mut() {
        if let Some(lines) = by_sale.remove(&sale.id) {
            sale.lines = lines;
        }
    }
    Ok(())
}

/// Postgres arm of `GET /api/v1/sales`: one page (`limit + 1`
/// fetched to prove `has_more`), `(updated_at, id)` ascending,
/// raw stored status on every row.
pub async fn list_sales_pg(
    pool: &Pool,
    tenant_id: &str,
    query: &ListQuery,
) -> Result<ListSalesResponse, PgError> {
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

    let after_ts = query.after.as_ref().map(|(ts, _)| ts.clone());
    let after_id = query.after.as_ref().map(|(_, id)| id.clone());
    let fetch = query.limit as i64 + 1;
    let rows = tx
        .query(
            &format!(
                "SELECT {SALE_HEADER_COLUMNS} FROM sales \
                 WHERE tenant_id = $1 \
                   AND ($2::text IS NULL OR updated_at >= $2) \
                   AND ($3::text IS NULL OR updated_at < $3) \
                   AND ($4::text IS NULL OR updated_at > $4 \
                        OR (updated_at = $4 AND id > $5)) \
                   AND (cardinality($6::text[]) = 0 OR status = ANY($6::text[])) \
                 ORDER BY updated_at ASC, id ASC LIMIT $7"
            ),
            &[
                &tenant_id,
                &query.since,
                &query.until,
                &after_ts,
                &after_id,
                &query.statuses,
                &fetch,
            ],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let mut sales: Vec<SaleDetailDto> = rows
        .iter()
        .map(|row| {
            let (sale, raw_status) = sale_header_from_row(row)?;
            Ok(SaleDetailDto::from_sale(sale, raw_status))
        })
        .collect::<Result<_, PgError>>()?;
    let page_len = sales.len().min(query.limit);
    attach_sale_lines_pg(&tx, tenant_id, &mut sales[..page_len]).await?;
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(sales_envelope(sales, query.limit))
}

/// Postgres arm of `GET /api/v1/sales/{id}` with raw status.
pub async fn get_sale_detail_pg(
    pool: &Pool,
    tenant_id: &str,
    id: &str,
) -> Result<Option<SaleDetailDto>, PgError> {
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
    let row = tx
        .query_opt(
            &format!("SELECT {SALE_HEADER_COLUMNS} FROM sales WHERE id = $1 AND tenant_id = $2"),
            &[&id, &tenant_id],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let Some(row) = row else {
        return Ok(None);
    };
    let (sale, raw_status) = sale_header_from_row(&row)?;
    let mut sales = vec![SaleDetailDto::from_sale(sale, raw_status)];
    attach_sale_lines_pg(&tx, tenant_id, &mut sales).await?;
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(sales.into_iter().next())
}

#[cfg(test)]
#[path = "sales_list_tests.rs"]
mod tests;
