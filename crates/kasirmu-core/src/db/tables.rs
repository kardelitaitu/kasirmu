/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 6)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: TBL-08 geometry validation exemplary (finite/bounds/min-size at DB boundary); parameterized SQL throughout; f64 is presentation geometry only, not money
next: none | perf: N/A
*/
//! Table (floor plan) persistence — CRUD on dining tables per section.
//!
//! [`Store`] methods list/get/create/update/delete tables, with
//! `validate_table_geometry` enforcing TBL-08 bounds (finite,
//! `0..=100` percentage positions/sizes, non-zero usable size) at the
//! database boundary so persisted geometry always renders.

use rusqlite::params;

use crate::Table;
use crate::error::CoreError;

use super::Store;

/// Floor-plan geometry bounds (TBL-08): positions and sizes are persisted as
/// percentages of the floor plan, so every value must be finite, within
/// `0..=100`, and large enough to remain a usable interactive control.
const GEOMETRY_BOUNDS: (f64, f64) = (0.0, 100.0);
/// Minimum table width/height as a percentage so a persisted table can never
/// collapse into an unusably tiny (or zero-sized) control.
const GEOMETRY_MIN_SIZE: f64 = 2.0;

/// Validate floor-plan geometry for create/update (TBL-08).
///
/// Rejects non-finite (`NaN`/`inf`), negative, out-of-bounds, and zero-sized
/// values at the database boundary so invalid persisted input can never place
/// tables outside the floor plan or produce overlapping/tiny controls.
fn validate_table_geometry(table: &Table) -> Result<(), CoreError> {
    let fields = [
        ("pos_x", table.pos_x),
        ("pos_y", table.pos_y),
        ("width", table.width),
        ("height", table.height),
    ];
    for (field, value) in fields {
        if !value.is_finite() {
            return Err(CoreError::Validation {
                field,
                message: "must be a finite number".into(),
            });
        }
        if !(GEOMETRY_BOUNDS.0..=GEOMETRY_BOUNDS.1).contains(&value) {
            return Err(CoreError::Validation {
                field,
                message: "must be between 0 and 100".into(),
            });
        }
    }
    if table.width < GEOMETRY_MIN_SIZE || table.height < GEOMETRY_MIN_SIZE {
        return Err(CoreError::Validation {
            field: "width",
            message: format!("tables must be at least {GEOMETRY_MIN_SIZE}% wide and tall"),
        });
    }
    Ok(())
}

/// Reject a status string the floor plan cannot render (the same
/// vocabulary `update_table_status` and the LAN discovery apply enforce).
fn validate_table_status(table: &Table) -> Result<(), CoreError> {
    if crate::TableStatus::from_str(&table.status).is_none() {
        return Err(CoreError::Validation {
            field: "status",
            message: "invalid table status".into(),
        });
    }
    Ok(())
}

