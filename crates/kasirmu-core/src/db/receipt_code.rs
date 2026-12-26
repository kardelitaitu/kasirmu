//! Index ids for the receipt hierarchy code.
//!
//! An index id is allocated at registration and printed as dynamic-width
//! Base62 characters inside the receipt code (`01-02-260929-10a-000123`). The
//! allocator is a **lowest-available slot recycler** (plan §4.1): it hands out
//! the lowest positive integer (1, 2, 3…) not currently held by an active
//! entity in the tenant, and when an entity (location, terminal, staff) is
//! deleted its index id is released and reclaimed by the next entity — this is
//! the intended, spec'd behaviour, not a leak.
//!
//! `0` is never allocated: `"00"` is the display sentinel for "no staff"
//! (kiosk and system sales; [`INDEX_ID_NONE`](crate::db::receipt_code::INDEX_ID_NONE)).
//! The ceiling is `14,776,335` ($62^4 - 1$) — four Base62 digits is all the field
//! can express — and the allocator refuses rather than wraps, because a wrap
//! would reissue live codes.
//!
//! "Active" is expressed per entity kind, and the three kinds do NOT share one
//! predicate — see the `extra_where` arm in
//! `allocate_entity_index_with_ceiling_on_conn` (private, so named rather than
//! linked). Only `users` is soft-deleted (`20261009_staff_trash.sql` adds
//! `deleted_at`), so only the `User` arm carries `AND deleted_at IS NULL`; a
//! trashed staff member must not hold a slot. Neither `locations` nor `terminals`
//! has that column — their rows are removed outright — so their arm is empty and a
//! deleted row frees its index by no longer existing. Adding a `deleted_at` to
//! either table later would make its arm silently over-allocate unless this arm is
//! updated with it.
//!
//! Design and decisions: docs/plans/_active/receipt-hierarchy-code.md

use rusqlite::{OptionalExtension, params};

use crate::CoreError;

pub use foundation::receipt_code::*;

impl crate::db::Store<'_> {
    /// Allocate the lowest available index id for `(tenant_id, kind)`.
    ///
    /// Finds the lowest positive integer (1, 2, 3...) not currently in use by
    /// an active entity in the tenant's database. When an entity (location,
    /// terminal, staff) is deleted, its index id is reclaimed and recycled for
    /// the next new entity.
    ///
    /// Must be called inside a transaction.
    pub fn allocate_entity_index(
        &self,
        tx: &rusqlite::Transaction<'_>,
        tenant_id: &str,
        kind: EntityIndexKind,
        now: &str,
    ) -> Result<i64, CoreError> {
        Self::allocate_entity_index_with_ceiling(tx, tenant_id, kind, now, INDEX_ID_MAX)
    }

    /// Allocate the lowest available index id for `(tenant_id, kind)` on an
    /// arbitrary connection (which may already be inside a transaction).
    pub fn allocate_entity_index_on_conn(
        &self,
        conn: &rusqlite::Connection,
        tenant_id: &str,
        kind: EntityIndexKind,
        now: &str,
    ) -> Result<i64, CoreError> {
        Self::allocate_entity_index_with_ceiling_on_conn(conn, tenant_id, kind, now, INDEX_ID_MAX)
    }

    pub(crate) fn allocate_entity_index_with_ceiling(
        tx: &rusqlite::Transaction<'_>,
        tenant_id: &str,
        kind: EntityIndexKind,
        now: &str,
        ceiling: i64,
    ) -> Result<i64, CoreError> {
        Self::allocate_entity_index_with_ceiling_on_conn(tx, tenant_id, kind, now, ceiling)
    }

    pub(crate) fn allocate_entity_index_with_ceiling_on_conn(
        conn: &rusqlite::Connection,
        tenant_id: &str,
        kind: EntityIndexKind,
        _now: &str,
        ceiling: i64,
    ) -> Result<i64, CoreError> {
        let (table, extra_where) = match kind {
            EntityIndexKind::Location => ("locations", ""),
            EntityIndexKind::Terminal => ("terminals", ""),
            EntityIndexKind::User => ("users", "AND deleted_at IS NULL"),
        };

        let query = format!(
            "SELECT CASE 
                WHEN NOT EXISTS (
                    SELECT 1 FROM {table} 
                    WHERE tenant_id = ?1 AND index_id = 1 {extra_where}
                ) THEN 1
                ELSE COALESCE(
                    (
                        SELECT t1.index_id + 1
                        FROM {table} t1
                        WHERE t1.tenant_id = ?1 AND t1.index_id IS NOT NULL {extra_where}
                          AND NOT EXISTS (
                              SELECT 1 FROM {table} t2
                              WHERE t2.tenant_id = ?1 AND t2.index_id = t1.index_id + 1 {extra_where}
                          )
                        ORDER BY t1.index_id ASC
                        LIMIT 1
                    ),
                    1
                )
            END"
        );

        let allocated: i64 = conn.query_row(&query, params![tenant_id], |row| row.get(0))?;

        if allocated > ceiling {
            return Err(CoreError::Validation {
                field: "index_id",
                message: format!(
                    "index id exhausted: {} for tenant '{}' has reached {ceiling}; \
                     the 4-digit Base62 field cannot express another",
                    kind.as_str(),
                    tenant_id
                ),
            });
        }
        Ok(allocated)
    }
}

