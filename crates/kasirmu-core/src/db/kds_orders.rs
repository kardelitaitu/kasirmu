//! KDS order lifecycle - creation, queries, and status/item updates.
//!
//! Key functions: `create_kds_order` (plus routed/fanout variants),
//! `list_kds_orders`(+_`for_instance`), instance-visibility filtering,
//! `get_kds_order`(+_`by_sale`), `update_kds_order_items`, `update_kds_status`,
//! and the queue getters.
//!
//! Invariants: creation cores shared with the fanout path live in the
//! parent module (private visibility reaches all child parts); fanout
//! tickets are normalized via `kds_order_targets` so each zone gets
//! exactly one ticket; instance scoping is defense-in-depth.

use crate::db::Store;
use crate::error::CoreError;
use crate::{CreateKdsOrderInput, KdsOrder, KdsStatus};
use rusqlite::params;
use rusqlite::{Transaction, TransactionBehavior};

// -- Hoisted SQL -------------------------------------------------------
//
// `kds_orders` is a LARGE table: served and cancelled tickets accumulate
// forever while the board holds one service period, so a lost index seek on a
// queue read is paid by every kitchen display on every refresh. The static
// text of the three readers is hoisted to `pub` constants for the same reason
// as `DAILY_REVENUE_SQL` (`db/reports/revenue.rs`): the query-plan probe
// (`tests/integration/query_plan_probe.rs`) is a SEPARATE crate, so it can
// only import `pub` items, and a probe that holds its own COPY of a query
// stays green when the real one is reshaped back into the scanning form. This
// module is reached as `kasirmu_core::db::kds::kds_orders` (`db/kds.rs`
// declares the part module publicly), so these constants add no new surface.
//
// These readers are ASSEMBLED per call - `list_kds_orders` appends an optional
// status filter, `get_kds_queue` an optional zone filter - so only the static
// base can be shared. The product appends the same fragments in the same
// order it always did; nothing about the emitted SQL changed.

/// The active-queue ordering: status priority, then oldest ticket first.
const KDS_QUEUE_ORDER_BY: &str = " ORDER BY
                CASE status
                    WHEN 'pending' THEN 1
                    WHEN 'preparing' THEN 2
                    WHEN 'ready' THEN 3
                END,
                received_at ASC";

/// Base of `Store::list_kds_orders`: every ticket, before the optional
/// ` WHERE status = ?1` and the always-appended ` ORDER BY received_at DESC`.
pub const LIST_KDS_ORDERS_BASE_SQL: &str = "SELECT id, sale_id, store_id, target_instance_id, status, items_summary, item_count, display_number,
                    received_at, started_at, ready_at, served_at,
                    prep_time_seconds, kitchen_zone, notes, table_number, priority, ticket_prefix
             FROM kds_orders";

/// Base of `Store::get_kds_queue`: the active queue, before the optional zone
/// filter and `KDS_QUEUE_ORDER_BY`.
///
/// This is the query whose own doc names `idx_kds_orders_status_received`
/// (`20260904_kds_indexes.sql`).
pub const KDS_QUEUE_BASE_SQL: &str = "SELECT id, sale_id, store_id, target_instance_id, status, items_summary, item_count, display_number,
                    received_at, started_at, ready_at, served_at,
                    prep_time_seconds, kitchen_zone, notes, table_number, priority, ticket_prefix
             FROM kds_orders
             WHERE status IN ('pending', 'preparing', 'ready')";

/// Is `event` no later than `local`? Both are RFC 3339; an unparsable pair counts as
/// "not newer", so an unreadable stamp cannot un-serve a ticket.
fn event_not_newer_than(event: &str, local: &str) -> bool {
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
    match (parse(event), parse(local)) {
        (Some(event), Some(local)) => event <= local,
        _ => true,
    }
}

