//! KDS (Kitchen Display System) CRUD - order ticket lifecycle.
//!
//! F-011 split: the impl-Store groups moved to sibling part modules
//! (kds_orders, kds_lines, kds_devices, kds_ops), declared below; the
//! crate public API and every downstream path are unchanged. The parent
//! keeps the shared transactional creation cores and row mappers that
//! more than one part calls (private visibility reaches all children).
//!
//! Invariants: order-line transitions are enforced by an explicit
//! allowed() state machine; pairing tokens are stored hashed; fanout
//! tickets are normalized via kds_order_targets (no duplicates).

/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B final: kds deep read)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: clean — both format!-SQL sites interpolate only match-derived internal timestamp columns (verified injection-safe, closes B5-part-6 flag); transitions enforced by explicit state machines at BOTH levels — line items AND orders (the original INFO 'order-level updates lack the same machine' is STALE, corrected 2026-10-04: `update_kds_status` (crates/kasirmu-core/src/db/kds_orders.rs:389) is forward-only `pending → preparing → ready → served` plus `cancelled` from any active state, rejects regressions with Validation, treats `served`/`cancelled` as terminal, makes a same-state replay a no-op that preserves started_at, and is a compare-and-set (C18) so a competing transition cannot be overwritten); pairing tokens stored hashed; prep_time clamped >=0; fanout normalized via kds_order_targets (no duplicate tickets); stale devices auto-deactivated with logging
next: none | perf: queue filter in Rust post-query, fine at KDS scale
*/

use crate::db::Store;
use crate::error::CoreError;
use crate::{CreateKdsLineItemInput, CreateKdsOrderInput, KdsLineItem, KdsModifier, KdsOrder};
use rusqlite::OptionalExtension;
use rusqlite::params;

// F-011 split: cohesive impl-Store groups moved to sibling part files;
// child-module wiring below keeps every downstream path unchanged.
// `pub` (not crate-private) so the query-plan probe in
// `tests/integration/query_plan_probe.rs` can import the ticket-list SQL
// constants; the probe is a separate crate and reaches only `pub` items. This
// module is itself only reachable as `db::kds::kds_orders`, inside the
// already-public `db::kds`, so no new surface becomes reachable.
#[path = "kds_orders.rs"]
pub mod kds_orders;

#[path = "kds_lines.rs"]
mod kds_lines;

#[path = "kds_devices.rs"]
mod kds_devices;

#[path = "kds_ops.rs"]
mod kds_ops;

// Shared transactional creation cores and row mappers used by more than
// one part module stay in the parent; private items here remain visible
// to every child part (visibility semantics unchanged).

