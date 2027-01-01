//! Sale-to-KDS fanout and line-item transitions.
//!
//! Key functions: `complete_sale_to_kds` (+routed/+fanout) building one
//! ticket per kitchen zone from a completed sale, the SKU product-type /
//! name / kitchen-zone lookups, `create_kds_line_items`,
//! `get_kds_order_lines` (+_`for_instance`), `update_kds_line_item_status`
//! (+_`for_instance`), and `derive_kds_summary`.
//!
//! Invariants: line-item status transitions are enforced by the
//! `allowed()` state machine; product type filters decide ticket
//! eligibility (restaurant/both only); `prep_time` is clamped >= 0.

use crate::db::Store;
use crate::error::CoreError;
use crate::{
    CreateKdsLineItemInput, CreateKdsOrderInput, KdsLineItem, KdsModifier, KdsOrder, KdsStatus,
};
use rusqlite::params;

impl Store<'_> {
    /// Complete a sale to KDS orders: creates one KDS ticket per kitchen zone
    /// from a completed sale for items whose product type is `restaurant` or `both`.
    ///
    /// When `store_id` is provided (from the caller's `SessionContext`), the
    /// resulting KDS orders are tagged with that store for defense-in-depth
    /// filtering on KDS tablets (ADR #8).
    ///
    /// Returns an empty `Vec` when the sale has no restaurant-eligible items.
    pub fn complete_sale_to_kds(
        &self,
        sale_id: &str,
        store_id: Option<&str>,
    ) -> Result<Vec<KdsOrder>, CoreError> {
        self.complete_sale_to_kds_routed(sale_id, store_id, None)
    }

    /// Complete a sale to KDS orders routed to one topology-selected instance.
    pub fn complete_sale_to_kds_routed(
        &self,
        sale_id: &str,
        store_id: Option<&str>,
        target_instance_id: Option<&str>,
    ) -> Result<Vec<KdsOrder>, CoreError> {
        let targets = target_instance_id
            .map(str::to_owned)
            .into_iter()
            .collect::<Vec<_>>();
        self.complete_sale_to_kds_fanout(sale_id, store_id, &targets)
    }

    /// Complete a sale and deliver each zone ticket to every target instance.
    ///
    /// One `kds_orders` row is created per sale/zone. The normalized target
    /// table carries fan-out delivery without violating `sale_id` uniqueness.
    pub fn complete_sale_to_kds_fanout(
        &self,
        sale_id: &str,
        store_id: Option<&str>,
        target_instance_ids: &[String],
    ) -> Result<Vec<KdsOrder>, CoreError> {
        let sale = self.get_sale(sale_id)?.ok_or_else(|| CoreError::NotFound {
            entity: "sale",
            id: sale_id.to_owned(),
        })?;

        // Keep only lines whose product is restaurant or both. The eligibility
        // read has two different absences and they must not be conflated:
        // `Ok(None)` = the SKU has no product row (a legitimate "not a kitchen
        // item" — skipped), `Err` = the read itself failed. Collapsing them
        // with `.ok().flatten()` made a PAID line ineligible on a transient
        // error, so it vanished from every ticket with no ticket and no error.
        // Only the error may abort — and it now does.
        let mut kds_lines: Vec<&crate::SaleLine> = Vec::new();
        for line in &sale.lines {
            match self.product_type_by_sku(&line.sku)? {
                Some(product_type) if product_type == "restaurant" || product_type == "both" => {
                    kds_lines.push(line);
                }
                _ => {}
            }
        }

        if kds_lines.is_empty() {
            return Ok(vec![]);
        }

        // Idempotent-replay guard: a retried checkout (double-tapped pay,
        // transient error between ticket creation and finalize) must not
        // violate UNIQUE(sale_id, kitchen_zone) — which for zoned sales
        // surfaces as a swallowed checkout error, and for unzoned sales
        // silently creates duplicate tickets (SQLite treats NULL zones as
        // distinct in a UNIQUE index). Any zone that already has a ticket
        // for this sale is skipped; when nothing new is created, the
        // existing (non-cancelled) tickets are returned unchanged.
        let existing_zones: std::collections::HashSet<Option<String>> = {
            let mut stmt = self
                .conn
                .prepare("SELECT kitchen_zone FROM kds_orders WHERE sale_id = ?1")?;
            let rows = stmt.query_map(params![sale_id], |row| row.get::<_, Option<String>>(0))?;
            rows.collect::<Result<std::collections::HashSet<_>, _>>()?
        };

        // Group eligible lines by kitchen zone.
        let mut by_zone: std::collections::BTreeMap<Option<String>, Vec<&crate::SaleLine>> =
            std::collections::BTreeMap::new();
        for line in &kds_lines {
            // Two different absences again, and they must not be conflated:
            // `Ok(None)` (no product row / NULL zone) and an explicitly empty
            // zone both legitimately mean "unzoned", but `Err` is a failed
            // read. Collapsing them with `.ok()` silently mis-routed a line to
            // the unzoned ticket instead of its real zone, so the station
            // screen that should have cooked it never saw the line. Only the
            // error aborts.
            let zone = match self.product_kitchen_zone_by_sku(&line.sku)? {
                Some(zone) if !zone.is_empty() => Some(zone),
                _ => None,
            };
            by_zone.entry(zone).or_default().push(line);
        }

        // Look up the table name assigned to this sale, so each zoned ticket can show
        // "Table 4" instead of a bare ticket id. A sale with no table bound keeps None
        // rather than failing the fanout.
        let table_number: Option<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT name FROM tables WHERE active_sale_id = ?1")?;
            match stmt.query_row(params![sale_id], |row| row.get::<_, String>(0)) {
                Ok(name) => Some(name),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => return Err(e.into()),
            }
        };

        let mut orders = Vec::with_capacity(by_zone.len());
        // Skip zones that already have a ticket for this sale.
        by_zone.retain(|zone, _| !existing_zones.contains(zone));
        if by_zone.is_empty() {
            return self.get_kds_orders_by_sale(sale_id).map(|all| {
                all.into_iter()
                    .filter(|o| o.status != "cancelled")
                    .collect()
            });
        }
        // One transaction for the WHOLE fanout: a failure on any zone
        // (duplicate sale/zone, line-item error) rolls back every ticket
        // created so far, so the kitchen never sees a partial set.
        let tx = self.conn.unchecked_transaction()?;
        for (zone, lines) in by_zone {
            // Build structured line items with course + modifier data.
            let structured_items: Vec<CreateKdsLineItemInput> = lines
                .iter()
                .map(|l| {
                    let display_name = self
                        .product_name_by_sku(&l.sku)?
                        .unwrap_or_else(|| l.sku.clone());

                    // Parse modifiers_json from the sale line. An unreadable
                    // blob is NOT "no modifiers": silently defaulting it to
                    // `[]` wrote a plain item into the ticket — the loss happens
                    // HERE, before any ticket row is read, so the read-side
                    // guard in `row_to_kds_line_item` (db/kds.rs) cannot see it.
                    // Surface the decode failure and let this fanout's single
                    // transaction roll every zone back.
                    let modifiers: Vec<KdsModifier> = match l.modifiers_json.as_deref() {
                        Some(json) if !json.is_empty() => {
                            serde_json::from_str(json).map_err(|e| CoreError::Validation {
                                field: "modifiers",
                                message: format!(
                                    "sale line {} has unreadable modifiers_json: {e}",
                                    l.id
                                ),
                            })?
                        }
                        _ => vec![],
                    };

                    Ok(CreateKdsLineItemInput {
                        sku: l.sku.clone(),
                        display_name,
                        qty: l.qty,
                        course: l.course.clone(),
                        modifiers,
                    })
                })
                .collect::<Result<Vec<_>, CoreError>>()?;

            let (items_summary, item_count) = Store::derive_kds_summary(&structured_items)?;

            let notes = structured_items
                .iter()
                .flat_map(|item| {
                    item.modifiers.iter().filter_map(|m| {
                        if m.name.eq_ignore_ascii_case("note")
                            || m.name.eq_ignore_ascii_case("catatan")
                        {
                            Some(format!("{}: {}", item.display_name, m.choice))
                        } else {
                            None
                        }
                    })
                })
                .collect::<Vec<_>>()
                .join("; ");

            let order = self.create_kds_order_fanout_in_tx(
                &tx,
                CreateKdsOrderInput {
                    sale_id: sale_id.to_owned(),
                    store_id: store_id.map(std::borrow::ToOwned::to_owned),
                    items_summary,
                    item_count,
                    kitchen_zone: zone,
                    notes,
                    table_number: table_number.clone(),
                    priority: false,
                },
                target_instance_ids,
            )?;

            // Create the structured line items in the new kds_line_items table.
            Self::create_kds_line_items_in_tx(&tx, &order.id, &structured_items)?;

            orders.push(order);
        }
        tx.commit()?;

        Ok(orders)
    }

    fn product_type_by_sku(&self, sku: &str) -> Result<Option<String>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT product_type FROM products WHERE sku = ?1")?;
        let result = stmt.query_row(params![sku], |row| row.get::<_, String>(0));
        match result {
            Ok(pt) => Ok(Some(pt)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn product_name_by_sku(&self, sku: &str) -> Result<Option<String>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM products WHERE sku = ?1")?;
        let result = stmt.query_row(params![sku], |row| row.get::<_, String>(0));
        match result {
            Ok(name) => Ok(Some(name)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Look up the `kitchen_zone` for a product by SKU.
    ///
    /// Used by the multi-KDS routing engine to map line-item SKUs to
    /// kitchen zones, which in turn map to device `station_ids`.
    pub fn product_kitchen_zone_by_sku(&self, sku: &str) -> Result<Option<String>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT kitchen_zone FROM products WHERE sku = ?1")?;
        let result = stmt.query_row(params![sku], |row| row.get::<_, Option<String>>(0));
        match result {
            Ok(zone) => Ok(zone),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    // ── KDS line items ──────────────────────────────────────────────

    /// Create KDS line items for an order.
    pub fn create_kds_line_items(
        &self,
        order_id: &str,
        items: &[CreateKdsLineItemInput],
    ) -> Result<Vec<KdsLineItem>, CoreError> {
        if items.is_empty() {
            return Ok(vec![]);
        }
        let tx = self.conn.unchecked_transaction()?;
        let result = Self::create_kds_line_items_in_tx(&tx, order_id, items)?;
        tx.commit()?;
        Ok(result)
    }

    /// Get line items only when the parent order belongs to the current instance.
    pub fn get_kds_order_lines_for_instance(
        &self,
        order_id: &str,
        instance_id: &str,
    ) -> Result<Vec<KdsLineItem>, CoreError> {
        self.ensure_kds_order_visible_to_instance(order_id, instance_id)?;
        self.get_kds_order_lines(order_id)
    }

    /// Get all line items for a KDS order, ordered by course then position.
    pub fn get_kds_order_lines(&self, order_id: &str) -> Result<Vec<KdsLineItem>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kds_order_id, sku, display_name, qty, course, modifiers_json,
                    line_position, item_status, started_at, ready_at, served_at, created_at
             FROM kds_line_items
             WHERE kds_order_id = ?1
             ORDER BY
                 CASE course
                     WHEN 'appetizer' THEN 0
                     WHEN 'main' THEN 1
                     WHEN 'side' THEN 2
                     WHEN 'dessert' THEN 3
                     WHEN 'beverage' THEN 4
                     ELSE 99
                 END,
                 line_position",
        )?;
        let rows = stmt.query_map(params![order_id], Self::row_to_kds_line_item)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Update the status of a single KDS line item. Automatically sets
    /// the corresponding timestamp (`started_at`, `ready_at`, `served_at`)
    /// based on the new status.
    /// Update a line item only when its parent order belongs to the current
    /// KDS instance.
    pub fn update_kds_line_item_status_for_instance(
        &self,
        item_id: &str,
        new_status: &str,
        instance_id: &str,
    ) -> Result<KdsLineItem, CoreError> {
        let order_id: String = self
            .conn
            .query_row(
                "SELECT kds_order_id FROM kds_line_items WHERE id = ?1",
                params![item_id],
                |row| row.get(0),
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound {
                    entity: "kds_line_item",
                    id: item_id.to_owned(),
                },
                other => CoreError::Db(other),
            })?;
        self.ensure_kds_order_visible_to_instance(&order_id, instance_id)?;
        self.update_kds_line_item_status(item_id, new_status)
    }

    /// Update a line item's status and its corresponding workflow timestamp.
    ///
    /// Forward-only transitions (pending → preparing → ready → served, plus
    /// cancelled from any active state) — mirrors the order-level state
    /// machine so a stale offline replay cannot regress a line item.
    pub fn update_kds_line_item_status(
        &self,
        item_id: &str,
        new_status: &str,
    ) -> Result<KdsLineItem, CoreError> {
        if KdsStatus::from_str(new_status).is_none() {
            return Err(CoreError::Validation {
                field: "item_status",
                message: format!("invalid KDS line item status: {new_status}"),
            });
        }

        // C18 P3: the status READ that validates the transition and the UPDATE
        // that performs it are one unit of work — the same check-then-write race
        // as the P1.11 precedent. Without it the read can see `preparing` and the
        // UPDATE still land after a concurrent caller moved the line to `ready`,
        // so a stale offline replay regresses a line item the state machine says
        // it may not. Own-or-join (SQLite has no nested BEGIN).
        let owned = self.conn.is_autocommit();
        let tx = if owned {
            Some(self.conn.unchecked_transaction()?)
        } else {
            None
        };

        // Read the current status before mutating (no partial writes on
        // regression).
        let current_status: String = self
            .conn
            .query_row(
                "SELECT item_status FROM kds_line_items WHERE id = ?1",
                params![item_id],
                |row| row.get(0),
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound {
                    entity: "kds_line_item",
                    id: item_id.to_owned(),
                },
                other => CoreError::Db(other),
            })?;
        let allowed = |from: &str, to: &str| match (from, to) {
            ("pending", "preparing") | ("preparing", "ready") | ("ready", "served") => true,
            ("pending" | "preparing" | "ready", "cancelled") => true,
            (from, to) if from == to => true,
            _ => false,
        };
        if !allowed(&current_status, new_status) {
            return Err(CoreError::Validation {
                field: "item_status",
                message: format!(
                    "invalid KDS line item status transition: {current_status} -> {new_status}"
                ),
            });
        }

        // Same-state replay is a true no-op, for the same reason the order-level
        // writer documents: re-writing the workflow timestamp restarts the prep
        // timer the board shows, and a re-fired auto-ack or a duplicate offline
        // replay arrives as exactly this call. The order writer has had the guard
        // since it was written; the line writer re-stamped `started_at`/`ready_at`/
        // `served_at` on every replay.
        if current_status == new_status {
            if let Some(tx) = tx {
                tx.commit()?;
            }
            return self.load_kds_line_item(item_id);
        }

        let now = chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();

        let timestamp_col = match new_status {
            "preparing" => "started_at",
            "ready" => "ready_at",
            "served" => "served_at",
            _ => "",
        };

        let rows = if timestamp_col.is_empty() {
            self.conn.execute(
                "UPDATE kds_line_items SET item_status = ?1 WHERE id = ?2",
                params![new_status, item_id],
            )?
        } else {
            let sql = format!(
                "UPDATE kds_line_items SET item_status = ?1, {timestamp_col} = ?2 WHERE id = ?3"
            );
            self.conn.execute(&sql, params![new_status, now, item_id])?
        };

        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "kds_line_item",
                id: item_id.to_owned(),
            });
        }

        if let Some(tx) = tx {
            tx.commit()?;
        }
        let _ = owned;

        self.load_kds_line_item(item_id)
    }

    /// Apply a replicated line-status bump, reporting whether the state machine
    /// accepted it.
    ///
    /// `Ok(false)` means the writer REFUSED the move because the local line has
    /// already passed it (a stale offline replay, the case the forward-only
    /// machine exists for) — the caller should log at debug and move on, not
    /// treat it as a fault. `Err` is a real failure (missing line, database
    /// error) the caller must surface. The two LAN receive arms previously called
    /// the writer directly and discarded its `Result` with `let _ =`, so BOTH
    /// cases vanished without a trace: a refused replay looked exactly like a
    /// dropped write.
    pub fn try_apply_remote_kds_line_bump(
        &self,
        item_id: &str,
        to_status: &str,
    ) -> Result<bool, CoreError> {
        match self.update_kds_line_item_status(item_id, to_status) {
            Ok(_) => Ok(true),
            Err(CoreError::Validation {
                field: "item_status",
                ..
            }) => Ok(false),
            Err(other) => Err(other),
        }
    }

    /// Load one line item by id.
    fn load_kds_line_item(&self, item_id: &str) -> Result<KdsLineItem, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kds_order_id, sku, display_name, qty, course, modifiers_json,
                    line_position, item_status, started_at, ready_at, served_at, created_at
             FROM kds_line_items WHERE id = ?1",
        )?;
        let result = stmt.query_row(params![item_id], Self::row_to_kds_line_item);
        match result {
            Ok(item) => Ok(item),
            Err(rusqlite::Error::QueryReturnedNoRows) => Err(CoreError::NotFound {
                entity: "kds_line_item",
                id: item_id.to_owned(),
            }),
            Err(e) => Err(e.into()),
        }
    }

    /// Derive the flat `items_summary` and `item_count` from structured line items.
    ///
    /// Quantities are summed into `item_count`, so each must be positive
    /// (the documented `qty >= 1` contract): a negative entry would offset
    /// a positive one and launder the ticket count ([10, -5] reading as
    /// 5), and an overflowing sum must refuse rather than wrap negative
    /// in release or panic in debug. Refusal is a named Validation, not
    /// the schema CHECK surfacing as a Db error at insert time.
    pub fn derive_kds_summary(
        items: &[CreateKdsLineItemInput],
    ) -> Result<(String, i64), CoreError> {
        let mut count: i64 = 0;
        for item in items {
            if item.qty <= 0 {
                return Err(CoreError::Validation {
                    field: "qty",
                    message: format!("kds line quantity must be positive, got {}", item.qty),
                });
            }
            count = count.checked_add(item.qty).ok_or(CoreError::Validation {
                field: "qty",
                message: "kds line quantity sum overflow".into(),
            })?;
        }
        let summary = items
            .iter()
            .map(|i| {
                if i.qty > 1 {
                    format!("{} x{}", i.display_name, i.qty)
                } else {
                    i.display_name.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        Ok((summary, count))
    }
}
