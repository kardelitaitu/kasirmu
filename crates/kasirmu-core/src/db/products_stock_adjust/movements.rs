//! Stock-movement reads and ledger retention (part of the
//! `products_stock_adjust` module).
//!
//! Key functions: `list_stock_movements` (the immutable delta ledger for
//! audit and sync) and `archive_stock_movements` (copy old rows to
//! `stock_movements_archive`, consolidate them into one `archive-rollup`
//! movement per product AND location, delete them from the live table).
//!
//! Invariants: rollup rows are never re-archived; each item group is
//! processed in its own transaction; incremental vacuum runs once after
//! all groups.

use super::*;

// ── Hoisted SQL ───────────────────────────────────────────────────────
//
// `stock_movements` is the immutable delta ledger: it grows with every sale and
// every adjustment and is never pruned except by the archive sweeper, so a
// lost index seek here is paid for the life of the install on the movement
// history and on the ledger sum behind every stock read. The static text of
// the two readers below is hoisted to `pub` constants for the same reason as
// `DAILY_REVENUE_SQL` (`db/reports/revenue.rs`): the query-plan probe
// (`tests/integration/query_plan_probe.rs`) is a SEPARATE crate, so it can
// only import `pub` items, and a probe that holds its own COPY of a query
// stays green when the real one is reshaped back into the scanning form.
//
// Purely textual: each method prepares exactly the string it did before, and
// the continuation indentation inside each literal is the original one - the
// text is relocated, not re-indented. Each literal spans lines, so each
// constant carries `#[rustfmt::skip]`: rustfmt re-indents a multi-line
// literal's continuation lines, which would silently rewrite the text under
// test (see the note on `LIST_AUDIT_ENTRIES_SQL` in `db/audit.rs`).

/// `Store::list_stock_movements`: one product's ledger, newest first, paged.
///
/// `#[rustfmt::skip]` is load-bearing: rustfmt would re-indent the literal's
/// continuation lines and change the text the product prepares.
#[rustfmt::skip]
pub const LIST_STOCK_MOVEMENTS_SQL: &str = "SELECT id, item_id, delta, reason, source_terminal_id, source_user_id,
                    store_id, created_at
             FROM stock_movements
             WHERE item_id = ?1
             -- MOVEMENT-PAGE-ORDER-01: movements written by one operation share a
             -- timestamp; without a tiebreak the OFFSET pages are not a partition.
             ORDER BY created_at DESC, id DESC
             LIMIT ?2 OFFSET ?3";

/// `Store::archive_stock_movements`: the item groups the sweeper may archive,
/// excluding rows an earlier sweep already rolled up.
///
/// `#[rustfmt::skip]` for the same reason as [`LIST_STOCK_MOVEMENTS_SQL`].
#[rustfmt::skip]
pub const STOCK_MOVEMENTS_ARCHIVABLE_ITEMS_SQL: &str = "SELECT DISTINCT item_id
             FROM stock_movements
             WHERE created_at < ?1
               AND reason != 'archive-rollup'
             LIMIT ?2";