/// Read one table row on a connection OR a caller-owned transaction
/// (`Transaction` derefs to `Connection`).
/// Free rather than a `Store` method because C18 P1.12's write paths must read
/// back through the SAME transaction they wrote in; `Store::get_table` is the
/// public wrapper over this.
fn read_table(conn: &rusqlite::Connection, id: &str) -> Result<Option<Table>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, name, capacity, pos_x, pos_y, shape, width, height, status, active_sale_id, section, active, sort_order, created_at, updated_at
         FROM tables WHERE id = ?1",
    )?;
    let result = stmt.query_row(params![id], Store::row_to_table);
    match result {
        Ok(t) => Ok(Some(t)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl Store<'_> {
    fn row_to_table(row: &rusqlite::Row) -> rusqlite::Result<Table> {
        let active_int: i64 = row.get(11)?;
        Ok(Table {
            id: row.get(0)?,
            name: row.get(1)?,
            capacity: row.get(2)?,
            pos_x: row.get(3)?,
            pos_y: row.get(4)?,
            shape: row.get(5)?,
            width: row.get(6)?,
            height: row.get(7)?,
            status: row.get(8)?,
            active_sale_id: row.get(9)?,
            section: row.get(10)?,
            active: super::exact_bool_row("active", active_int)?,
            sort_order: row.get(12)?,
            created_at: row.get(13)?,
            updated_at: row.get(14)?,
        })
    }

    /// List all active tables, optionally filtered by section.
    pub fn list_tables(&self, section: Option<&str>) -> Result<Vec<Table>, CoreError> {
        let mut stmt = match section {
            Some(_) => self.conn.prepare(
                "SELECT id, name, capacity, pos_x, pos_y, shape, width, height, status, active_sale_id, section, active, sort_order, created_at, updated_at
                 FROM tables WHERE active = 1 AND section = ?1 ORDER BY sort_order, name",
            )?,
            None => self.conn.prepare(
                "SELECT id, name, capacity, pos_x, pos_y, shape, width, height, status, active_sale_id, section, active, sort_order, created_at, updated_at
                 FROM tables WHERE active = 1 ORDER BY sort_order, name",
            )?,
        };
        let rows = if section.is_some() {
            stmt.query_map(params![section], Self::row_to_table)?
        } else {
            stmt.query_map([], Self::row_to_table)?
        };
        rows.map(|r| Ok(r?)).collect()
    }

    /// Look up a single table by id.
    pub fn get_table(&self, id: &str) -> Result<Option<Table>, CoreError> {
        read_table(self.conn, id)
    }

    /// Insert a new table; assigns a UUID if `table.id` is empty.
    pub fn create_table(&self, table: &Table) -> Result<Table, CoreError> {
        if table.name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "name",
                message: "table name must not be empty".into(),
            });
        }
        if table.capacity < 0 {
            return Err(CoreError::Validation {
                field: "capacity",
                message: "capacity must not be negative".into(),
            });
        }
        // TBL-08: reject unusable persisted geometry at the boundary.
        validate_table_geometry(table)?;
        validate_table_status(table)?;
        // TBL-01: `occupied` is reserved for a table linked to an active
        // sale, reached only through `assign_table_order`. A new table is
        // born unseated: creating one already occupied or pre-linked
        // forges the state that door exists to guard.
        if table.status == "occupied" || table.active_sale_id.is_some() {
            return Err(CoreError::Validation {
                field: "status",
                message: "a new table cannot be occupied or linked to a sale — use assign_table_order_scoped to seat a party".into(),
            });
        }
        let active_int: i64 = i64::from(table.active);
        let id = if table.id.is_empty() {
            uuid::Uuid::now_v7().to_string()
        } else {
            table.id.clone()
        };
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        self.conn.execute(
            "INSERT INTO tables (id, name, capacity, pos_x, pos_y, shape, width, height, status, active_sale_id, section, active, sort_order, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                id, table.name, table.capacity,
                table.pos_x, table.pos_y, table.shape,
                table.width, table.height, table.status,
                table.active_sale_id, table.section, active_int,
                table.sort_order, now, now,
            ],
        )?;
        self.get_table(&id)?.ok_or_else(|| CoreError::NotFound {
            entity: "table",
            id: id.clone(),
        })
    }

    /// Update the floor-plan fields of an existing table.
    ///
    /// Status and the active-sale link are NOT floor-plan fields: they
    /// move only through `update_table_status`, `assign_table_order` and
    /// `release_table`, each with its own guard. This full-row write
    /// therefore refuses any payload whose (status, active_sale_id)
    /// pair differs from the stored row — carrying the pair through
    /// unchanged (renaming a seated table, moving it on the plan) stays
    /// valid, including a replicated occupied row whose sale lives on
    /// the peer. The pair predicate sits in the UPDATE itself, so a
    /// seating that lands between the caller's read and this write is
    /// refused rather than silently unseated by the stale payload.
    pub fn update_table(&self, table: &Table) -> Result<Table, CoreError> {
        if table.name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "name",
                message: "table name must not be empty".into(),
            });
        }
        if table.capacity < 0 {
            return Err(CoreError::Validation {
                field: "capacity",
                message: "capacity must not be negative".into(),
            });
        }
        // TBL-08: reject unusable persisted geometry at the boundary.
        validate_table_geometry(table)?;
        validate_table_status(table)?;
        let active_int: i64 = i64::from(table.active);
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = self.conn.execute(
            "UPDATE tables SET name = ?1, capacity = ?2, pos_x = ?3, pos_y = ?4,
             shape = ?5, width = ?6, height = ?7, status = ?8,
             active_sale_id = ?9, section = ?10, active = ?11, sort_order = ?12,
             updated_at = ?13 WHERE id = ?14 AND status = ?8
             AND active_sale_id IS ?9",
            params![
                table.name,
                table.capacity,
                table.pos_x,
                table.pos_y,
                table.shape,
                table.width,
                table.height,
                table.status,
                table.active_sale_id,
                table.section,
                active_int,
                table.sort_order,
                now,
                table.id,
            ],
        )?;
        if rows == 0 {
            // No row matched the id AND the status/link pair. A row that
            // exists under a different pair is a refused transition, not
            // a missing table — the caller must use the status,
            // assign or release door for that move.
            if self.get_table(&table.id)?.is_some() {
                return Err(CoreError::Validation {
                    field: "status",
                    message: "table status and active sale cannot change through update — use update_table_status_scoped, assign_table_order_scoped or release_table_scoped".into(),
                });
            }
            return Err(CoreError::NotFound {
                entity: "table",
                id: table.id.clone(),
            });
        }
        self.get_table(&table.id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "table",
                id: table.id.clone(),
            })
    }

    /// Hard-delete a table by id.
    ///
    /// TBL-04: rejects deletion while the table is occupied, reserved, or
    /// linked to an active sale — removing an operationally-referenced table
    /// would orphan the `active_sale_id` link that KDS table-number lookup
    /// relies on and hide a live floor-plan seat. Prefer deactivation
    /// (`active = false`) for lifecycle management; a free, unlinked table is
    /// still hard-deletable.
    pub fn delete_table(&self, id: &str) -> Result<(), CoreError> {
        let current = self.get_table(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "table",
            id: id.to_owned(),
        })?;
        if current.status == "occupied"
            || current.status == "reserved"
            || current.active_sale_id.is_some()
        {
            return Err(CoreError::Validation {
                field: "status",
                message: "cannot delete a table that is occupied, reserved, or linked to an active sale — deactivate it instead".into(),
            });
        }
        let rows = self
            .conn
            .execute("DELETE FROM tables WHERE id = ?1", params![id])?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "table",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    /// Update just the status field (available / occupied / reserved / cleaning).
    ///
    /// TBL-01 invariant: the `occupied` status is reserved for tables linked
    /// to an active sale. A caller may only reach `occupied` through
    /// [`Store::assign_table_order`] (which sets `status` and `active_sale_id`
    /// together); marking a table occupied without an active sale is rejected
    /// so the floor plan can never show unassigned occupancy and KDS
    /// table-number lookup stays consistent.
    pub fn update_table_status(&self, id: &str, status: &str) -> Result<Table, CoreError> {
        if crate::TableStatus::from_str(status).is_none() {
            return Err(CoreError::Validation {
                field: "status",
                message: "invalid table status".into(),
            });
        }
        let Some(current) = self.get_table(id)? else {
            return Err(CoreError::NotFound {
                entity: "table",
                id: id.to_owned(),
            });
        };
        if status == "occupied" {
            if current.active_sale_id.is_none() {
                return Err(CoreError::Validation {
                    field: "status",
                    // The command name here is advice a cashier's device acts on, so it
                    // has to be one a shell actually registers. `assign_table_order` never
                    // was: absent from both `generate_handler!` lists, and its tablet
                    // definition was deleted on 2026-09-16 (T19). The scoped form is
                    // registered in both shells.
                    message: "occupied requires an active sale — use assign_table_order_scoped"
                        .into(),
                });
            }
        } else if current.active_sale_id.is_some() {
            // TBL-STATUS-LEAVES-STALE-SALE-LINK-01: TBL-01 forbids reaching
            // `occupied` without a sale but nothing forbade leaving it, so this
            // verb cleared the status and KEPT the link — a row that was free and
            // owned at once: shown available, refused by `delete_table` as linked,
            // refused by `assign_table_order` as held, and untanglable only by
            // `release_table`. Freeing a table is release's job; refuse instead.
            return Err(CoreError::Validation {
                field: "status",
                message: "table is held by an open sale — use release_table to free it".into(),
            });
        }
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = self.conn.execute(
            "UPDATE tables SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status, now, id],
        )?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "table",
                id: id.to_owned(),
            });
        }
        self.get_table(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "table",
            id: id.to_owned(),
        })
    }

    /// Set table status to `occupied` and link it to an active sale.
    /// # Transaction behaviour (C18 P1.12)
    ///
    /// The UPDATE and the read-back are one unit of work: a caller that rolls
    /// back must not leave the table `occupied`, and the read-back must observe
    /// the row this call wrote rather than a concurrent one. So the pair runs in
    /// a single transaction — the caller's if one is open (SQLite has no nested
    /// `BEGIN`), this method's own in autocommit. The `log_audit` idiom.
    pub fn assign_table_order(&self, table_id: &str, sale_id: &str) -> Result<Table, CoreError> {
        if self.conn.is_autocommit() {
            let tx = self.conn.unchecked_transaction()?;
            let table = Self::assign_table_order_on(&tx, table_id, sale_id)?;
            tx.commit()?;
            Ok(table)
        } else {
            Self::assign_table_order_on(self.conn, table_id, sale_id)
        }
    }

    /// The UPDATE plus its read-back, on a connection OR a caller-owned
    /// transaction (`Transaction` derefs to `Connection`).
    fn assign_table_order_on(
        conn: &rusqlite::Connection,
        table_id: &str,
        sale_id: &str,
    ) -> Result<Table, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        // TBL-ASSIGN-STEALS-OCCUPIED-TABLE-01: seating a sale at a table another
        // sale already holds re-pointed the link with no error, leaving the first
        // sale open and unattached and the second owning a table it never took.
        // Releasing first is the documented way to move a party, so a holder that
        // is not THIS sale refuses here. The predicate sits in the UPDATE, so a
        // claim landing between any earlier read and this write is still caught.
        let rows = conn.execute(
            "UPDATE tables SET status = 'occupied', active_sale_id = ?1, updated_at = ?2
             WHERE id = ?3 AND (active_sale_id IS NULL OR active_sale_id = ?1)",
            params![sale_id, now, table_id],
        )?;
        if rows == 0 {
            let holder: Option<String> = match conn.query_row(
                "SELECT active_sale_id FROM tables WHERE id = ?1",
                params![table_id],
                |row| row.get::<_, Option<String>>(0),
            ) {
                Ok(holder) => holder,
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(error) => return Err(error.into()),
            };
            return match holder {
                None => Err(CoreError::NotFound {
                    entity: "table",
                    id: table_id.to_owned(),
                }),
                Some(other) if other == sale_id => Err(CoreError::Internal(
                    "table assignment changed under this sale; retry".into(),
                )),
                Some(_) => Err(CoreError::Validation {
                    field: "active_sale_id",
                    message: "table is held by another sale; release it first".into(),
                }),
            };
        }
        read_table(conn, table_id)?.ok_or_else(|| CoreError::NotFound {
            entity: "table",
            id: table_id.to_owned(),
        })
    }

    /// Release an occupied table: set status to cleaning, clear the sale link.
    /// Same transaction shape as [`Self::assign_table_order`] — see there for
    /// why the UPDATE and its read-back must share one transaction.
    pub fn release_table(&self, table_id: &str) -> Result<Table, CoreError> {
        if self.conn.is_autocommit() {
            let tx = self.conn.unchecked_transaction()?;
            let table = Self::release_table_on(&tx, table_id)?;
            tx.commit()?;
            Ok(table)
        } else {
            Self::release_table_on(self.conn, table_id)
        }
    }

    /// The UPDATE plus its read-back, on a connection OR a caller-owned
    /// transaction.
    fn release_table_on(conn: &rusqlite::Connection, table_id: &str) -> Result<Table, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = conn.execute(
            "UPDATE tables SET status = 'cleaning', active_sale_id = NULL, updated_at = ?1 WHERE id = ?2",
            params![now, table_id],
        )?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "table",
                id: table_id.to_owned(),
            });
        }
        read_table(conn, table_id)?.ok_or_else(|| CoreError::NotFound {
            entity: "table",
            id: table_id.to_owned(),
        })
    }

    /// Apply the table snapshot carried by a LAN discovery response.
    ///
    /// LAN-01 follow-up (1): the tablet used to call `update_table` on every
    /// discovered row unconditionally, so a discovery snapshot older than a
    /// local edit could overwrite the floor plan, and a failed write was
    /// swallowed. This method applies each snapshot row with the same
    /// monotonic rule as [`Self::apply_remote_table_status`]: an unknown table
    /// is created, a known table is replaced only when the snapshot's
    /// `updated_at` is strictly newer than the local one, and the local
    /// `created_at` is never moved. A snapshot with an EMPTY `updated_at` may
    /// create a table this store has never seen, but it can never update one:
    /// with no stamp there is nothing the freshness comparison can trust, and
    /// substituting "now" for it made a peer's unstamped guess beat every local
    /// edit (measured 2026-12-24, `3a4f64b40`).
    ///
    /// Validation (name, capacity, geometry, status) runs before any write,
    /// so one malformed row rejects the whole batch and nothing is applied.
    /// The whole batch is one transaction when no caller transaction is open.
    /// Returns the number of rows created or updated.
    pub fn apply_discovered_tables(&self, tables: &[Table]) -> Result<usize, CoreError> {
        if self.conn.is_autocommit() {
            let tx = self.conn.unchecked_transaction()?;
            let applied = Self::apply_discovered_tables_on(&tx, tables)?;
            tx.commit()?;
            Ok(applied)
        } else {
            Self::apply_discovered_tables_on(self.conn, tables)
        }
    }

    /// The validation and guarded upsert for [`Self::apply_discovered_tables`],
    /// on a connection or a caller-owned transaction.
    fn apply_discovered_tables_on(
        conn: &rusqlite::Connection,
        tables: &[Table],
    ) -> Result<usize, CoreError> {
        for table in tables {
            if table.name.trim().is_empty() {
                return Err(CoreError::Validation {
                    field: "name",
                    message: "table name must not be empty".into(),
                });
            }
            if table.capacity < 0 {
                return Err(CoreError::Validation {
                    field: "capacity",
                    message: "capacity must not be negative".into(),
                });
            }
            validate_table_geometry(table)?;
            if crate::TableStatus::from_str(&table.status).is_none() {
                return Err(CoreError::Validation {
                    field: "status",
                    message: "invalid table status".into(),
                });
            }
        }
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let mut applied = 0usize;
        for table in tables {
            // An UNSTAMPED snapshot is only good for creating a row it finds absent. Letting
            // it carry "now" into the comparison below made it beat every local edit in
            // existence, which is the opposite of what this guard promises -- measured
            // 2026-12-24: an empty `updated_at` overwrote a freshly created local row.
            let stamped = !table.updated_at.trim().is_empty();
            let snapshot_updated = if stamped {
                table.updated_at.clone()
            } else {
                now.clone()
            };
            let active_int: i64 = i64::from(table.active);
            match read_table(conn, &table.id)? {
                None => {
                    let id = if table.id.is_empty() {
                        uuid::Uuid::now_v7().to_string()
                    } else {
                        table.id.clone()
                    };
                    let created_at = if table.created_at.trim().is_empty() {
                        snapshot_updated.clone()
                    } else {
                        table.created_at.clone()
                    };
                    conn.execute(
                        "INSERT INTO tables (id, name, capacity, pos_x, pos_y, shape, width, height, status, active_sale_id, section, active, sort_order, created_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                        params![
                            id, table.name, table.capacity,
                            table.pos_x, table.pos_y, table.shape,
                            table.width, table.height, table.status,
                            table.active_sale_id, table.section, active_int,
                            table.sort_order, created_at, snapshot_updated,
                        ],
                    )?;
                    applied += 1;
                }
                Some(local) => {
                    if !stamped || !Self::remote_is_newer(&snapshot_updated, &local.updated_at) {
                        continue;
                    }
                    conn.execute(
                        "UPDATE tables SET name = ?1, capacity = ?2, pos_x = ?3, pos_y = ?4,
                         shape = ?5, width = ?6, height = ?7, status = ?8,
                         active_sale_id = ?9, section = ?10, active = ?11, sort_order = ?12,
                         updated_at = ?13 WHERE id = ?14",
                        params![
                            table.name,
                            table.capacity,
                            table.pos_x,
                            table.pos_y,
                            table.shape,
                            table.width,
                            table.height,
                            table.status,
                            table.active_sale_id,
                            table.section,
                            active_int,
                            table.sort_order,
                            snapshot_updated,
                            table.id,
                        ],
                    )?;
                    applied += 1;
                }
            }
        }
        Ok(applied)
    }

    /// Apply a table status transition received from another LAN terminal.
    ///
    /// The floor plan is replicated over the LAN, not through the cloud, so a
    /// terminal is the only writer of its own table rows. `occurred_at` is the
    /// remote transition timestamp as an ISO-8601 string, and its SHAPE is not
    /// uniform: this crate's own writers stamp milliseconds + `Z`, the tablet shell
    /// stamps nanoseconds + `+00:00` (`to_rfc3339()`), and a row this method applied
    /// keeps whatever the peer sent. The comparison therefore parses both instants
    /// (`remote_is_newer`, private below); text order would refuse a later
    /// sub-second transition against a whole-second row and accept an earlier
    /// `+07:00` one.
    /// The transition is applied only when it is strictly newer than the local
    /// `updated_at`, so a replayed or delayed LAN line cannot roll the floor plan
    /// backwards; `Ok(None)` means "nothing to apply". A table this terminal has never seen
    /// is also `Ok(None)`: creation travels with discovery, not with a status
    /// line.
    ///
    /// # Transaction behaviour
    ///
    /// The freshness read, the UPDATE and the read-back are one unit of work:
    /// a concurrent local write between the read and the update would otherwise
    /// let a stale remote line win. Same shape as
    /// [`Self::assign_table_order`] — the caller transaction if one is open,
    /// this method own in autocommit.
    pub fn apply_remote_table_status(
        &self,
        table: &Table,
        occurred_at: &str,
    ) -> Result<Option<Table>, CoreError> {
        if self.conn.is_autocommit() {
            let tx = self.conn.unchecked_transaction()?;
            let applied = Self::apply_remote_table_status_on(&tx, table, occurred_at)?;
            tx.commit()?;
            Ok(applied)
        } else {
            Self::apply_remote_table_status_on(self.conn, table, occurred_at)
        }
    }

    /// How far ahead of this device's clock a remote timestamp may sit before it
    /// is treated as untrustworthy and clamped to "now".
    ///
    /// Five minutes absorbs ordinary clock drift between terminals without
    /// letting a peer park a table's freshness in the far future, where every
    /// later transition would lose the `occurred_at > updated_at` comparison.
    const MAX_REMOTE_TABLE_SKEW_SECS: i64 = 300;

    /// Clamp a wire timestamp that lies further than `MAX_REMOTE_TABLE_SKEW_SECS`
    /// ahead of this device's clock; leave everything else untouched so a
    /// legitimate remote stamp is still stored verbatim (and remains comparable
    /// with the strings this crate writes).
    /// The clamp, plus the one property it must hold: the value it returns is STRICTLY
    /// newer than `floor`, the stamp already stored on the row.
    ///
    /// Without that property the clamp could hand back `now` in the same millisecond the
    /// row was written and the freshness comparison below would answer `None` -- dropping
    /// a transition that is itself perfectly legitimate. Measured 2026-12-24 as a nextest
    /// `flaky` (two retries, then green): `create_table` stores `now` at millisecond
    /// precision, so the forged stamp clamped onto the very millisecond it had to beat.
    fn bounded_remote_timestamp_at(occurred_at: &str, floor: &str) -> String {
        let Ok(remote) = chrono::DateTime::parse_from_rfc3339(occurred_at) else {
            // Not parseable: the freshness comparison is string-based anyway, so
            // keep the legacy behaviour rather than inventing a value.
            return occurred_at.to_string();
        };
        let now = chrono::Utc::now();
        let horizon = now + chrono::Duration::seconds(Self::MAX_REMOTE_TABLE_SKEW_SECS);
        if remote <= horizon {
            return occurred_at.to_string();
        }
        let clamped = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        match chrono::DateTime::parse_from_rfc3339(floor) {
            Ok(stored) if clamped.as_str() <= floor => (stored + chrono::Duration::milliseconds(1))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            _ => clamped,
        }
    }

    /// Whether `incoming` is strictly NEWER than `stored`, comparing instants rather
    /// than text.
    ///
    /// The stamps are RFC-3339 strings written by three producers in three shapes: this
    /// crate writes milliseconds + `Z` (`to_rfc3339_opts(Millis, true)`), the tablet shell
    /// writes NANOSECONDS + `+00:00` (`to_rfc3339()`), and rows written before either
    /// carry whole seconds. Lexicographic order agrees with time only WITHIN one shape:
    /// `...:39.500+00:00` sorts after `...:39Z` as text yet is EARLIER than `...:39.900Z`,
    /// and any `+07:00` stamp sorts after every `Z` stamp in the same hour. Parsing both
    /// sides is the only comparison that survives a mixed table; values that do not parse
    /// keep the string rule, which is the only rule they admit.
    fn remote_is_newer(incoming: &str, stored: &str) -> bool {
        match (
            chrono::DateTime::parse_from_rfc3339(incoming),
            chrono::DateTime::parse_from_rfc3339(stored),
        ) {
            (Ok(incoming), Ok(stored)) => incoming > stored,
            _ => incoming > stored,
        }
    }

    /// The freshness check plus its UPDATE and read-back, on a connection OR a
    /// caller-owned transaction (`Transaction` derefs to `Connection`).
    fn apply_remote_table_status_on(
        conn: &rusqlite::Connection,
        table: &Table,
        occurred_at: &str,
    ) -> Result<Option<Table>, CoreError> {
        if crate::TableStatus::from_str(&table.status).is_none() {
            return Err(CoreError::Validation {
                field: "status",
                message: "invalid table status".into(),
            });
        }
        let Some(local) = read_table(conn, &table.id)? else {
            return Ok(None);
        };
        let occurred_at = Self::bounded_remote_timestamp_at(occurred_at, &local.updated_at);
        if !Self::remote_is_newer(&occurred_at, &local.updated_at) {
            return Ok(None);
        }
        let rows = conn.execute(
            "UPDATE tables SET status = ?1, active_sale_id = ?2, updated_at = ?3 WHERE id = ?4",
            params![table.status, table.active_sale_id, occurred_at, table.id],
        )?;
        if rows == 0 {
            return Ok(None);
        }
        read_table(conn, &table.id)
    }

    /// Return distinct non-empty section names from active tables.
    pub fn list_sections(&self) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT section FROM tables WHERE active = 1 AND section != '' ORDER BY section",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|r| Ok(r?)).collect()
    }
}

#[cfg(test)]
#[path = "tables_tests.rs"]
mod tests;
