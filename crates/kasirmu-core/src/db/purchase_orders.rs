//! Purchase order CRUD — list, get, create, update status, receive.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 finale)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: COR-29 CLOSED 26-09-26 (`receive_purchase_order_with_lines` now uses `checked_add` for `received + damaged` — the last bare `+` on an unbounded IPC input here; reachable because `purchase_order_lines.qty` has no ceiling, so `qty = i64::MAX` with `received = MAX-1, damaged = 10` wrapped NEGATIVE, the guard read false, and the over-receipt persisted and stock-adjusted. Pinned by `receive_refuses_a_receipt_whose_sum_would_overflow`); exemplary — MONEY-05 checked arithmetic at IPC boundary with documented dev-build rationale (subtotal pass + per-line recompute); atomic create AND receive; canonical stock API in-tx; damage accounting with short-qty surfacing; receipts land at CANONICAL_DEFAULT_LOCATION (COR-19 family note); list POs reuses a prepared statement per order (acceptable N+1)
next: none | perf: statement reuse mitigates the per-order line query
*/

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use crate::error::CoreError;
use crate::{PurchaseOrder, PurchaseOrderLine, PurchaseOrderWithLines};

use super::Store;

impl Store<'_> {
    /// List all purchase orders, ordered by creation date descending, with lines.
    pub fn list_purchase_orders(&self) -> Result<Vec<PurchaseOrderWithLines>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT po.id, po.po_number, po.supplier_id, po.status, po.order_date,
                    po.expected_date, po.received_date, po.subtotal_minor, po.tax_minor,
                    po.total_minor, po.notes, po.created_by, po.created_at, po.updated_at,
                    po.location_id, s.name AS supplier_name
             FROM purchase_orders po
             LEFT JOIN suppliers s ON po.supplier_id = s.id
             ORDER BY po.created_at DESC",
        )?;
        let orders: Vec<PurchaseOrderWithLines> = stmt
            .query_map([], |row| {
                Ok(PurchaseOrderWithLines {
                    order: PurchaseOrder {
                        id: row.get("id")?,
                        po_number: row.get("po_number")?,
                        supplier_id: row.get("supplier_id")?,
                        status: row.get("status")?,
                        order_date: row.get("order_date")?,
                        expected_date: row.get("expected_date")?,
                        received_date: row.get("received_date")?,
                        subtotal_minor: row.get("subtotal_minor")?,
                        tax_minor: row.get("tax_minor")?,
                        total_minor: row.get("total_minor")?,
                        notes: row.get("notes")?,
                        location_id: row.get("location_id")?,
                        created_by: row.get("created_by")?,
                        created_at: row.get("created_at")?,
                        updated_at: row.get("updated_at")?,
                    },
                    lines: Vec::new(),
                    supplier_name: row.get("supplier_name")?,
                })
            })?
            .map(|r| Ok(r?))
            .collect::<Result<Vec<_>, CoreError>>()?;

        if orders.is_empty() {
            return Ok(orders);
        }

        let mut line_stmt = self.conn.prepare(
            "SELECT id, po_id, sku, product_name, qty, unit_cost_minor, line_total_minor,
                    received_qty, damaged_qty
             FROM purchase_order_lines WHERE po_id = ?1 ORDER BY id",
        )?;

        let mut result: Vec<PurchaseOrderWithLines> = Vec::with_capacity(orders.len());
        for mut order in orders {
            let lines: Vec<PurchaseOrderLine> = line_stmt
                .query_map(params![&order.order.id], |row| {
                    Ok(PurchaseOrderLine {
                        id: row.get("id")?,
                        po_id: row.get("po_id")?,
                        sku: row.get("sku")?,
                        product_name: row.get("product_name")?,
                        qty: row.get("qty")?,
                        unit_cost_minor: row.get("unit_cost_minor")?,
                        line_total_minor: row.get("line_total_minor")?,
                        received_qty: row.get("received_qty")?,
                        damaged_qty: row.get("damaged_qty")?,
                    })
                })?
                .map(|r| Ok(r?))
                .collect::<Result<Vec<_>, CoreError>>()?;
            order.lines = lines;
            result.push(order);
        }

        Ok(result)
    }

    /// Look up a single purchase order by id, including lines.
    pub fn get_purchase_order(
        &self,
        id: &str,
    ) -> Result<Option<PurchaseOrderWithLines>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT po.id, po.po_number, po.supplier_id, po.status, po.order_date,
                    po.expected_date, po.received_date, po.subtotal_minor, po.tax_minor,
                    po.total_minor, po.notes, po.created_by, po.created_at, po.updated_at,
                    po.location_id, s.name AS supplier_name
             FROM purchase_orders po
             LEFT JOIN suppliers s ON po.supplier_id = s.id
             WHERE po.id = ?1",
        )?;
        let result = stmt.query_row(params![id], |row| {
            Ok(PurchaseOrderWithLines {
                order: PurchaseOrder {
                    id: row.get("id")?,
                    po_number: row.get("po_number")?,
                    supplier_id: row.get("supplier_id")?,
                    status: row.get("status")?,
                    order_date: row.get("order_date")?,
                    expected_date: row.get("expected_date")?,
                    received_date: row.get("received_date")?,
                    subtotal_minor: row.get("subtotal_minor")?,
                    tax_minor: row.get("tax_minor")?,
                    total_minor: row.get("total_minor")?,
                    notes: row.get("notes")?,
                    location_id: row.get("location_id")?,
                    created_by: row.get("created_by")?,
                    created_at: row.get("created_at")?,
                    updated_at: row.get("updated_at")?,
                },
                lines: Vec::new(),
                supplier_name: row.get("supplier_name")?,
            })
        });

        let mut order = match result {
            Ok(o) => o,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.into()),
        };

        let mut line_stmt = self.conn.prepare(
            "SELECT id, po_id, sku, product_name, qty, unit_cost_minor, line_total_minor,
                    received_qty, damaged_qty
             FROM purchase_order_lines WHERE po_id = ?1 ORDER BY id",
        )?;
        let lines: Vec<PurchaseOrderLine> = line_stmt
            .query_map(params![id], |row| {
                Ok(PurchaseOrderLine {
                    id: row.get("id")?,
                    po_id: row.get("po_id")?,
                    sku: row.get("sku")?,
                    product_name: row.get("product_name")?,
                    qty: row.get("qty")?,
                    unit_cost_minor: row.get("unit_cost_minor")?,
                    line_total_minor: row.get("line_total_minor")?,
                    received_qty: row.get("received_qty")?,
                    damaged_qty: row.get("damaged_qty")?,
                })
            })?
            .map(|r| Ok(r?))
            .collect::<Result<Vec<_>, CoreError>>()?;
        order.lines = lines;

        Ok(Some(order))
    }

    /// Insert a new purchase order with line items (all in one transaction).
    ///
    /// The header INSERT and every line INSERT execute inside a single
    /// SQLite transaction (`unchecked_transaction` + `commit`). If any
    /// line INSERT fails, the entire batch — header and prior lines —
    /// rolls back, preventing the orphaned partial-PO state the previous
    /// autocommit version could leave behind.
    pub fn create_purchase_order(
        &self,
        po_number: &str,
        supplier_id: &str,
        expected_date: &str,
        notes: &str,
        created_by: Option<&str>,
        lines: &[CreatePoLineInput],
    ) -> Result<PurchaseOrderWithLines, CoreError> {
        self.create_purchase_order_at(
            po_number,
            supplier_id,
            expected_date,
            notes,
            created_by,
            lines,
            None,
        )
    }

    /// Create a purchase order whose receipt lands at `location_id`.
    ///
    /// `None` keeps the canonical default location (the behaviour of every caller
    /// that does not care). The location is validated here and written in the SAME
    /// INSERT as the order, so an order can never exist pointing at a location the
    /// table does not know — and a store other than the default names its own
    /// location once, instead of moving stock after every delivery.
    ///
    /// # Errors
    ///
    /// [`CoreError::Validation`] for an empty po_number, a negative quantity or cost,
    /// an unknown SKU (PO-FREE-TEXT-SKU-01), or an unknown location.
    #[allow(clippy::too_many_arguments)]
    pub fn create_purchase_order_at(
        &self,
        po_number: &str,
        supplier_id: &str,
        expected_date: &str,
        notes: &str,
        created_by: Option<&str>,
        lines: &[CreatePoLineInput],
        location_id: Option<&str>,
    ) -> Result<PurchaseOrderWithLines, CoreError> {
        if po_number.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "po_number",
                message: "PO number must not be empty".into(),
            });
        }

        if let Some(loc) = location_id {
            let known: Option<i64> = self
                .conn
                .query_row(
                    "SELECT 1 FROM inventory_locations WHERE id = ?1",
                    params![loc],
                    |r| r.get(0),
                )
                .ok();
            if known.is_none() {
                return Err(CoreError::Validation {
                    field: "location_id",
                    message: format!("unknown location `{loc}`"),
                });
            }
        }

        let id = uuid::Uuid::now_v7().to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        let mut subtotal: i64 = 0;
        for line in lines {
            if line.qty < 0 {
                return Err(CoreError::Validation {
                    field: "qty",
                    message: "quantity must not be negative".into(),
                });
            }
            if line.unit_cost_minor < 0 {
                return Err(CoreError::Validation {
                    field: "unit_cost_minor",
                    message: "unit cost must not be negative".into(),
                });
            }
            // MONEY-BOUNDS: ceiling twin of the sign guard above (see
            // foundation::money::MAX_MINOR_UNITS).
            if !foundation::money::minor_within_ceiling(line.unit_cost_minor) {
                return Err(CoreError::Validation {
                    field: "unit_cost_minor",
                    message: format!(
                        "unit cost {} exceeds the maximum of {} minor units",
                        line.unit_cost_minor,
                        foundation::money::MAX_MINOR_UNITS
                    ),
                });
            }
            // MONEY-05: CreatePoLineInput arrives over IPC (untrusted) and
            // dev/test builds disable overflow checks, so a bare `*` silently
            // wraps and the PO is persisted with a corrupt subtotal. Match the
            // compute_line_tax (TAX-04) checked-arithmetic pattern.
            let line_total = line.qty.checked_mul(line.unit_cost_minor).ok_or_else(|| {
                CoreError::Validation {
                    field: "line_total",
                    message: "line total overflow".into(),
                }
            })?;
            subtotal = subtotal
                .checked_add(line_total)
                .ok_or_else(|| CoreError::Validation {
                    field: "subtotal",
                    message: "purchase order subtotal overflow".into(),
                })?;
        }
        // MONEY-BOUNDS: the order total is one amount — it becomes the
        // payable on receipt — so it is capped like a sale total, after
        // the checked accumulation above has had its say on overflow.
        // Lines are non-negative, so capping the subtotal caps every
        // line total with it.
        if !foundation::money::minor_within_ceiling(subtotal) {
            return Err(CoreError::Validation {
                field: "subtotal",
                message: format!(
                    "purchase order subtotal {subtotal} exceeds the maximum of {} minor units",
                    foundation::money::MAX_MINOR_UNITS
                ),
            });
        }

        // PO-FREE-TEXT-SKU-01. A line's SKU is free text in the form
        // (the purchase-order form screen) and receiving resolves it with
        // `product_id_by_sku(...)?.ok_or_else(NotFound)` (`inventory/adjust.rs`). Nothing
        // can edit a line afterwards, so one wrong character used to make the PO
        // permanently unreceivable — and because receiving is all-or-nothing, it blocked
        // the PO's OTHER lines too. Refuse at creation, where the operator can still fix
        // the number and where the error can name the line.
        for line in lines {
            if line.sku.trim().is_empty() {
                return Err(CoreError::Validation {
                    field: "sku",
                    message: "a purchase-order line needs a SKU".into(),
                });
            }
            let known: Option<i64> = self
                .conn
                .query_row(
                    "SELECT 1 FROM products WHERE sku = ?1",
                    params![line.sku.trim()],
                    |r| r.get(0),
                )
                .ok();
            if known.is_none() {
                return Err(CoreError::Validation {
                    field: "sku",
                    message: format!(
                        "unknown SKU `{}` — create the product first; receiving cannot stock an item the catalog does not have",
                        line.sku.trim()
                    ),
                });
            }
        }

        let tx = self.conn.unchecked_transaction()?;

        tx.execute(
            "INSERT INTO purchase_orders (id, po_number, supplier_id, status, order_date,
                                          expected_date, subtotal_minor, tax_minor, total_minor,
                                          notes, created_by, created_at, updated_at, location_id)
             VALUES (?1, ?2, ?3, 'draft', ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                id,
                po_number.trim(),
                supplier_id,
                now,
                expected_date,
                subtotal,
                subtotal,
                notes,
                created_by,
                now,
                now,
                location_id
            ],
        )?;

        let mut created_lines: Vec<PurchaseOrderLine> = Vec::with_capacity(lines.len());
        for line in lines {
            let line_id = uuid::Uuid::now_v7().to_string();
            // MONEY-05: re-validate per line — the same overflow contract as
            // the subtotal pass above. (Recompute is intentional: the insert
            // loop must never trust a bare multiply.)
            let line_total = line.qty.checked_mul(line.unit_cost_minor).ok_or_else(|| {
                CoreError::Validation {
                    field: "line_total",
                    message: "line total overflow".into(),
                }
            })?;
            tx.execute(
                "INSERT INTO purchase_order_lines (id, po_id, sku, product_name, qty,
                                                    unit_cost_minor, line_total_minor)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    line_id,
                    id,
                    line.sku.trim(),
                    line.product_name,
                    line.qty,
                    line.unit_cost_minor,
                    line_total
                ],
            )?;
            created_lines.push(PurchaseOrderLine {
                id: line_id,
                po_id: id.clone(),
                sku: line.sku.trim().to_owned(),
                product_name: line.product_name.clone(),
                qty: line.qty,
                unit_cost_minor: line.unit_cost_minor,
                line_total_minor: line_total,
                received_qty: 0,
                damaged_qty: 0,
            });
        }

        tx.commit()?;

        Ok(PurchaseOrderWithLines {
            order: PurchaseOrder {
                id,
                po_number: po_number.trim().to_owned(),
                supplier_id: supplier_id.to_owned(),
                status: "draft".into(),
                order_date: now.clone(),
                expected_date: expected_date.to_owned(),
                received_date: None,
                subtotal_minor: subtotal,
                tax_minor: 0,
                total_minor: subtotal,
                notes: notes.to_owned(),
                location_id: location_id.map(std::borrow::ToOwned::to_owned),
                created_by: created_by.map(std::borrow::ToOwned::to_owned),
                created_at: now.clone(),
                updated_at: now,
            },
            lines: created_lines,
            supplier_name: None,
        })
    }

    /// Name the location this order's receipt lands in.
    ///
    /// `None` restores the canonical default location. Passing a location the
    /// `inventory_locations` table does not know is refused here rather than at
    /// receiving time, where the stock movement would already be half-done in the
    /// caller's eyes. A received or cancelled order cannot be re-pointed: the stock
    /// has already moved (or will never move).
    pub fn set_purchase_order_location(
        &self,
        id: &str,
        location_id: Option<&str>,
    ) -> Result<(), CoreError> {
        let po = self
            .get_purchase_order(id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "purchase_order",
                id: id.to_owned(),
            })?;
        if matches!(po.order.status.as_str(), "received" | "cancelled") {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "cannot change the receiving location of a {} purchase order",
                    po.order.status
                ),
            });
        }
        if let Some(loc) = location_id {
            let known: Option<i64> = self
                .conn
                .query_row(
                    "SELECT 1 FROM inventory_locations WHERE id = ?1",
                    params![loc],
                    |r| r.get(0),
                )
                .ok();
            if known.is_none() {
                return Err(CoreError::Validation {
                    field: "location_id",
                    message: format!("unknown location `{loc}`"),
                });
            }
        }
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        self.conn.execute(
            "UPDATE purchase_orders SET location_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![location_id, now, id],
        )?;
        Ok(())
    }

    /// Update the status of a purchase order.
    ///
    /// The transition is a compare-and-set, not a blind write: the status the
    /// caller is moving away from is read first, and the guarded UPDATE
    /// carries it as a predicate. A competing transition that commits in
    /// between makes that predicate match zero rows, so the loser is refused
    /// with CoreError::Conflict and the winner's row is left untouched.
    /// This matters because status gates receiving
    /// ([Self::receive_purchase_order] accepts only approved) and payables:
    /// a lost update would let stock arrive against an order the system
    /// believes is closed, or the reverse.
    ///
    /// The pre-check deliberately reads OUTSIDE the transaction (the void_sale
    /// shape, ADR #6) — reading it inside would just observe the winner's
    /// status and then overwrite it, which is the lost update this guard
    /// exists to prevent.
    ///
    /// # Errors
    ///
    /// CoreError::Validation for a status outside the allowed set,
    /// CoreError::NotFound when no order carries `id`, and
    /// CoreError::Conflict when a competing transition changed the status
    /// first.
    pub fn update_po_status(
        &self,
        id: &str,
        new_status: &str,
    ) -> Result<PurchaseOrderWithLines, CoreError> {
        let valid_statuses = ["draft", "pending", "approved", "received", "cancelled"];
        if !valid_statuses.contains(&new_status) {
            return Err(CoreError::Validation {
                field: "status",
                message: format!("invalid status: {new_status}"),
            });
        }

        // The status we are transitioning FROM, read before the write lock is
        // taken so a rival transition landing in between is detectable.
        let current: String = self
            .conn
            .query_row(
                "SELECT status FROM purchase_orders WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(CoreError::NotFound {
                entity: "purchase_order",
                id: id.to_owned(),
            })?;

        // PO-NO-STATUS-MACHINE-01. Membership alone is not a state machine, and
        // the two edges it missed both cost real rows:
        //
        //   approved -> received  wrote the terminal state with NO stock movement
        //                         and no `received_date`, and the order could then
        //                         never be received for real (the receive verbs
        //                         only accept `approved`);
        //   received -> approved  re-opened a received order, so a second receive
        //                         posted the same stock again and created a second
        //                         payable for one delivery.
        //
        // `received` is therefore reachable ONLY through the receive verbs, and it
        // is terminal: stock has moved, so the only correct repair is a new order
        // (or an explicit return path, which does not exist yet).
        if !match current.as_str() {
            "draft" => matches!(new_status, "draft" | "pending" | "approved" | "cancelled"),
            "pending" => matches!(new_status, "pending" | "approved" | "cancelled"),
            "approved" | "cancelled" => current == new_status,
            _ => false,
        } {
            let message = format!("cannot move a {current} purchase order to {new_status}");
            return Err(CoreError::Validation {
                field: "status",
                message,
            });
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let rows = tx.execute(
            "UPDATE purchase_orders SET status=?1, updated_at=?2 WHERE id=?3 AND status=?4",
            params![new_status, now, id, current],
        )?;

        if rows == 0 {
            tx.rollback()?;
            return Err(CoreError::Conflict {
                entity: "purchase_order",
                field: "status",
            });
        }

        tx.commit()?;

        self.get_purchase_order(id)?.ok_or(CoreError::NotFound {
            entity: "purchase_order",
            id: id.to_owned(),
        })
    }

    /// Mark a purchase order as received and adjust inventory quantities.
    #[allow(deprecated)]
    pub fn receive_purchase_order(&self, id: &str) -> Result<PurchaseOrderWithLines, CoreError> {
        let mut po = self.get_purchase_order(id)?.ok_or(CoreError::NotFound {
            entity: "purchase_order",
            id: id.to_owned(),
        })?;

        if po.order.status != "approved" {
            return Err(CoreError::Validation {
                field: "status",
                message: "only approved orders can be received".into(),
            });
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        // Wrap the PO status update AND all stock adjustments in a single
        // transaction so the receive is atomic: if any line's
        // adjust_stock fails, the status change and all prior lines are
        // rolled back. This matches the atomicity contract documented in
        // db/mod.rs ("All writes that touch more than one row use
        // unchecked_transaction for atomicity") and ADR-19 §5.2 (caller
        // is responsible for BEGIN IMMEDIATE atomicity).
        let tx = self.conn.unchecked_transaction()?;

        // The transition is CONDITIONAL on the state the check above read.
        //
        // The check runs on a row read before this transaction opens, so an
        // unconditional `SET status='received'` lets a second receive that read
        // `approved` too overwrite the first and adjust the same lines twice -
        // the classic double-receive, and the shape COR-25 fixed in refunds. The
        // `AND status='approved'` predicate moves the guard into the statement,
        // where it holds against whatever the first receive committed in the
        // window; zero rows changed means the caller's snapshot was stale.
        let changed = tx.execute(
            "UPDATE purchase_orders SET status='received', received_date=?1, updated_at=?2 \
             WHERE id=?3 AND status='approved'",
            params![now, now, id],
        )?;
        if changed == 0 {
            return Err(CoreError::Validation {
                field: "status",
                message: "purchase order was received or cancelled concurrently; no stock adjusted"
                    .into(),
            });
        }

        // PO-RECEIVE-IGNORES-LOCATION-01. The order's own location wins; only an
        // order that names none falls back to the canonical default. Stock used to
        // land at the default regardless, so a receiving store other than the main
        // one had to move everything a second time.
        let receipt_location = crate::inventory::LocationId::from(
            po.order
                .location_id
                .clone()
                .unwrap_or_else(|| crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID.to_string()),
        );
        for line in &po.lines {
            if !line.sku.is_empty() {
                // Use the transactional canonical API (accepts &Transaction)
                // rather than adjust_stock() which starts its own
                // transaction — that would break atomicity. Propagate
                // errors via ? instead of silently swallowing them.
                self.adjust_stock_at_location_with_reason(
                    &tx,
                    &line.sku,
                    line.qty,
                    &receipt_location,
                    Some("purchase_order_receive"),
                    None,
                    None,
                    None,
                )?;
            }
            // PO-RECEIVE-SKIPS-LINE-COLUMNS-01: a full receive means every ordered
            // unit arrived in good condition. The sibling `_with_lines` path has
            // always written these columns (`:562-565`); this one only adjusted
            // stock and flipped the header, so `short_qty()` kept reporting the
            // whole order as outstanding after it had been received.
            tx.execute(
                "UPDATE purchase_order_lines SET received_qty=?1, damaged_qty=0 WHERE id=?2",
                params![line.qty, line.id],
            )?;
        }
        // Keep the value returned to the caller truthful as well: it was read
        // before the writes, so without this the fresh columns would only be
        // visible on the next query.
        for line in &mut po.lines {
            line.received_qty = line.qty;
            line.damaged_qty = 0;
        }

        tx.commit()?;

        po.order.status = "received".into();
        po.order.received_date = Some(now.clone());
        po.order.updated_at = now;
        Ok(po)
    }

    /// Receive a purchase order with per-line received/damaged quantities
    /// (warehouse Phase 2).
    ///
    /// Each [`ReceivePoLineInput`] declares how many units of that line were
    /// received in good condition and how many arrived damaged. Only the
    /// good quantity is added to sellable stock; damaged units are recorded
    /// on the line (for the receiving report / supplier claim) but never
    /// enter stock. Short (ordered − received − damaged) is implied and
    /// surfaced via [`PurchaseOrderLine::short_qty`].
    ///
    /// Validation:
    /// - the PO must be `approved`
    /// - every line must be accounted: `received + damaged <= qty`, both
    ///   non-negative
    /// - the input must cover every line (or exactly the lines given —
    ///   uncovered lines are treated as fully short)
    ///
    /// Atomic: the status change, per-line writes, and all stock movements
    /// commit in one transaction.
    pub fn receive_purchase_order_with_lines(
        &self,
        id: &str,
        lines: &[ReceivePoLineInput],
    ) -> Result<PurchaseOrderWithLines, CoreError> {
        let po = self.get_purchase_order(id)?.ok_or(CoreError::NotFound {
            entity: "purchase_order",
            id: id.to_owned(),
        })?;

        if po.order.status != "approved" {
            return Err(CoreError::Validation {
                field: "status",
                message: "only approved orders can be received".into(),
            });
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        // PO-RECEIVE-IGNORES-LOCATION-01. The order's own location wins; only an
        // order that names none falls back to the canonical default. Stock used to
        // land at the default regardless, so a receiving store other than the main
        // one had to move everything a second time.
        let receipt_location = crate::inventory::LocationId::from(
            po.order
                .location_id
                .clone()
                .unwrap_or_else(|| crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID.to_string()),
        );

        let tx = self.conn.unchecked_transaction()?;

        // The transition is CONDITIONAL on the state the check above read.
        //
        // The check runs on a row read before this transaction opens, so an
        // unconditional `SET status='received'` lets a second receive that read
        // `approved` too overwrite the first and adjust the same lines twice -
        // the classic double-receive, and the shape COR-25 fixed in refunds. The
        // `AND status='approved'` predicate moves the guard into the statement,
        // where it holds against whatever the first receive committed in the
        // window; zero rows changed means the caller's snapshot was stale.
        let changed = tx.execute(
            "UPDATE purchase_orders SET status='received', received_date=?1, updated_at=?2 \
             WHERE id=?3 AND status='approved'",
            params![now, now, id],
        )?;
        if changed == 0 {
            return Err(CoreError::Validation {
                field: "status",
                message: "purchase order was received or cancelled concurrently; no stock adjusted"
                    .into(),
            });
        }

        // PO-RECEIVE-UNKNOWN-LINE-SILENTLY-DROPPED-01: the input is indexed by
        // line id and then only THIS order's lines are walked, so a `line_id`
        // that names another order — or nothing — matched no line and vanished
        // without a word: Ok, header `received`, every quantity reported short,
        // and the stock the operator counted never adjusted. A duplicate id is
        // the same shape (the HashMap keeps the last entry and drops the rest).
        // Both are untrusted IPC input, so refuse them instead of dropping.
        let known: std::collections::HashSet<&str> =
            po.lines.iter().map(|l| l.id.as_str()).collect();
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for input in lines {
            if !known.contains(input.line_id.as_str()) {
                return Err(CoreError::Validation {
                    field: "line_id",
                    message: format!(
                        "line '{}' does not belong to purchase order '{id}'",
                        input.line_id
                    ),
                });
            }
            if !seen.insert(input.line_id.as_str()) {
                return Err(CoreError::Validation {
                    field: "line_id",
                    message: format!("line '{}' appears more than once", input.line_id),
                });
            }
        }

        // Index the input by line id for O(1) lookup.
        let by_line: std::collections::HashMap<&str, &ReceivePoLineInput> =
            lines.iter().map(|l| (l.line_id.as_str(), l)).collect();

        for line in &po.lines {
            let input = by_line.get(line.id.as_str());
            let received = input.map_or(0, |i| i.received_qty);
            let damaged = input.map_or(0, |i| i.damaged_qty);

            if received < 0 || damaged < 0 {
                return Err(CoreError::Validation {
                    field: "qty",
                    message: "received/damaged quantities must not be negative".into(),
                });
            }
            // COR-29: checked arithmetic, the same convention this file applies
            // to the untrusted CreatePoLineInput a few functions up (MONEY-05:
            // "arrives over IPC (untrusted) and dev/test builds disable overflow
            // checks, so a bare `*` silently wraps"). `qty` has no upper bound in
            // the schema and `received_qty`/`damaged_qty` arrive unvalidated from
            // the bridge DTO, so a bare `+` here wraps: with qty at `i64::MAX`,
            // received `MAX-1` and damaged `10` sum to a NEGATIVE i64, the guard
            // reads false and an over-receipt is persisted and stock-adjusted.
            // A release build admits it silently; a debug build panics.
            let accounted = received
                .checked_add(damaged)
                .ok_or_else(|| CoreError::Validation {
                    field: "qty",
                    message: format!(
                        "line '{}' received ({received}) + damaged ({damaged}) overflows",
                        line.sku
                    ),
                })?;
            if accounted > line.qty {
                return Err(CoreError::Validation {
                    field: "qty",
                    message: format!(
                        "line '{}' received+damaged ({}+{}) exceeds ordered qty ({})",
                        line.sku, received, damaged, line.qty
                    ),
                });
            }

            // Persist the receive state on the line.
            tx.execute(
                "UPDATE purchase_order_lines SET received_qty=?1, damaged_qty=?2 WHERE id=?3",
                params![received, damaged, line.id],
            )?;

            // Only good received units enter sellable stock.
            if received > 0 && !line.sku.is_empty() {
                self.adjust_stock_at_location_with_reason(
                    &tx,
                    &line.sku,
                    received,
                    &receipt_location,
                    Some("purchase_order_receive"),
                    None,
                    None,
                    None,
                )?;
            }
        }

        tx.commit()?;

        // Re-load so the returned lines carry the persisted receive state.
        let updated = self.get_purchase_order(id)?.ok_or(CoreError::NotFound {
            entity: "purchase_order",
            id: id.to_owned(),
        })?;
        Ok(updated)
    }
}

/// Input for receiving one purchase order line with damage accounting.
#[derive(Debug, Clone)]
pub struct ReceivePoLineInput {
    /// The `purchase_order_lines.id` being received.
    pub line_id: String,
    /// Units received in good condition (added to stock).
    pub received_qty: i64,
    /// Units received but damaged (recorded, not added to stock).
    pub damaged_qty: i64,
}

/// Input for creating a purchase order line item.
#[derive(Debug, Clone)]
pub struct CreatePoLineInput {
    /// SKU of the product being ordered.
    pub sku: String,
    /// Display name of the product.
    pub product_name: String,
    /// Quantity ordered (must not be negative).
    pub qty: i64,
    /// Unit cost in minor units (must not be negative).
    pub unit_cost_minor: i64,
}

#[cfg(test)]
#[path = "purchase_orders_tests.rs"]
mod tests;
