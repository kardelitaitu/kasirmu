//! LAN CRDT delta replication: persist a peer's offline mutation batch.
//!
//! Both app shells (`apps/desktop-tauri/src/setup_lan.rs` and
//! `apps/mobile-tauri/src/setup_lan.rs`) used to inline the same INSERT for a
//! `CrdtSyncEvent::DeltaBroadcast`, and both wrote `item.priority.as_str()`
//! (`"critical"`/`"normal"`/`"low"`) into the INTEGER `priority` column while
//! every other writer stores the numeric tier (`item.priority as i32`). SQLite
//! keeps a non-numeric string in an INTEGER column as TEXT, and the queue is
//! ordered by `priority ASC`, so replicated rows sorted after every local row
//! and decoded back as `SyncPriority::Normal` (type error → default) — a
//! replicated Critical sale lost its precedence. The inline arms also discarded
//! every execute error with `let _ =` and discarded the commit result.
//!
//! Invariant: the whole batch is ONE transaction; a failed insert rolls the
//! batch back and is returned as `Err` rather than leaving a partial replica.
//! Replay is idempotent via `INSERT OR IGNORE`; the return value counts rows
//! actually inserted (0 on replay).

use rusqlite::params;

use crate::db::Store;
use crate::error::CoreError;
use crate::offline::OfflineQueueItem;

impl Store<'_> {
    /// Persist a replicated LAN CRDT delta batch into the local offline queue.
    ///
    /// Every row keeps its source identity: id, action, payload, tenant,
    /// created_at, priority (stored as the numeric tier the column expects),
    /// origin terminal and sale id. Status is forced to `pending` and
    /// retry_count to 0, which is what the old inline INSERT bound.
    ///
    /// One transaction for the whole batch. Returns the number of rows inserted;
    /// a replayed batch inserts nothing and still succeeds.
    pub fn apply_crdt_delta_batch(&self, batch: &[OfflineQueueItem]) -> Result<usize, CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let mut inserted = 0usize;
        for item in batch {
            inserted += tx.execute(
                "INSERT OR IGNORE INTO offline_queue
                 (id, action, payload, status, retry_count, tenant_id, created_at, priority, origin_terminal_id, sale_id)
                 VALUES (?1, ?2, ?3, 'pending', 0, ?4, ?5, ?6, ?7, ?8)",
                params![
                    item.id,
                    item.action,
                    item.payload,
                    item.tenant_id,
                    item.created_at,
                    item.priority as i32,
                    item.origin_terminal_id,
                    item.sale_id
                ],
            )?;
        }
        tx.commit()?;
        Ok(inserted)
    }
}
