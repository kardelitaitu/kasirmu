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
//! The v1.1 writers (`capture_stock_in_tx`,
//! `capture_product_in_tx`, ADR-89 section 9) capture the
//! repeatable stock/product types: absolute latest-state payloads
//! that repeat per entity, so capture coalesces into an existing
//! same-`(type, entity_id)` event that has no delivery rows yet
//! (latest body and `occurred_at`, same event id — never fanned
//! out, so invisible to receivers) and inserts a fresh event once
//! every prior row has fanned out. Post-fan-out bodies are never
//! rewritten.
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

/// Capture `stock.changed` for a stock mutation in this
/// transaction, plus `stock.low` when the mutation crosses a
/// configured threshold downward (ADR-89 section 9).
///
/// `qty` in the payload is the absolute `new_qty` per
/// product+location (entity `product_id:location_id`), with the
/// signed `delta` and the writer's `reason` beside it. The
/// threshold resolves in-transaction exactly as the synchronous
/// alert writer resolves it: an enabled location-specific
/// `stock_thresholds` row wins, else an enabled global row
/// (`location_id IS NULL`), else no `stock.low` — no invented
/// default. Crossing is `prev_qty > threshold && new_qty <=
/// threshold`, so staying below never re-fires and rising above
/// re-arms. The store stamp is the primary location, else the
/// single-store `'default'` the money fallback chain ends at.
#[allow(clippy::too_many_arguments)]
pub(crate) fn capture_stock_in_tx(
    tx: &rusqlite::Transaction<'_>,
    product_id: &str,
    sku: &str,
    location_id: &str,
    prev_qty: i64,
    new_qty: i64,
    delta: i64,
    reason: &str,
) -> Result<(), CoreError> {
    let store_id = primary_store_id(tx)?;
    let entity_id = format!("{product_id}:{location_id}");
    capture_repeatable_in_tx(
        tx,
        "stock.changed",
        &entity_id,
        &store_id,
        serde_json::json!({
            "sku": sku,
            "product_id": product_id,
            "location_id": location_id,
            "qty": new_qty,
            "delta": delta,
            "reason": reason,
        }),
    )?;
    if let Some(threshold) = stock_threshold_in_tx(tx, product_id, location_id)?
        && prev_qty > threshold
        && new_qty <= threshold
    {
        capture_repeatable_in_tx(
            tx,
            "stock.low",
            &entity_id,
            &store_id,
            serde_json::json!({
                "sku": sku,
                "product_id": product_id,
                "location_id": location_id,
                "qty": new_qty,
                "threshold": threshold,
            }),
        )?;
    }
    Ok(())
}