impl Store<'_> {
    fn row_to_kds_order(row: &rusqlite::Row) -> rusqlite::Result<KdsOrder> {
        Ok(KdsOrder {
            id: row.get("id")?,
            sale_id: row.get("sale_id")?,
            store_id: row.get("store_id")?,
            target_instance_id: row.get("target_instance_id")?,
            status: row.get("status")?,
            items_summary: row.get("items_summary")?,
            item_count: row.get("item_count")?,
            display_number: row.get("display_number")?,
            ticket_prefix: row.get("ticket_prefix")?,
            received_at: row.get("received_at")?,
            started_at: row.get("started_at")?,
            ready_at: row.get("ready_at")?,
            served_at: row.get("served_at")?,
            prep_time_seconds: row.get("prep_time_seconds")?,
            kitchen_zone: row.get("kitchen_zone")?,
            notes: row.get("notes")?,
            table_number: row.get("table_number")?,
            priority: crate::db::exact_bool_row("priority", row.get("priority")?)?,
        })
    }

    /// Same as [`Store::create_kds_order_fanout`] but inside a caller-owned
    /// transaction, so a multi-zone fanout commits atomically (a failure on
    /// one zone rolls back the whole set instead of leaving partial tickets).
    fn create_kds_order_fanout_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        input: CreateKdsOrderInput,
        target_instance_ids: &[String],
    ) -> Result<KdsOrder, CoreError> {
        let primary_target = target_instance_ids.first().map(String::as_str);
        let order = self.create_kds_order_with_target_in_tx(tx, input, primary_target)?;
        for target_instance_id in target_instance_ids {
            tx.execute(
                "INSERT OR IGNORE INTO kds_order_targets (kds_order_id, target_instance_id) VALUES (?1, ?2)",
                params![order.id, target_instance_id],
            )?;
        }
        Ok(order)
    }

    fn create_kds_order_with_target(
        &self,
        input: CreateKdsOrderInput,
        target_instance_id: Option<&str>,
    ) -> Result<KdsOrder, CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let order = self.create_kds_order_with_target_in_tx(&tx, input, target_instance_id)?;
        tx.commit()?;
        Ok(order)
    }

    fn create_kds_order_with_target_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        input: CreateKdsOrderInput,
        target_instance_id: Option<&str>,
    ) -> Result<KdsOrder, CoreError> {
        if input.sale_id.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "sale_id",
                message: "sale_id must not be empty".into(),
            });
        }
        if input.items_summary.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "items_summary",
                message: "items_summary must not be empty".into(),
            });
        }
        if input.item_count <= 0 {
            return Err(CoreError::Validation {
                field: "item_count",
                message: "item_count must be positive".into(),
            });
        }

        let id = uuid::Uuid::now_v7().to_string();
        // REP-03: the daily counter rolls over on the STORE-LOCAL day, not
        // UTC — a UTC+7 kitchen would otherwise reset its ticket numbers at
        // 07:00 local. Reuses the validated fixed-offset contract shared by
        // every date-bucketed query (falls back to UTC when the store has
        // no primary profile or an IANA name core cannot interpret).
        let tz = self.tz_modifier();
        let today: String = self.conn.query_row(
            &format!("SELECT strftime('%Y-%m-%d', 'now', '{tz}')"),
            [],
            |row| row.get(0),
        )?;
        let store_key = input.store_id.as_deref().unwrap_or("");

        // Upsert the daily counter, keyed by (date, store) so each store's
        // tickets start at #1 daily. '' = legacy single-store rows.
        tx.execute(
            "INSERT INTO kds_daily_counters (date, store_id, counter) VALUES (?1, ?2, 1)
             ON CONFLICT(date, store_id) DO UPDATE SET counter = counter + 1",
            params![today, store_key],
        )?;

        // Read back the counter.
        let display_number: i64 = tx.query_row(
            "SELECT counter FROM kds_daily_counters WHERE date = ?1 AND store_id = ?2",
            params![today, store_key],
            |row| row.get(0),
        )?;

        let now = chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();

        // W2-A: the prefix is a fact ABOUT THIS TICKET, not a display-time
        // lookup. `locations.ticket_prefix` is the config; a chit already in the
        // kitchen tray must keep the label it was given, so the value in force
        // now is copied onto the row - the same reason display_number below is
        // a frozen counter read rather than a re-derived one (D16). Read through
        // the landed getter INSIDE this transaction: the prefix a ticket gets is
        // the one the same tx would have written. No store id (legacy single-
        // store callers) means no prefix: there is no location to ask, and
        // guessing the primary would relabel tickets for another branch.
        let ticket_prefix = match input.store_id.as_deref() {
            Some(store_id) => self.location_ticket_prefix(store_id)?.unwrap_or_default(),
            None => String::default(),
        };
        tx.execute(
            "INSERT INTO kds_orders (id, sale_id, store_id, target_instance_id, status, items_summary, item_count,
                                     display_number, received_at, kitchen_zone, notes, table_number, priority, ticket_prefix)
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                id,
                input.sale_id,
                input.store_id,
                target_instance_id,
                input.items_summary,
                input.item_count,
                display_number,
                now,
                input.kitchen_zone,
                input.notes,
                input.table_number,
                input.priority,
                ticket_prefix,
            ],
        )?;

        // Read back (within the caller's transaction so the whole fanout
        // commits atomically).
        let mut stmt = tx.prepare(
            "SELECT id, sale_id, store_id, target_instance_id, status, items_summary, item_count, display_number,
                    received_at, started_at, ready_at, served_at,
                    prep_time_seconds, kitchen_zone, notes, table_number, priority, ticket_prefix
             FROM kds_orders WHERE id = ?1",
        )?;
        let order = stmt.query_row(params![id], Self::row_to_kds_order)?;
        Ok(order)
    }

    fn row_to_kds_line_item(row: &rusqlite::Row) -> rusqlite::Result<KdsLineItem> {
        let modifiers_json: Option<String> = row.get("modifiers_json")?;
        // Fail CLOSED. NULL (and the empty string the write path never stores)
        // is the legitimate "no modifiers" sentinel; an unreadable blob is NOT,
        // because defaulting it to `[]` made a corrupt row indistinguishable
        // from a plain item — the kitchen screen then silently dropped "no
        // onions". Same shape as MOD-A's silently-empty BOM list: the empty
        // collection is the code path for a DIFFERENT, wrong semantic. Surface
        // the decode failure instead, using the `row_to_product` idiom.
        let modifiers: Vec<KdsModifier> = match modifiers_json {
            Some(json) if !json.is_empty() => serde_json::from_str(&json).map_err(|e| {
                rusqlite::Error::ToSqlConversionFailure(
                    std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()).into(),
                )
            })?,
            _ => vec![],
        };
        Ok(KdsLineItem {
            id: row.get("id")?,
            kds_order_id: row.get("kds_order_id")?,
            sku: row.get("sku")?,
            display_name: row.get("display_name")?,
            qty: row.get("qty")?,
            course: row.get("course")?,
            modifiers,
            line_position: row.get("line_position")?,
            item_status: row.get("item_status")?,
            started_at: row.get("started_at")?,
            ready_at: row.get("ready_at")?,
            served_at: row.get("served_at")?,
            created_at: row.get("created_at")?,
        })
    }

    /// Internal: Insert line items inside an existing transaction.
    ///
    /// Used by both `create_kds_line_items` (for initial creation) and
    /// `update_kds_order_items` (for replacement after deletion).
    fn create_kds_line_items_in_tx(
        tx: &rusqlite::Transaction<'_>,
        order_id: &str,
        items: &[CreateKdsLineItemInput],
    ) -> Result<Vec<KdsLineItem>, CoreError> {
        if items.is_empty() {
            return Ok(vec![]);
        }
        // Same qty contract derive_kds_summary enforces for the count:
        // refuse by name here so the create door never answers a bad
        // quantity with the schema CHECK as a raw Db error, and no
        // partial batch lands before the bad line.
        for item in items {
            if item.qty <= 0 {
                return Err(CoreError::Validation {
                    field: "qty",
                    message: format!("kds line quantity must be positive, got {}", item.qty),
                });
            }
        }
        let now = chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();
        let mut ids = Vec::with_capacity(items.len());

        for (i, item) in items.iter().enumerate() {
            let id = uuid::Uuid::now_v7().to_string();
            let modifiers_json = if item.modifiers.is_empty() {
                None
            } else {
                Some(
                    serde_json::to_string(&item.modifiers).map_err(|e| CoreError::Validation {
                        field: "modifiers",
                        message: format!("serializing modifiers: {e}"),
                    })?,
                )
            };
            // `try_from` rather than `as i64`, same reasoning as the line index
            // in `create_inventory_transaction`: a wrapped `line_position` would
            // reorder the kitchen ticket silently.
            let line_position = i64::try_from(i).map_err(|_| CoreError::Validation {
                field: "line_position",
                message: format!("line index {i} exceeds i64"),
            })?;
            tx.execute(
                "INSERT INTO kds_line_items
                    (id, kds_order_id, sku, display_name, qty, course, modifiers_json,
                     line_position, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    id,
                    order_id,
                    item.sku,
                    item.display_name,
                    item.qty,
                    item.course,
                    modifiers_json,
                    line_position,
                    now,
                ],
            )?;
            ids.push(id);
        }

        // Read back the inserted items.
        let placeholders: Vec<String> = (0..ids.len()).map(|_| "?".to_string()).collect();
        let sql = format!(
            "SELECT id, kds_order_id, sku, display_name, qty, course, modifiers_json,
                    line_position, item_status, started_at, ready_at, served_at, created_at
             FROM kds_line_items WHERE id IN ({})
             ORDER BY line_position",
            placeholders.join(",")
        );
        let mut stmt = tx.prepare(&sql)?;
        let params_refs: Vec<&dyn rusqlite::types::ToSql> = ids
            .iter()
            .map(|s| s as &dyn rusqlite::types::ToSql)
            .collect();
        let rows = stmt.query_map(params_refs.as_slice(), Self::row_to_kds_line_item)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Ingest or replicate a KDS order and its line items into local SQLite (multi-terminal sync).
    ///
    /// Uses an explicit rusqlite transaction (INV-2) and upserts the order and line items
    /// so that orders placed on another POS terminal appear locally.
    pub fn ingest_kds_order(
        &self,
        order: &KdsOrder,
        lines: &[KdsLineItem],
        targets: &[String],
    ) -> Result<(), CoreError> {
        // Identity gate BEFORE the transaction: ingest exact-matches
        // these strings as primary/foreign keys, so a blank, padded or
        // control-bearing order/sale/store/line/target identity names a
        // row that does not exist while the phantom-sale insert below
        // would still mint its parent. No producer pads or embeds
        // controls in an identity it minted; that shape is wire drift.
        // Inline at the seat, not a new helper: the identity census
        // (verify-identity-helpers.py) keeps trim/blank logic singular.
        let mut identities = vec![
            ("kds_order_id", order.id.as_str()),
            ("sale_id", order.sale_id.as_str()),
        ];
        if let Some(store_id) = &order.store_id {
            identities.push(("store_id", store_id));
        }
        if let Some(target) = &order.target_instance_id {
            identities.push(("target_instance_id", target));
        }
        for line in lines {
            identities.extend([
                ("kds_line_id", line.id.as_str()),
                ("kds_order_id", line.kds_order_id.as_str()),
                ("sku", line.sku.as_str()),
            ]);
        }
        identities.extend(targets.iter().map(|v| ("target_instance_id", v.as_str())));
        for (field, value) in identities {
            if value.trim().is_empty()
                || value.trim() != value
                || value.chars().any(char::is_control)
            {
                return Err(CoreError::Validation {
                    field,
                    message: format!(
                        "{field} must be a non-empty, unpadded identity without control characters"
                    ),
                });
            }
        }
        let tx = self.conn.unchecked_transaction()?;

        // Ensure the parent sale row exists so the FOREIGN KEY(sale_id) REFERENCES sales(id)
        // constraint is satisfied on secondary / KDS tablet terminals.
        tx.execute(
            "INSERT OR IGNORE INTO sales (id, total_minor, currency, line_count, status)
             VALUES (?1, 0, 'IDR', 0, 'completed')",
            params![order.sale_id],
        )?;

        // ── Progress must never move backwards ─────────────────────────────
        // LAN ingest is at-least-once: the offline replay buffer hands a
        // reconnecting peer every buffered event again, and a discovery
        // snapshot can be older than progress this terminal already recorded
        // (a bump whose broadcast the serving POS missed). `update_kds_status`
        // refuses regressions and treats a same-state replay as a no-op that
        // preserves `started_at`; a blind INSERT OR REPLACE here undid exactly
        // that, resetting a ready ticket to pending, wiping its timestamps and
        // restarting every line. Ingest therefore merges: content columns come
        // from the payload, while the status/timestamp block keeps whichever
        // side is further along and a NULL never clears a stamped timestamp.
        let local_order: Option<KdsProgress> = tx
            .query_row(
                "SELECT status, started_at, ready_at, served_at, prep_time_seconds FROM kds_orders WHERE id = ?1",
                params![order.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let (merged_status, merged_started, merged_ready, merged_served, merged_prep) =
            merge_kds_progress(
                local_order.as_ref(),
                (
                    order.status.as_str(),
                    order.started_at.clone(),
                    order.ready_at.clone(),
                    order.served_at.clone(),
                    order.prep_time_seconds,
                ),
            );

        tx.execute(
            "INSERT INTO kds_orders (
                id, sale_id, store_id, target_instance_id, status, items_summary, item_count,
                display_number, received_at, started_at, ready_at, served_at,
                prep_time_seconds, kitchen_zone, notes, table_number, priority, ticket_prefix
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
            ON CONFLICT (id) DO UPDATE SET
                store_id = excluded.store_id,
                target_instance_id = excluded.target_instance_id,
                items_summary = excluded.items_summary,
                item_count = excluded.item_count,
                display_number = excluded.display_number,
                kitchen_zone = excluded.kitchen_zone,
                notes = excluded.notes,
                table_number = excluded.table_number,
                priority = excluded.priority,
                ticket_prefix = excluded.ticket_prefix,
                status = ?5,
                started_at = ?10,
                ready_at = ?11,
                served_at = ?12,
                prep_time_seconds = ?13",
            params![
                order.id,
                order.sale_id,
                order.store_id,
                order.target_instance_id,
                merged_status,
                order.items_summary,
                order.item_count,
                order.display_number,
                order.received_at,
                merged_started,
                merged_ready,
                merged_served,
                merged_prep,
                order.kitchen_zone,
                order.notes,
                order.table_number,
                order.priority,
                order.ticket_prefix,
            ],
        )?;

        for item in lines {
            let modifiers_json =
                serde_json::to_string(&item.modifiers).unwrap_or_else(|_| "[]".to_string());
            let local_line: Option<KdsProgress> = tx
                .query_row(
                    "SELECT item_status, started_at, ready_at, served_at, 0 FROM kds_line_items WHERE id = ?1",
                    params![item.id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;
            let (merged_status, merged_started, merged_ready, merged_served, _) =
                merge_kds_progress(
                    local_line.as_ref(),
                    (
                        item.item_status.as_str(),
                        item.started_at.clone(),
                        item.ready_at.clone(),
                        item.served_at.clone(),
                        0,
                    ),
                );
            tx.execute(
                "INSERT INTO kds_line_items (
                    id, kds_order_id, sku, display_name, qty, course, modifiers_json,
                    line_position, item_status, started_at, ready_at, served_at, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                ON CONFLICT (id) DO UPDATE SET
                    kds_order_id = excluded.kds_order_id,
                    sku = excluded.sku,
                    display_name = excluded.display_name,
                    qty = excluded.qty,
                    course = excluded.course,
                    modifiers_json = excluded.modifiers_json,
                    line_position = excluded.line_position,
                    item_status = ?9,
                    started_at = ?10,
                    ready_at = ?11,
                    served_at = ?12",
                params![
                    item.id,
                    item.kds_order_id,
                    item.sku,
                    item.display_name,
                    item.qty,
                    item.course,
                    modifiers_json,
                    item.line_position,
                    merged_status,
                    merged_started,
                    merged_ready,
                    merged_served,
                    item.created_at,
                ],
            )?;
        }

        for target in targets {
            tx.execute(
                "INSERT OR IGNORE INTO kds_order_targets (kds_order_id, target_instance_id) VALUES (?1, ?2)",
                params![order.id, target],
            )?;
        }

        tx.commit()?;
        Ok(())
    }
}

/// The status/timestamp block of a KDS order or line as stored locally.
///
/// `(status, started_at, ready_at, served_at, prep_time_seconds)`; the last
/// field is always zero for a line item, which has no prep timer.
type KdsProgress = (String, Option<String>, Option<String>, Option<String>, i64);

/// Rank of a KDS status in the kitchen workflow (higher means further along).
///
/// `served` and `cancelled` share the top rank because both end the ticket: a
/// later snapshot may not move a cancelled ticket into `served` or back again.
fn kds_progress_rank(status: &str) -> u8 {
    match status {
        "pending" => 0,
        "preparing" => 1,
        "ready" => 2,
        "served" | "cancelled" => 3,
        _ => 0,
    }
}

/// Merge the progress block of one ingested ticket or line with the row on disk.
///
/// LAN ingest is at-least-once (the offline replay buffer replays every
/// buffered event to a reconnecting peer, and a discovery snapshot can lag
/// this terminal), so ingest may only ever move a ticket forward. The further
/// status wins; a NULL in the winning block is filled from the loser instead of
/// clearing a stamped timestamp, and the prep timer keeps the larger value.
fn merge_kds_progress(
    local: Option<&KdsProgress>,
    incoming: (&str, Option<String>, Option<String>, Option<String>, i64),
) -> KdsProgress {
    let Some((local_status, local_started, local_ready, local_served, local_prep)) = local else {
        return (
            incoming.0.to_owned(),
            incoming.1,
            incoming.2,
            incoming.3,
            incoming.4,
        );
    };
    if kds_progress_rank(incoming.0) > kds_progress_rank(local_status) {
        (
            incoming.0.to_owned(),
            incoming.1.or_else(|| local_started.clone()),
            incoming.2.or_else(|| local_ready.clone()),
            incoming.3.or_else(|| local_served.clone()),
            incoming.4.max(*local_prep),
        )
    } else {
        (
            local_status.clone(),
            local_started.clone().or(incoming.1),
            local_ready.clone().or(incoming.2),
            local_served.clone().or(incoming.3),
            (*local_prep).max(incoming.4),
        )
    }
}

#[cfg(test)]
#[path = "kds_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "kds_orders_dynamic_where_tests.rs"]
mod dynamic_where_tests;

#[cfg(test)]
#[path = "kds_lines_tests.rs"]
mod lines_tests;