impl crate::db::Store<'_> {
    /// Ensure `receipt_number_counters` table has the `tenant_id` column and
    /// composite primary key `(tenant_id, terminal_idx, fiscal_year)`.
    ///
    /// Rebuilds the table if a pre-existing local database ran an early
    /// draft of 20261006_receipt_hierarchy_code.sql before `tenant_id` was added.
    pub fn ensure_receipt_counters_table(
        &self,
        tx: &rusqlite::Transaction<'_>,
    ) -> Result<(), CoreError> {
        // Clippy pedantic: `map(|..| ..).unwrap_or(false)` is `is_ok_and`.
        let has_tenant_id: bool = tx
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('receipt_number_counters') WHERE name = 'tenant_id'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .is_ok_and(|c| c > 0);

        if !has_tenant_id {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS receipt_number_counters_new (
                     tenant_id     TEXT NOT NULL DEFAULT 'default',
                     terminal_idx  TEXT NOT NULL,
                     fiscal_year   TEXT NOT NULL,
                     counter       INTEGER NOT NULL DEFAULT 0,
                     updated_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                     PRIMARY KEY (tenant_id, terminal_idx, fiscal_year)
                 );
                 INSERT OR IGNORE INTO receipt_number_counters_new (tenant_id, terminal_idx, fiscal_year, counter, updated_at)
                     SELECT 'default', terminal_idx, fiscal_year, counter, updated_at FROM receipt_number_counters;
                 DROP TABLE receipt_number_counters;
                 ALTER TABLE receipt_number_counters_new RENAME TO receipt_number_counters;",
            )?;
        }
        Ok(())
    }

    /// Claim the next continuous receipt sequence for `(tenant_id, terminal_idx,
    /// fiscal_year)`.
    ///
    /// The whole concurrency contract is one statement — `INSERT ... ON CONFLICT
    /// DO UPDATE ... RETURNING`. The first claim of a (tenant, terminal, year)
    /// seeds `counter = 1`; every later claim in the same year increments it.
    /// The series is continuous, so a terminal re-bound to another location keeps
    /// its number rather than restarting — the location segment still differs, so
    /// `01-02-…-000123` and `03-02-…-000124` are distinct strings.
    ///
    /// Must be called inside the checkout transaction, beside the statutory
    /// claim, so a rolled-back sale consumes no number. On reaching
    /// [`SEQUENCE_MAX`] the caller is expected to roll back — that is what stops
    /// a refused claim from advancing the counter.
    pub fn claim_receipt_sequence(
        &self,
        tx: &rusqlite::Transaction<'_>,
        tenant_id: &str,
        terminal_idx: &str,
        fiscal_year: &str,
    ) -> Result<i64, CoreError> {
        self.ensure_receipt_counters_table(tx)?;

        let claimed: i64 = tx.query_row(
        "INSERT INTO receipt_number_counters (tenant_id, terminal_idx, fiscal_year, counter, updated_at)
         VALUES (?1, ?2, ?3, 1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT(tenant_id, terminal_idx, fiscal_year)
             DO UPDATE SET counter = receipt_number_counters.counter + 1,
                           updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         RETURNING counter",
        params![tenant_id, terminal_idx, fiscal_year],
        |row| row.get(0),
    )?;

        if claimed > SEQUENCE_MAX {
            return Err(CoreError::Validation {
                field: "receipt_sequence",
                message: format!(
                    "receipt sequence exhausted for terminal '{terminal_idx}' fiscal year '{fiscal_year}': \
                 reached {claimed}, the 6-digit tail cannot exceed {SEQUENCE_MAX}",
                ),
            });
        }
        Ok(claimed)
    }

    /// Get an entity's `index_id`, allocating it lazily (once, never reused)
    /// when a legacy row still lacks one.
    ///
    /// Used at checkout so the receipt hierarchy code works on data created
    /// before indices were allocated, without a separate backfill step. The
    /// read-then-allocate runs inside the caller's transaction, so a
    /// rolled-back sale consumes no index. `table` is a compile-time constant
    /// (`locations` / `terminals` / `users`), never caller input.
    fn ensure_entity_index(
        &self,
        tx: &rusqlite::Transaction<'_>,
        tenant_id: &str,
        kind: EntityIndexKind,
        table: &str,
        entity_id: &str,
        now: &str,
    ) -> Result<i64, CoreError> {
        let existing: Option<i64> = tx
            .query_row(
                &format!("SELECT index_id FROM {table} WHERE id = ?1 AND tenant_id = ?2"),
                params![entity_id, tenant_id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten();
        if let Some(idx) = existing {
            return Ok(idx);
        }
        let idx = self.allocate_entity_index(tx, tenant_id, kind, now)?;
        tx.execute(
            &format!("UPDATE {table} SET index_id = ?1 WHERE id = ?2"),
            params![idx, entity_id],
        )?;
        Ok(idx)
    }

    /// Mint the frozen receipt hierarchy code for a sale, or return
    /// `None` when it cannot be formed.
    ///
    /// Returns `(display_code, terminal_id)` — `terminal_id` is the raw
    /// terminal id (for `sales.terminal_id`), `display_code` is the assembled
    /// string. When no terminal is known the code cannot be formed, so both
    /// are `None` and the caller keeps today's behaviour (no code). A code
    /// that cannot be formed is *not* an error: the sale must still complete.
    ///
    /// Indices are resolved (and allocated lazily when missing) and the
    /// sequence is claimed inside `tx`, so the whole mint is atomic with the
    /// sale — a voided sale consumes neither an index nor a number.
    pub fn mint_receipt_code(
        &self,
        tx: &rusqlite::Transaction<'_>,
        tenant_id: &str,
        location_id: &str,
        terminal_id: Option<&str>,
        staff_user_id: &str,
        now_utc: &str,
    ) -> Result<(Option<String>, Option<String>), CoreError> {
        let terminal_id = terminal_id.map(str::to_string);
        // Staff index: an empty user (kiosk / system sale) is the 00 sentinel.
        let staff_idx = if staff_user_id.is_empty() {
            INDEX_ID_NONE
        } else {
            self.ensure_entity_index(
                tx,
                tenant_id,
                EntityIndexKind::User,
                "users",
                staff_user_id,
                now_utc,
            )?
        };
        let loc_idx = self.ensure_entity_index(
            tx,
            tenant_id,
            EntityIndexKind::Location,
            "locations",
            location_id,
            now_utc,
        )?;
        let Some(term_id) = terminal_id.as_deref() else {
            return Ok((None, None));
        };
        let term_idx = self.ensure_entity_index(
            tx,
            tenant_id,
            EntityIndexKind::Terminal,
            "terminals",
            term_id,
            now_utc,
        )?;

        let tz: Option<String> = tx
            .query_row(
                "SELECT timezone FROM locations WHERE id = ?1",
                params![location_id],
                |r| r.get(0),
            )
            .optional()?;
        let (yymmdd, fiscal_year) = resolve_receipt_date(now_utc, tz.as_deref().unwrap_or("UTC"))?;
        let seq = self.claim_receipt_sequence(
            tx,
            tenant_id,
            &format_base62_index(term_idx),
            &fiscal_year,
        )?;
        let code = assemble_receipt_code(loc_idx, term_idx, &yymmdd, staff_idx, seq);
        Ok((Some(code), terminal_id))
    }
}

#[cfg(test)]
#[path = "receipt_code_tests.rs"]
mod tests;