impl Store<'_> {
    /// Create a KDS order from input, auto-incrementing the display number per day.
    pub fn create_kds_order(&self, input: CreateKdsOrderInput) -> Result<KdsOrder, CoreError> {
        self.create_kds_order_with_target(input, None)
    }

    /// Create a KDS order and persist the topology-selected target instance.
    pub fn create_kds_order_routed(
        &self,
        input: CreateKdsOrderInput,
        target_instance_id: Option<&str>,
    ) -> Result<KdsOrder, CoreError> {
        let targets = target_instance_id
            .map(str::to_owned)
            .into_iter()
            .collect::<Vec<_>>();
        self.create_kds_order_fanout(input, &targets)
    }

    /// Create one KDS order and attach zero or more delivery targets.
    ///
    /// The order remains unique per sale/zone; fan-out is represented by the
    /// normalized `kds_order_targets` table rather than duplicate orders.
    pub fn create_kds_order_fanout(
        &self,
        input: CreateKdsOrderInput,
        target_instance_ids: &[String],
    ) -> Result<KdsOrder, CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let order = self.create_kds_order_fanout_in_tx(&tx, input, target_instance_ids)?;
        tx.commit()?;
        Ok(order)
    }

    /// List KDS orders, optionally filtered by status. Ordered by `received_at` DESC.
    pub fn list_kds_orders(&self, status_filter: Option<&str>) -> Result<Vec<KdsOrder>, CoreError> {
        let mut sql = String::from(LIST_KDS_ORDERS_BASE_SQL);
        let params: Vec<Box<dyn rusqlite::types::ToSql>> = if let Some(s) = status_filter {
            sql.push_str(" WHERE status = ?1");
            vec![Box::new(s.to_owned())]
        } else {
            vec![]
        };
        sql.push_str(" ORDER BY received_at DESC");

        let mut stmt = self.conn.prepare(&sql)?;
        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().map(std::convert::AsRef::as_ref).collect();
        let rows = stmt.query_map(param_refs.as_slice(), Self::row_to_kds_order)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Visibility condition pushed into SQL (PERF-KDS-02).
    ///
    /// Mirrors [`Self::order_visible_to_instance`] exactly: an order is
    /// visible when it has NO targeting rows and is untargeted (legacy
    /// rows stay visible everywhere) or when an explicit target row names
    /// `instance_id`. Applied as a WHERE fragment so list/queue queries
    /// filter in one indexed pass instead of issuing per-order COUNT
    /// queries (the N+1).
    ///
    /// Returns a bare parenthesised condition with NO leading `WHERE` or
    /// `AND`, so a caller cannot depend on one existing. It previously
    /// began with `" AND ("`, which made `list_kds_orders_for_instance`
    /// emit `FROM kds_orders AND (...)` whenever `status_filter` was
    /// `None` — the default KDS listing call, so SQLite rejected it with
    /// `near "AND": syntax error` rather than returning unfiltered rows.
    /// Callers now join their conditions into a single `WHERE`.
    fn instance_visibility_condition_sql() -> &'static str {
        "(
            (
                NOT EXISTS (
                    SELECT 1 FROM kds_order_targets t
                    WHERE t.kds_order_id = kds_orders.id
                )
                AND (
                    kds_orders.target_instance_id IS NULL
                    OR kds_orders.target_instance_id = :iid
                )
            )
            OR EXISTS (
                SELECT 1 FROM kds_order_targets t2
                WHERE t2.kds_order_id = kds_orders.id
                  AND t2.target_instance_id = :iid
            )
        )"
    }

    /// List orders visible to one KDS workspace instance.
    ///
    /// Legacy orders without a target remain visible to every instance.
    /// Instance filtering happens in SQL (PERF-KDS-02), not per row.
    pub fn list_kds_orders_for_instance(
        &self,
        status_filter: Option<&str>,
        instance_id: &str,
    ) -> Result<Vec<KdsOrder>, CoreError> {
        let mut conditions: Vec<&str> = Vec::new();
        if status_filter.is_some() {
            conditions.push("status = :status");
        }
        conditions.push(Self::instance_visibility_condition_sql());
        let mut sql = String::from(LIST_KDS_ORDERS_BASE_SQL);
        sql.push_str(" WHERE ");
        sql.push_str(&conditions.join(" AND"));
        sql.push_str(" ORDER BY received_at DESC");

        // Bind only parameters the assembled SQL actually references —
        // rusqlite rejects a bound name the statement does not contain.
        let status_param: Option<&str> = status_filter;
        let mut binds: Vec<(&str, &dyn rusqlite::types::ToSql)> = vec![(":iid", &instance_id)];
        if let Some(s) = &status_param {
            binds.push((":status", s));
        }

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(binds.as_slice(), Self::row_to_kds_order)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Return an order only when it is visible to the requested KDS instance.
    ///
    /// A targeted order is hidden from every other instance, including direct
    /// lookups; legacy untargeted orders remain visible for compatibility.
    pub fn get_kds_order_for_instance(
        &self,
        id: &str,
        instance_id: &str,
    ) -> Result<Option<KdsOrder>, CoreError> {
        let Some(order) = self.get_kds_order(id)? else {
            return Ok(None);
        };
        Ok(self
            .order_visible_to_instance(&order, instance_id)?
            .then_some(order))
    }

    /// Require that a KDS order belongs to the current instance.
    ///
    /// Inaccessible orders deliberately return `NotFound` rather than an
    /// authorization detail so a direct IPC caller cannot probe another
    /// display's ticket IDs.
    pub fn ensure_kds_order_visible_to_instance(
        &self,
        id: &str,
        instance_id: &str,
    ) -> Result<(), CoreError> {
        if self.get_kds_order_for_instance(id, instance_id)?.is_some() {
            Ok(())
        } else {
            Err(CoreError::NotFound {
                entity: "kds_order",
                id: id.to_owned(),
            })
        }
    }

    fn order_visible_to_instance(
        &self,
        order: &KdsOrder,
        instance_id: &str,
    ) -> Result<bool, CoreError> {
        let target_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM kds_order_targets WHERE kds_order_id = ?1",
            params![order.id],
            |row| row.get(0),
        )?;
        if target_count > 0 {
            let matching_target: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM kds_order_targets WHERE kds_order_id = ?1 AND target_instance_id = ?2",
                params![order.id, instance_id],
                |row| row.get(0),
            )?;
            return Ok(matching_target > 0);
        }
        Ok(order
            .target_instance_id
            .as_deref()
            .is_none_or(|target| target == instance_id))
    }

    /// Get a single KDS order by its id.
    pub fn get_kds_order(&self, id: &str) -> Result<Option<KdsOrder>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, sale_id, store_id, target_instance_id, status, items_summary, item_count, display_number,
                    received_at, started_at, ready_at, served_at,
                    prep_time_seconds, kitchen_zone, notes, table_number, priority, ticket_prefix
             FROM kds_orders WHERE id = ?1",
        )?;
        let result = stmt.query_row(params![id], Self::row_to_kds_order);
        match result {
            Ok(order) => Ok(Some(order)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Get the KDS orders originating from one sale (one per kitchen zone
    /// when the sale's items span multiple zones).
    pub fn get_kds_orders_by_sale(&self, sale_id: &str) -> Result<Vec<KdsOrder>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, sale_id, store_id, target_instance_id, status, items_summary, item_count, display_number,
                    received_at, started_at, ready_at, served_at,
                    prep_time_seconds, kitchen_zone, notes, table_number, priority, ticket_prefix
             FROM kds_orders WHERE sale_id = ?1",
        )?;
        let rows = stmt.query_map(params![sale_id], Self::row_to_kds_order)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Update the items (summary + count) on an existing KDS order.
    ///
    /// Used when FOH adds items to an order mid-preparation, or when
    /// kitchen staff correct the items shown on a ticket.
    ///
    /// When `input.line_items` is `Some`, the existing `kds_line_items`
    /// for this order are deleted and replaced with the new ones, and
    /// the summary/count are re-derived from the structured data.
    /// Update an order only when it belongs to the current KDS instance.
    pub fn update_kds_order_items_for_instance(
        &self,
        input: crate::UpdateKdsOrderItemsInput,
        instance_id: &str,
    ) -> Result<KdsOrder, CoreError> {
        self.ensure_kds_order_visible_to_instance(&input.id, instance_id)?;
        self.update_kds_order_items(input)
    }

    /// Update an order status only when it belongs to the current KDS instance.
    pub fn update_kds_status_for_instance(
        &self,
        id: &str,
        new_status: &str,
        instance_id: &str,
    ) -> Result<KdsOrder, CoreError> {
        self.ensure_kds_order_visible_to_instance(id, instance_id)?;
        self.update_kds_status(id, new_status)
    }

    /// Update an order's summary and optionally replace its structured line items.
    ///
    /// When `line_items` are replaced, the per-item workflow state is
    /// PRESERVED: incoming items are matched against existing rows by
    /// `(sku, course)` and inherit the matched item's status and
    /// timestamps, so adding items mid-preparation no longer resets the
    /// kitchen's progress. Unmatched (new) items start `pending`.
    pub fn update_kds_order_items(
        &self,
        input: crate::UpdateKdsOrderItemsInput,
    ) -> Result<KdsOrder, CoreError> {
        // ── Resolve final summary/count ────────────────────────────
        let (final_summary, final_count) = if let Some(ref line_items) = input.line_items {
            if line_items.is_empty() {
                return Err(CoreError::Validation {
                    field: "line_items",
                    message: "line_items must not be empty when provided".into(),
                });
            }
            Store::derive_kds_summary(line_items)?
        } else {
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
            (input.items_summary.clone(), input.item_count)
        };

        let tx = self.conn.unchecked_transaction()?;

        // A missing ticket is `NotFound` with or without structured lines:
        // without this check the line replacement below dies on the
        // `kds_line_items` foreign key and reports a database failure for
        // what is simply an absent order.
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM kds_orders WHERE id = ?1)",
            params![input.id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(CoreError::NotFound {
                entity: "kds_order",
                id: input.id.clone(),
            });
        }

        // ── Replace line items when provided (status-preserving) ───
        if let Some(ref line_items) = input.line_items {
            type LineItemStateTuple = (String, Option<String>, Option<String>, Option<String>);
            // Capture the current per-line workflow state keyed by
            // (sku, course), consuming matches FIFO in position order.
            let mut old_states: std::collections::HashMap<
                (String, Option<String>),
                std::collections::VecDeque<LineItemStateTuple>,
            > = std::collections::HashMap::default();
            {
                let mut stmt = tx.prepare(
                    "SELECT sku, course, item_status, started_at, ready_at, served_at
                     FROM kds_line_items
                     WHERE kds_order_id = ?1
                     ORDER BY line_position",
                )?;
                let mut rows = stmt.query(params![input.id])?;
                while let Some(row) = rows.next()? {
                    let sku: String = row.get(0)?;
                    let course: Option<String> = row.get(1)?;
                    let state = (
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    );
                    old_states
                        .entry((sku, course))
                        .or_default()
                        .push_back(state);
                }
            }
            let carry: Vec<Option<LineItemStateTuple>> = line_items
                .iter()
                .map(|item| {
                    old_states
                        .get_mut(&(item.sku.clone(), item.course.clone()))
                        .and_then(std::collections::VecDeque::pop_front)
                })
                .collect();

            tx.execute(
                "DELETE FROM kds_line_items WHERE kds_order_id = ?1",
                rusqlite::params![input.id],
            )?;
            let inserted = Self::create_kds_line_items_in_tx(&tx, &input.id, line_items)?;
            for (row, state) in inserted.iter().zip(&carry) {
                if let Some((status, started, ready, served)) = state {
                    tx.execute(
                        "UPDATE kds_line_items
                         SET item_status = ?1, started_at = ?2, ready_at = ?3, served_at = ?4
                         WHERE id = ?5",
                        params![status, started, ready, served, row.id],
                    )?;
                }
            }
        }

        tx.execute(
            "UPDATE kds_orders SET items_summary = ?1, item_count = ?2 WHERE id = ?3",
            rusqlite::params![final_summary, final_count, input.id],
        )?;

        tx.commit()?;

        self.get_kds_order(&input.id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "kds_order",
                id: input.id,
            })
    }

    /// Update the status of a KDS order. Automatically sets the corresponding
    /// timestamp field (`started_at`, `ready_at`, `served_at`) based on the new status.
    ///
    /// Transitions are FORWARD-ONLY: `pending → preparing → ready → served`,
    /// plus `cancelled` from any non-terminal state. A regression (e.g. a
    /// stale offline replay moving a served order back to preparing) is
    /// rejected with a `Validation` error so ticket timestamps and the
    /// kitchen queue are never corrupted. `served` and `cancelled` are
    /// terminal. Reaching `served` computes `prep_time_seconds`
    /// (`served_at − started_at`).
    pub fn update_kds_status(&self, id: &str, new_status: &str) -> Result<KdsOrder, CoreError> {
        let valid = KdsStatus::from_str(new_status).is_some();
        if !valid {
            return Err(CoreError::Validation {
                field: "status",
                message: format!("invalid KDS status: {new_status}"),
            });
        }

        // ── State machine: reject regressions + transitions from terminal
        //    states before touching any row (no partial writes).
        let current = self.get_kds_order(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "kds_order",
            id: id.to_owned(),
        })?;
        let allowed = |from: &str, to: &str| match (from, to) {
            // Forward progression.
            ("pending", "preparing") | ("preparing", "ready") | ("ready", "served") => true,
            // Cancellation from any active state.
            ("pending" | "preparing" | "ready", "cancelled") => true,
            // No-op (idempotent replay of the current state).
            (from, to) if from == to => true,
            // Everything else (regressions, terminal-state moves) is invalid.
            _ => false,
        };
        if !allowed(&current.status, new_status) {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "invalid KDS status transition: {} -> {new_status}",
                    current.status
                ),
            });
        }

        // Same-state replay is a true no-op: re-writing the row would
        // overwrite the workflow timestamp (e.g. a re-fired auto-ack or a
        // duplicate offline replay resetting `started_at`) and silently
        // restart the prep timer the board displays.
        if current.status == new_status {
            return Ok(current);
        }

        let now = chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();

        // Compute prep time when the ticket is served: served_at - started_at.
        let prep_time = if new_status == "served" {
            match (current.started_at.as_deref(), Some(now.as_str())) {
                (Some(started), Some(served)) => {
                    let parse = |ts: &str| {
                        chrono::DateTime::parse_from_rfc3339(ts)
                            .map(|dt| dt.with_timezone(&chrono::Utc))
                            .ok()
                    };
                    match (parse(started), parse(served)) {
                        (Some(start), Some(served_dt)) => {
                            let secs = served_dt.signed_duration_since(start).num_seconds();
                            std::cmp::max(0, secs)
                        }
                        _ => current.prep_time_seconds,
                    }
                }
                _ => current.prep_time_seconds,
            }
        } else {
            current.prep_time_seconds
        };

        let timestamp_col = match new_status {
            "preparing" => "started_at",
            "ready" => "ready_at",
            "served" => "served_at",
            _ => "",
        };

        // ── Compare-and-set on the status this transition validated against ──
        // `current` was read before the write lock was taken, so a competing
        // transition can land in between. An unconditional `WHERE id = ?` then
        // overwrites it and reports success -- a lost update on the column that
        // drives the kitchen board and the prep timer. The predicate makes the
        // write conditional on the status still being the one the state machine
        // approved, so a rival that got there first turns this into a refusal.
        // Same shape and same reason as `update_po_status`
        // (`db/purchase_orders.rs:354-365`).
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let rows = if timestamp_col.is_empty() {
            tx.execute(
                "UPDATE kds_orders SET status = ?1, prep_time_seconds = ?2 \
                 WHERE id = ?3 AND status = ?4",
                params![new_status, prep_time, id, current.status],
            )?
        } else {
            let sql = format!(
                "UPDATE kds_orders SET status = ?1, {timestamp_col} = ?2, prep_time_seconds = ?3 \
                 WHERE id = ?4 AND status = ?5"
            );
            tx.execute(
                &sql,
                params![new_status, now, prep_time, id, current.status],
            )?
        };

        if rows == 0 {
            tx.rollback()?;
            return Err(CoreError::Conflict {
                entity: "kds_order",
                field: "status",
            });
        }
        tx.commit()?;

        self.get_kds_order(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "kds_order",
            id: id.to_owned(),
        })
    }

    /// Put a served ticket back on the pass — the Expo screen recall.
    ///
    /// This is the ONE deliberate BACKWARD move in the KDS lifecycle, and it is
    /// deliberately NOT a relaxation of [`Store::update_kds_status`]: that
    /// machine has to stay forward-only so a stale LAN replay of
    /// `KdsSyncEvent::OrderReady`, or a delayed offline replay, can never
    /// resurrect a ticket the pass already cleared. Recall is an operator
    /// decision, so it gets its own writer, its own validation and its own
    /// timestamp reset.
    ///
    /// * only a `served` ticket can be recalled (`Validation` otherwise);
    /// * `to_status` is `preparing` or `ready` — `pending` would discard the
    ///   fact that the kitchen already worked the ticket;
    /// * `served_at` is cleared and `prep_time_seconds` reset, so the ticket
    ///   leaves the recall window and the prep timer restarts from the state
    ///   it returns to;
    /// * the line items that were already ready or served move back with it,
    ///   so the board dots agree with the ticket instead of showing every dish
    ///   done on a ticket that is back in the active column.
    ///
    /// The write is a compare-and-set on `status = 'served'`, the same shape
    /// and the same reason as [`Store::update_kds_status`]: a rival transition
    /// that lands first turns this into a `Conflict` rather than a lost update.
    ///
    /// The caller is the operator path only — the Expo recall button, routed
    /// here by `kasirmu_bridge::kds::update_kds_status_scoped`.
    ///
    /// # Errors
    ///
    /// [`CoreError::NotFound`] when the ticket does not exist,
    /// [`CoreError::Validation`] for a non-served ticket or an unsupported
    /// target state, and [`CoreError::Conflict`] when the ticket stopped being
    /// served between the read and the write.
    pub fn recall_kds_order(&self, id: &str, to_status: &str) -> Result<KdsOrder, CoreError> {
        if !matches!(to_status, "preparing" | "ready") {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "a recalled ticket returns to preparing or ready, not {to_status}"
                ),
            });
        }

        let current = self.get_kds_order(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "kds_order",
            id: id.to_owned(),
        })?;
        if current.status != "served" {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "only a served ticket can be recalled, this one is {}",
                    current.status
                ),
            });
        }

        let now = chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();

        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        // `started_at` restarts only when the ticket goes back to the kitchen;
        // a recall straight to the pass keeps the original prep start so the
        // timer stays honest about how long the food took.
        let rows = if to_status == "preparing" {
            tx.execute(
                "UPDATE kds_orders SET status = ?1, started_at = ?2, ready_at = NULL, \
                 served_at = NULL, prep_time_seconds = 0 WHERE id = ?3 AND status = 'served'",
                params![to_status, now, id],
            )?
        } else {
            tx.execute(
                "UPDATE kds_orders SET status = ?1, ready_at = ?2, served_at = NULL, \
                 prep_time_seconds = 0 WHERE id = ?3 AND status = 'served'",
                params![to_status, now, id],
            )?
        };
        if rows == 0 {
            tx.rollback()?;
            return Err(CoreError::Conflict {
                entity: "kds_order",
                field: "status",
            });
        }

        // The line items follow the ticket back. Without this the board renders
        // a ticket in the active column with every dish already ticked off.
        if to_status == "preparing" {
            tx.execute(
                "UPDATE kds_line_items SET item_status = 'preparing', started_at = ?1, \
                 ready_at = NULL, served_at = NULL \
                 WHERE kds_order_id = ?2 AND item_status IN ('ready', 'served')",
                params![now, id],
            )?;
        } else {
            tx.execute(
                "UPDATE kds_line_items SET item_status = 'ready', ready_at = ?1, \
                 served_at = NULL WHERE kds_order_id = ?2 AND item_status = 'served'",
                params![now, id],
            )?;
        }

        tx.commit()?;

        self.get_kds_order(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "kds_order",
            id: id.to_owned(),
        })
    }

    /// Apply a `KdsSyncEvent::Recalled` received from another LAN terminal.
    ///
    /// The origin routes a served ticket asked back to `preparing`/`ready`
    /// through [`Store::recall_kds_order`] (KDS-02) and everything else
    /// through the forward-only [`Store::update_kds_status`]. A peer that
    /// always called the forward writer silently rejected every recall, so
    /// a recalled ticket never left its served state on the other board
    /// (KDS-03). This helper mirrors the origin's routing so both LAN
    /// receive arms can call one method.
    ///
    /// The ticket is read first: a `served` ticket with a
    /// `preparing`/`ready` target takes the recall writer; any other
    /// transition keeps the forward machine's rules.
    pub fn apply_remote_kds_recall(
        &self,
        id: &str,
        to_status: &str,
    ) -> Result<KdsOrder, CoreError> {
        let current = self.get_kds_order(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "kds_order",
            id: id.to_owned(),
        })?;
        if current.status == "served" && matches!(to_status, "preparing" | "ready") {
            self.recall_kds_order(id, to_status)
        } else {
            self.update_kds_status(id, to_status)
        }
    }

    /// Apply a replicated forward status move, reporting whether the state machine
    /// accepted it.
    ///
    /// The twin of [`try_apply_remote_kds_line_bump`](Self::try_apply_remote_kds_line_bump)
    /// for the `OrderReady` arm: `Ok(false)` is the expected answer for a replayed
    /// or late event the forward-only machine refused, `Err` is a real failure. The
    /// LAN receive arms discarded the `Result` with `let _ =`, so the two were
    /// indistinguishable and neither left a trace.
    pub fn try_apply_remote_kds_status(
        &self,
        id: &str,
        to_status: &str,
    ) -> Result<bool, CoreError> {
        match self.update_kds_status(id, to_status) {
            Ok(_) => Ok(true),
            Err(CoreError::Validation {
                field: "status", ..
            }) => Ok(false),
            Err(other) => Err(other),
        }
    }

    /// Apply a replicated recall only when the event is not older than the local
    /// `served_at` stamp.
    ///
    /// `LAN-KDS-RECALL-IGNORES-STAMP-01`: the LAN recall path applied every
    /// `Recalled` event unconditionally, so a recall generated BEFORE the ticket was
    /// served — buffered by a peer that was offline, replayed on reconnect, or simply
    /// delivered late — un-served a ticket the kitchen had already finished. Nothing
    /// in the apply path compared `occurred_at` with anything.
    ///
    /// A recall that predates (or ties) the local `served_at` is stale news: the
    /// ticket is returned unchanged. An unparsable stamp is treated the same way —
    /// leaving a ticket served is recoverable by the operator, un-serving it silently
    /// is not.
    pub fn apply_remote_kds_recall_at(
        &self,
        id: &str,
        to_status: &str,
        occurred_at: Option<&str>,
    ) -> Result<KdsOrder, CoreError> {
        let current = self.get_kds_order(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "kds_order",
            id: id.to_owned(),
        })?;
        let backwards = matches!(to_status, "preparing" | "ready");
        if backwards
            && current.status == "served"
            && let (Some(stamp), Some(served_at)) = (occurred_at, current.served_at.as_deref())
            && !served_at.is_empty()
            && event_not_newer_than(stamp, served_at)
        {
            tracing::debug!(
                order = id,
                occurred_at = stamp,
                served_at,
                "stale KDS recall discarded: the ticket was served after the event"
            );
            return Ok(current);
        }
        self.apply_remote_kds_recall(id, to_status)
    }

    /// Recall a served ticket only when it belongs to the current KDS instance.
    ///
    /// Same visibility gate as [`Store::update_kds_status_for_instance`], so the
    /// operator path cannot reach a ticket routed to another kitchen.
    pub fn recall_kds_order_for_instance(
        &self,
        id: &str,
        to_status: &str,
        instance_id: &str,
    ) -> Result<KdsOrder, CoreError> {
        self.ensure_kds_order_visible_to_instance(id, instance_id)?;
        self.recall_kds_order(id, to_status)
    }

    /// Get the kitchen queue: orders with status 'pending', 'preparing', or 'ready',
    /// ordered by status priority then `received_at` ASC (oldest first).
    ///
    /// When `zone_filter` is `Some(zone)`, only orders with that `kitchen_zone`
    /// value are returned. Pass `Some("")` to match orders with no zone assigned.
    /// When `None`, all orders are returned (no zone filtering).
    pub fn get_kds_queue(&self, zone_filter: Option<&str>) -> Result<Vec<KdsOrder>, CoreError> {
        let mut sql = String::from(KDS_QUEUE_BASE_SQL);

        let params: Vec<Box<dyn rusqlite::types::ToSql>> = if let Some(zone) = zone_filter {
            if zone.is_empty() {
                sql.push_str(" AND (kitchen_zone IS NULL OR kitchen_zone = '')");
                vec![]
            } else {
                sql.push_str(" AND kitchen_zone = ?1");
                vec![Box::new(zone.to_owned())]
            }
        } else {
            vec![]
        };

        sql.push_str(KDS_QUEUE_ORDER_BY);

        let mut stmt = self.conn.prepare(&sql)?;
        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().map(std::convert::AsRef::as_ref).collect();
        let rows = stmt.query_map(param_refs.as_slice(), Self::row_to_kds_order)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Get the active queue visible to one KDS workspace instance.
    ///
    /// Instance filtering happens in SQL (PERF-KDS-02), not per row.
    pub fn get_kds_queue_for_instance(
        &self,
        zone_filter: Option<&str>,
        instance_id: &str,
    ) -> Result<Vec<KdsOrder>, CoreError> {
        let mut sql = String::from(KDS_QUEUE_BASE_SQL);

        // Zone parameter is only pushed into SQL when that branch is
        // active; binding names the statement does not contain is an error
        // in rusqlite, so the bind list is assembled to match the SQL.
        let zone_param: Option<String> = match zone_filter {
            None => None,
            Some("") => {
                sql.push_str(" AND (kitchen_zone IS NULL OR kitchen_zone = '')");
                None
            }
            Some(zone) => {
                sql.push_str(" AND kitchen_zone = :zone");
                Some(zone.to_owned())
            }
        };
        // The queue always opens with `WHERE status IN (...)`, so the
        // connector lives here rather than inside the condition: the
        // condition helper returns a bare fragment precisely so no caller
        // can inherit the bug that ` AND (`-prefixed text caused in
        // `list_kds_orders_for_instance`.
        sql.push_str(" AND ");
        sql.push_str(Self::instance_visibility_condition_sql());
        sql.push_str(KDS_QUEUE_ORDER_BY);

        let mut binds: Vec<(&str, &dyn rusqlite::types::ToSql)> = vec![(":iid", &instance_id)];
        if let Some(zone) = &zone_param {
            binds.push((":zone", zone));
        }

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(binds.as_slice(), Self::row_to_kds_order)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Cancel every active KDS ticket belonging to a sale (S3 lifecycle).
    ///
    /// Called when a sale is voided or refunded so voided tickets cannot
    /// linger on the kitchen board. Targets only `pending`/`preparing`/
    /// `ready` tickets — `served` food was eaten and `cancelled` is
    /// already terminal. `started_at` is preserved (real prep time was
    /// spent); `served_at`/`prep_time_seconds` are untouched. Line items
    /// of the cancelled tickets follow their parent to `cancelled`.
    ///
    /// Runs inside the caller's transaction (the void/refund flow) so the
    /// sale-state change and the ticket cancellation commit atomically.
    /// Returns the number of tickets cancelled.
    pub fn cancel_kds_orders_for_sale_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        sale_id: &str,
    ) -> Result<usize, CoreError> {
        cancel_kds_orders_for_sale_tx(tx, sale_id)
    }
}

/// Cancel a sale's active KDS tickets on a transaction the caller already owns.
///
/// The `Store` method above delegates here so the SYNC applier — which holds a
/// `Transaction` and no `Store` — can reach the same rule when it replays a
/// refund. A peer terminal that replays a complete return must stop cooking it
/// exactly like the originator does (`KDS-SYNC-NEVER-CANCELLED-01`).
pub fn cancel_kds_orders_for_sale_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
) -> Result<usize, CoreError> {
    let cancelled = tx.execute(
        "UPDATE kds_orders
         SET status = 'cancelled'
         WHERE sale_id = ?1
           AND status IN ('pending', 'preparing', 'ready')",
        params![sale_id],
    )?;
    if cancelled == 0 {
        return Ok(0);
    }
    tx.execute(
        "UPDATE kds_line_items
         SET item_status = 'cancelled'
         WHERE kds_order_id IN (SELECT id FROM kds_orders WHERE sale_id = ?1)
           AND item_status IN ('pending', 'preparing', 'ready')",
        params![sale_id],
    )?;
    Ok(cancelled)
}
