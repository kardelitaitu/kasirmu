//! Postgres arm of the ADR-87 D1 refunds list.
//!
//! `refunds` has no `updated_at` and no status, and no writer
//! mutates a refund after insert, so the feed orders and pages on
//! `(created_at, id)` — the only timestamp a cursor can freeze.
//! `refund_lines` carries no `tenant_id` in either engine, so the
//! batched line query joins the header and predicates on ITS
//! tenant. One transaction, `oz.tenant_id` LOCAL first, like every
//! tenant-scoped function in this module.

use std::collections::HashMap;

use deadpool_postgres::Pool;

use kasirmu_core::{Currency, Money, Refund, RefundLine};

use super::PgError;
use crate::routes::integration_list::{ListQuery, ListRefundsResponse, refunds_envelope};

fn refund_header_from_row(row: &tokio_postgres::Row) -> Result<Refund, PgError> {
    let cur_str: String = row
        .try_get("currency")
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let currency = cur_str
        .parse::<Currency>()
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(Refund {
        id: row
            .try_get("id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        sale_id: row
            .try_get("sale_id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        total: Money {
            minor_units: row
                .try_get("total_minor")
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            currency,
        },
        reason: row
            .try_get("reason")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        note: row
            .try_get("note")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        processed_by: row
            .try_get("processed_by")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        created_at: row
            .try_get("created_at")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        lines: Vec::new(),
    })
}

fn refund_line_from_row(row: &tokio_postgres::Row) -> Result<RefundLine, PgError> {
    let cur_str: String = row
        .try_get("currency")
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let currency = cur_str
        .parse::<Currency>()
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let money = |col: &str| -> Result<Money, PgError> {
        Ok(Money {
            minor_units: row
                .try_get(col)
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            currency,
        })
    };
    Ok(RefundLine {
        id: row
            .try_get("id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        refund_id: row
            .try_get("refund_id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        sale_line_id: row
            .try_get("sale_line_id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        sku: row
            .try_get("sku")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        qty: row
            .try_get("qty")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        unit_price: money("unit_minor")?,
        line_total: money("line_minor")?,
        created_at: row
            .try_get("created_at")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
    })
}

/// Postgres arm of `GET /api/v1/refunds`: one page (`limit + 1`
/// fetched to prove `has_more`), `(created_at, id)` ascending.
pub async fn list_refunds_pg(
    pool: &Pool,
    tenant_id: &str,
    query: &ListQuery,
) -> Result<ListRefundsResponse, PgError> {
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
            "SELECT id, sale_id, total_minor, currency, reason, note, processed_by, created_at \
             FROM refunds \
             WHERE tenant_id = $1 \
               AND ($2::text IS NULL OR created_at >= $2) \
               AND ($3::text IS NULL OR created_at < $3) \
               AND ($4::text IS NULL OR created_at > $4 \
                    OR (created_at = $4 AND id > $5)) \
             ORDER BY created_at ASC, id ASC LIMIT $6",
            &[
                &tenant_id,
                &query.since,
                &query.until,
                &after_ts,
                &after_id,
                &fetch,
            ],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let mut refunds: Vec<Refund> = rows
        .iter()
        .map(refund_header_from_row)
        .collect::<Result<_, PgError>>()?;

    let page_len = refunds.len().min(query.limit);
    if page_len > 0 {
        let ids: Vec<String> = refunds[..page_len].iter().map(|r| r.id.clone()).collect();
        let line_rows = tx
            .query(
                "SELECT rl.id, rl.refund_id, rl.sale_line_id, rl.sku, rl.qty, rl.unit_minor,
                        rl.line_minor, rl.currency, rl.created_at
                 FROM refund_lines rl JOIN refunds r ON r.id = rl.refund_id
                 WHERE r.tenant_id = $1 AND rl.refund_id = ANY($2::text[])
                 ORDER BY rl.refund_id, rl.created_at ASC, rl.id ASC",
                &[&tenant_id, &ids],
            )
            .await
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
        let mut by_refund: HashMap<String, Vec<RefundLine>> = HashMap::new();
        for row in &line_rows {
            let line = refund_line_from_row(row)?;
            by_refund
                .entry(line.refund_id.clone())
                .or_default()
                .push(line);
        }
        for refund in refunds[..page_len].iter_mut() {
            if let Some(lines) = by_refund.remove(&refund.id) {
                refund.lines = lines;
            }
        }
    }
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(refunds_envelope(refunds, query.limit))
}

#[cfg(test)]
#[path = "refunds_tests.rs"]
mod tests;
