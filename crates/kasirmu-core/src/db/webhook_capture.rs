//! Transactional outbound-webhook event capture (ADR-89 D2/D3).
//!
//! The three `capture_*_in_tx` writers insert one `webhook_events`
//! row inside the caller's mutation transaction, at the originator
//! seats only — sync appliers, imports, and shared helpers capture
//! nothing, so a sale is announced by the terminal that originated
//! it or not at all. Capture always runs and never reads the
//! endpoint registry: the registry is authoritative in the global
//! DB and cannot join the store transaction, so a till with no
//! endpoints pays one indexed insert per money mutation and
//! fan-out is the delivery daemon's job.
//!
//! Exactly-once per `(type, entity_id)` comes from the partial
//! unique index: a second door naming the same entity is a no-op
//! and the first snapshot stands. Every other failure propagates,
//! failing the mutation — an event that cannot be recorded must
//! not become a sale that silently never announces.
//!
//! The stored `body` is the canonical envelope
//! `{id, type, occurred_at, store_id, entity_id, data}` with the
//! ADR-89 D2 minimised `data` summary: no customer identity, no
//! lines, no tender or gateway references. It is byte-identical on
//! every delivery attempt; only the signature timestamp changes.

use rusqlite::{OptionalExtension, params};

use super::offline::currency_str;
use crate::error::CoreError;
use crate::{Refund, Sale};

/// Capture `sale.completed` for a sale settled in this transaction.
///
/// `status_at_capture` is the status the seat inserted the sale
/// with (`pending` at the main checkout door, `completed` at the
/// shortfall-retry and API doors) — the event means "settled into
/// the ledger", not "final status is completed", and finalize does
/// not re-fire it. `line_count` is the sale's stored header value,
/// never a recount of whatever lines happen to be loaded.
pub fn capture_sale_completed_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale: &Sale,
    status_at_capture: &str,
) -> Result<(), CoreError> {
    let store_id = store_id_for_sale(tx, &sale.id)?;
    let data = serde_json::json!({
        "id": sale.id,
        "status": status_at_capture,
        "total_minor": sale.total.minor_units,
        "currency": currency_str(sale.currency, "currency")?,
        "line_count": sale.line_count,
        "created_at": sale.created_at,
    });
    capture_in_tx(tx, "sale.completed", &sale.id, &store_id, data)
}

/// Capture `sale.voided` for a sale voided in this transaction,
/// carrying the status it voided from.
pub fn capture_sale_voided_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
    from_status: &str,
) -> Result<(), CoreError> {
    let store_id = store_id_for_sale(tx, sale_id)?;
    let data = serde_json::json!({
        "id": sale_id,
        "from_status": from_status,
    });
    capture_in_tx(tx, "sale.voided", sale_id, &store_id, data)
}

/// Capture `refund.created` for a refund written in this
/// transaction. The store derives through the refund's sale row,
/// the same seat discipline as the sync outbox refund writer.
pub fn capture_refund_created_in_tx(
    tx: &rusqlite::Transaction<'_>,
    refund: &Refund,
) -> Result<(), CoreError> {
    let store_id = store_id_for_sale(tx, &refund.sale_id)?;
    let data = serde_json::json!({
        "id": refund.id,
        "sale_id": refund.sale_id,
        "total_minor": refund.total.minor_units,
        "currency": currency_str(refund.total.currency, "currency")?,
        "created_at": refund.created_at,
    });
    capture_in_tx(tx, "refund.created", &refund.id, &store_id, data)
}

/// The store an event belongs to, derived in-transaction with the
/// enqueue precedent (`db/offline/enqueue.rs`): the sale row's own
/// `store_id`, else this database's primary location, else the
/// single-store `'default'`. A missing sale row is an error — the
/// seat contract is that the mutation row is already written in
/// this transaction, and guessing a store would file the event
/// where no endpoint bound to the real store ever receives it.
fn store_id_for_sale(tx: &rusqlite::Transaction<'_>, sale_id: &str) -> Result<String, CoreError> {
    let sale_store: Option<String> = tx.query_row(
        "SELECT store_id FROM sales WHERE id = ?1",
        params![sale_id],
        |row| row.get(0),
    )?;
    if let Some(store_id) = sale_store.filter(|value| !value.trim().is_empty()) {
        return Ok(store_id);
    }
    let primary: Option<String> = tx
        .query_row(
            "SELECT id FROM locations WHERE is_primary = 1 LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(primary
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "default".to_owned()))
}

/// Build the canonical envelope and insert it, no-op on the
/// `(type, entity_id)` partial unique index (ping exempt there;
/// these writers never emit ping, so `endpoint_id` stays NULL).
fn capture_in_tx(
    tx: &rusqlite::Transaction<'_>,
    event_type: &str,
    entity_id: &str,
    store_id: &str,
    data: serde_json::Value,
) -> Result<(), CoreError> {
    let event_id = format!("evt_{}", crate::new_id());
    let occurred_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let body = serde_json::json!({
        "id": event_id,
        "type": event_type,
        "occurred_at": occurred_at,
        "store_id": store_id,
        "entity_id": entity_id,
        "data": data,
    })
    .to_string();
    tx.execute(
        "INSERT INTO webhook_events \
         (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
         VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6) \
         ON CONFLICT(type, entity_id) \
         WHERE type IN ('sale.completed', 'sale.voided', 'refund.created') \
         DO NOTHING",
        params![event_id, event_type, entity_id, store_id, occurred_at, body],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "webhook_capture_tests.rs"]
mod tests;
