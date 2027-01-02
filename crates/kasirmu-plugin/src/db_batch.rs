//! Atomic batch execution for the plugin SQL validator doors,
//! split out of `db.rs` when the savepoint runner pushed that file
//! over the production size budget.

/// Run `sql` as one atomic batch inside a savepoint: a failure
/// part-way through rolls back the statements that already ran
/// instead of leaving them committed behind a refusal that reads
/// as though nothing ran, so a retry re-applies the whole batch,
/// never the tail of it. A savepoint rather than a transaction,
/// so a connection the host handed over inside its own
/// transaction keeps that transaction as the outer boundary.
/// Plugin SQL cannot release the savepoint itself: transaction
/// control is refused by `super::validate_sql` before the batch
/// runs.
pub(super) fn run_batch_atomically(
    conn: &mut rusqlite::Connection,
    sql: &str,
) -> Result<(), rusqlite::Error> {
    let mut savepoint = conn.savepoint()?;
    match savepoint.execute_batch(sql) {
        Ok(()) => savepoint.commit(),
        Err(e) => {
            // Best effort: dropping the savepoint retries the
            // rollback and releases it, so a failed explicit
            // rollback (the engine may already have rolled the
            // whole transaction back) never masks the batch
            // error the plugin must see.
            let _ = savepoint.rollback();
            Err(e)
        }
    }
}