impl Store<'_> {
    /// List all stock movement rows for a product, ordered by time (ADR #6).
    ///
    /// Returns the complete immutable delta ledger for audit and sync.
    pub fn list_stock_movements(
        &self,
        product_id: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<StockMovement>, CoreError> {
        let mut stmt = self.conn.prepare(LIST_STOCK_MOVEMENTS_SQL)?;
        let rows = stmt.query_map(params![product_id, limit, offset], |row| {
            Ok(StockMovement {
                id: row.get(0)?,
                item_id: row.get(1)?,
                delta: row.get(2)?,
                reason: row.get(3)?,
                source_terminal_id: row.get(4)?,
                source_user_id: row.get(5)?,
                store_id: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Archive stock movements older than `older_than_days` days.
    ///
    /// Uses archive-rollup consolidation (ADR #6 Q4 / P-1 Ledger Retention):
    ///
    /// 1. Copies old rows to `stock_movements_archive` for audit compliance.
    /// 2. Inserts one rollup row per (product, location) — `SUM(delta)` of
    ///    that location's archived rows, with `reason: 'archive-rollup'`.
    ///    Per location, not per product: `rebuild_stock_summary` re-derives
    ///    `stock_summary` from this ledger, so a single canonical-default
    ///    rollup would move every archived unit to the canonical location on
    ///    the next rebuild (STK-01).
    /// 3. Deletes old rows from the live table.
    ///
    /// Rollup rows are excluded from future archiving via `WHERE reason != 'archive-rollup'`.
    /// Each item_id group is processed in its own transaction so concurrent
    /// `adjust_stock` calls are never blocked for long.
    ///
    /// Capped at `max_groups` item_id groups per call to bound runtime
    /// (subsequent calls pick up remaining groups — idempotent).
    ///
    /// Returns the number of item groups that were archived.
    pub fn archive_stock_movements(
        &self,
        older_than_days: i64,
        max_groups: usize,
    ) -> Result<usize, CoreError> {
        // Compute the cutoff timestamp (now minus older_than_days), in the
        // SAME shape the column writes.
        //
        // `stock_movements.created_at` defaults to
        // `strftime('%Y-%m-%dT%H:%M:%fZ', 'now')` — MILLISECOND precision, 24
        // characters, `…:00.000Z`. This cutoff used to be built with
        // `SecondsFormat::Secs`, which renders `…:00Z` (20 characters, no
        // fractional part), and the three comparisons below are lexical
        // (`created_at < ?`) against that millisecond column. At index 19 the
        // stored row has `.` (0x2E) and the Secs cutoff has `Z` (0x5A), so
        // `.` sorts BELOW `Z` and a row stamped in the SAME whole second as the
        // cutoff still satisfies `<`: measured, a row 500ms AFTER the cutoff is
        // archived. The window is sub-second, so on a day-scale retention this
        // archives slightly early rather than losing anything — real but small.
        //
        // `Millis` is both the column's precision and the idiom used for `now`
        // below, so this now has one shape rather than two in one function.
        let cutoff = chrono::Utc::now() - chrono::Duration::days(older_than_days);
        let cutoff_str = cutoff.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        // Find item_ids that have archivable rows (excluding rollup rows).
        let mut stmt = self.conn.prepare(STOCK_MOVEMENTS_ARCHIVABLE_ITEMS_SQL)?;
        let item_ids: Vec<String> = stmt
            .query_map(
                params![
                    cutoff_str,
                    i64::try_from(max_groups).map_err(|_| CoreError::Validation {
                        field: "max_groups",
                        message: format!("group limit {max_groups} exceeds i64"),
                    })?
                ],
                |row| row.get(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;

        if item_ids.is_empty() {
            return Ok(0);
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let mut groups_archived = 0usize;

        const ARCHIVE_BATCH_SIZE: usize = 50;
        for chunk in item_ids.chunks(ARCHIVE_BATCH_SIZE) {
            let tx = self.conn.unchecked_transaction()?;

            {
                let mut insert_archive = tx.prepare_cached(
                    "INSERT INTO stock_movements_archive
                     SELECT id, item_id, delta, reason,
                            source_terminal_id, source_user_id,
                            store_id, created_at,
                            location_id, inventory_transaction_id
                     FROM stock_movements
                     WHERE item_id = ?1
                       AND created_at < ?2
                       AND reason != 'archive-rollup'",
                )?;

                // STK-01: one rollup row per (item_id, location_id). A single
                // rollup pinned to the canonical default location would keep the
                // product TOTAL but destroy its per-location attribution, and
                // rebuild_stock_summary re-derives stock_summary from this
                // ledger — so the next rebuild would move every archived unit to
                // the canonical location. The totals are read per location and
                // inserted below with a fresh id each sweep (a deterministic id
                // would collide with the previous sweep's rollup, which is
                // deliberately never archived).
                let mut select_rollup_totals = tx.prepare_cached(
                    "SELECT location_id, COALESCE(SUM(delta), 0)
                     FROM stock_movements
                     WHERE item_id = ?1
                       AND created_at < ?2
                       AND reason != 'archive-rollup'
                     GROUP BY location_id",
                )?;

                let mut insert_rollup = tx.prepare_cached(
                    "INSERT INTO stock_movements
                         (id, item_id, delta, reason, store_id, created_at,
                          location_id, inventory_transaction_id)
                     VALUES (?1, ?2, ?3, 'archive-rollup', '', ?4, ?5, NULL)",
                )?;

                let mut delete_movements = tx.prepare_cached(
                    "DELETE FROM stock_movements
                     WHERE item_id = ?1
                       AND created_at < ?2
                       AND reason != 'archive-rollup'",
                )?;

                for item_id in chunk {
                    // 1. Copy old rows to archive (skip previous rollup rows). Post
                    //    ADR-18 §2b + migration 080 stock_movements_archive gained
                    //    a `location_id` column (NOT NULL DEFAULT canonical UUID);
                    //    post ADR-18 §9c + migration 085 it also gained a nullable
                    //    `inventory_transaction_id` FK column. The select-list below
                    //    must enumerate ALL 10 columns in the same order as the
                    //    CREATE TABLE from migration 072 + ALTERs from 080/085,
                    //    otherwise SQLite rejects with "X columns but Y values
                    //    were supplied" and the archive transaction rolls back.
                    insert_archive.execute(params![item_id, cutoff_str])?;

                    // 2. Insert one rollup row per location, consolidating that
                    //    location's archived deltas. location_id is NOT NULL on
                    //    stock_movements (migration 080), so every grouped row has
                    //    a real location to attribute to. Post migration 085
                    //    inventory_transaction_id is NULLABLE; a rollup has no
                    //    original inventory_transaction session because it
                    //    consolidates several — NULL is correct.
                    let totals: Vec<(String, i64)> = select_rollup_totals
                        .query_map(params![item_id, cutoff_str], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                        })?
                        .collect::<Result<_, _>>()?;
                    for (location_id, delta) in totals {
                        insert_rollup.execute(params![
                            uuid::Uuid::now_v7().to_string(),
                            item_id,
                            delta,
                            now,
                            location_id,
                        ])?;
                    }

                    // 3. Delete old rows from the live table.
                    delete_movements.execute(params![item_id, cutoff_str])?;

                    groups_archived += 1;
                }
            }

            tx.commit()?;
        }

        // Run incremental vacuum once after all groups to reclaim disk space.
        self.conn
            .execute_batch("PRAGMA incremental_vacuum(50)")
            .map_err(|e| CoreError::Internal(format!("incremental_vacuum failed: {e}")))?;

        Ok(groups_archived)
    }
}