/// The enabled threshold for a product at a location: the
/// location-specific row first, then the global row, mirroring
/// `check_stock_threshold_and_alert_in_tx` so the webhook and the
/// synchronous alert never disagree about which row governs.
fn stock_threshold_in_tx(
    tx: &rusqlite::Transaction<'_>,
    product_id: &str,
    location_id: &str,
) -> Result<Option<i64>, CoreError> {
    let specific: Option<i64> = tx
        .query_row(
            "SELECT threshold FROM stock_thresholds \
             WHERE product_id = ?1 AND location_id = ?2 AND enabled = 1 \
             LIMIT 1",
            params![product_id, location_id],
            |row| row.get(0),
        )
        .optional()?;
    if specific.is_some() {
        return Ok(specific);
    }
    Ok(tx
        .query_row(
            "SELECT threshold FROM stock_thresholds \
             WHERE product_id = ?1 AND location_id IS NULL AND enabled = 1 \
             LIMIT 1",
            params![product_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Capture `product.updated` (or `product.deleted` when `deleted`)
/// for a product mutation in this transaction (ADR-89 section 9).
///
/// The entity is the `sku`; the payload carries field *names*
/// only, never values, so a receiver reads detail back through
/// the scoped API. An empty diff on a live product captures
/// nothing. A delete is its own type with `changed_fields` empty:
/// read-back returns 404 after delete, so the payload stands
/// alone and updated-subscribers never see a terminal event.
pub(crate) fn capture_product_in_tx(
    tx: &rusqlite::Connection,
    sku: &str,
    product_id: &str,
    version: i64,
    changed_fields: &[&str],
    deleted: bool,
) -> Result<(), CoreError> {
    if changed_fields.is_empty() && !deleted {
        return Ok(());
    }
    let store_id = primary_store_id(tx)?;
    let (event_type, fields): (&str, &[&str]) = if deleted {
        ("product.deleted", &[])
    } else {
        ("product.updated", changed_fields)
    };
    capture_repeatable_in_tx(
        tx,
        event_type,
        sku,
        &store_id,
        serde_json::json!({
            "sku": sku,
            "id": product_id,
            "version": version,
            "changed_fields": fields,
        }),
    )
}

/// Capture `product.updated` naming one `field` for a change to a
/// product sub-entity (tax-rate assignment, category unlink,
/// variants) inside the caller's transaction. The product row
/// itself may not bump `version` for these writes, so identity and
/// version are read as state, exactly as the attributes seat does.
/// A missing product captures nothing: the caller's own write
/// refuses or no-ops on its own terms, and inventing an event for
/// a product that does not exist would announce a phantom.
/// Connection-typed (not `Transaction`) so join-or-own writers
/// whose caller already holds the transaction can capture inside
/// it; a `&Transaction` coerces at every other seat.
pub(crate) fn capture_product_field_in_tx(
    conn: &rusqlite::Connection,
    sku: &str,
    field: &str,
) -> Result<(), CoreError> {
    let row: Option<(String, i64)> = conn
        .query_row(
            "SELECT id, version FROM products WHERE sku = ?1",
            params![sku],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((product_id, version)) = row {
        capture_product_in_tx(conn, sku, &product_id, version, &[field], false)?;
    }
    Ok(())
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
    primary_store_id(tx)
}

/// This database's primary location, else the single-store
/// `'default'` — the tail of the money fallback chain, and the
/// whole chain for stock/product capture, whose seats name no
/// sale row to derive a store from.
fn primary_store_id(tx: &rusqlite::Connection) -> Result<String, CoreError> {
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
    let occurred_at = now_rfc3339_millis();
    let body = envelope_body(
        &event_id,
        event_type,
        &occurred_at,
        store_id,
        entity_id,
        data,
    );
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

/// Capture a repeatable v1.1 event, coalescing into the existing
/// same-`(type, entity_id)` row that has no delivery rows yet:
/// latest body and `occurred_at` under the same event id, so a
/// burst inside one poll window is one delivery of the latest
/// state. Once every prior row has fanned out (a delivery row
/// exists), capture inserts a fresh event — a fanned-out body is
/// byte-identical on every attempt and is never rewritten.
///
/// One exception to latest-body-wins: `data.changed_fields`
/// unions across coalesced captures (first-seen order, deduped).
/// One UI product save spans three transactions (update, tax
/// rates, attributes) with disjoint field sets; replacing the
/// list would drop the earlier transactions' fields from the
/// only event a receiver sees, so the coalesced event names
/// every field the save touched. Scalar state (version, qty)
/// still latest-wins.
fn capture_repeatable_in_tx(
    tx: &rusqlite::Connection,
    event_type: &str,
    entity_id: &str,
    store_id: &str,
    data: serde_json::Value,
) -> Result<(), CoreError> {
    let occurred_at = now_rfc3339_millis();
    let existing: Option<(String, String)> = tx
        .query_row(
            "SELECT e.id, e.body FROM webhook_events e \
             WHERE e.type = ?1 AND e.entity_id = ?2 \
             AND NOT EXISTS (SELECT 1 FROM webhook_deliveries d \
                             WHERE d.event_id = e.id) \
             ORDER BY e.occurred_at DESC, e.id DESC LIMIT 1",
            params![event_type, entity_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((event_id, old_body)) = existing {
        let mut data = data;
        union_changed_fields(&old_body, &mut data);
        let body = envelope_body(
            &event_id,
            event_type,
            &occurred_at,
            store_id,
            entity_id,
            data,
        );
        tx.execute(
            "UPDATE webhook_events \
             SET body = ?1, occurred_at = ?2, store_id = ?3 \
             WHERE id = ?4",
            params![body, occurred_at, store_id, event_id],
        )?;
        return Ok(());
    }
    let event_id = format!("evt_{}", crate::new_id());
    let body = envelope_body(
        &event_id,
        event_type,
        &occurred_at,
        store_id,
        entity_id,
        data,
    );
    tx.execute(
        "INSERT INTO webhook_events \
         (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
         VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6)",
        params![event_id, event_type, entity_id, store_id, occurred_at, body],
    )?;
    Ok(())
}

/// Union the coalesced-away body's `data.changed_fields` into the
/// new capture's list, first-seen order, deduped. A body without
/// the list (stock events) or an unparseable stored body leaves
/// the new list untouched — capture must not fail a mutation over
/// a field-name merge.
fn union_changed_fields(old_body: &str, data: &mut serde_json::Value) {
    let Ok(old) = serde_json::from_str::<serde_json::Value>(old_body) else {
        return;
    };
    let (Some(old_fields), Some(new_fields)) = (
        old["data"]["changed_fields"].as_array(),
        data["changed_fields"].as_array_mut(),
    ) else {
        return;
    };
    let mut merged = old_fields.clone();
    for field in new_fields.iter() {
        if !merged.contains(field) {
            merged.push(field.clone());
        }
    }
    *new_fields = merged;
}

fn now_rfc3339_millis() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// The canonical envelope bytes stored with the event row.
fn envelope_body(
    event_id: &str,
    event_type: &str,
    occurred_at: &str,
    store_id: &str,
    entity_id: &str,
    data: serde_json::Value,
) -> String {
    serde_json::json!({
        "id": event_id,
        "type": event_type,
        "occurred_at": occurred_at,
        "store_id": store_id,
        "entity_id": entity_id,
        "data": data,
    })
    .to_string()
}

#[cfg(test)]
#[path = "webhook_capture_tests.rs"]
mod tests;
