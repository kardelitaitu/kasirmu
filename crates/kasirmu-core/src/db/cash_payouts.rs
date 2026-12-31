//! Cash payout (safe drop) database operations.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 6)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: validates amount>0 and open shift; COR-28 INFO: FIXED (C18, slice P1.2) — the INSERT is now a compare-and-set inside one transaction (`status = 'open'` evaluated at write time), so a shift closed between the pre-read and the write yields zero rows and is refused with the same closed-shift error instead of accepting cash against a closed drawer
next: none | perf: N/A
*/

use rusqlite::{Transaction, TransactionBehavior, params};

use crate::CashPayout;
use crate::error::CoreError;

use super::Store;

impl Store<'_> {
    /// Record a cash payout (safe drop) against an open shift.
    ///
    /// Returns `CoreError::Validation` if the shift is not found or is
    /// already closed, or if `amount_minor ≤ 0`.
    pub fn create_cash_payout(
        &self,
        shift_id: &str,
        amount_minor: i64,
        reason: &str,
    ) -> Result<CashPayout, CoreError> {
        if amount_minor <= 0 {
            return Err(CoreError::Validation {
                field: "amount_minor",
                message: "amount_minor must be > 0".into(),
            });
        }
        // MONEY-BOUNDS: ceiling twin of the sign guard above — a payout
        // above the ceiling wraps the shift's expected-cash arithmetic
        // (see foundation::money::MAX_MINOR_UNITS).
        if !foundation::money::minor_within_ceiling(amount_minor) {
            return Err(CoreError::Validation {
                field: "amount_minor",
                message: format!(
                    "amount_minor {amount_minor} exceeds the maximum of {} minor units",
                    foundation::money::MAX_MINOR_UNITS
                ),
            });
        }

        // Fast-path rejection of the two caller-visible failures (missing
        // shift, already-closed shift), with the precise error — the same
        // shape as `void_sale`.
        let shift = self
            .get_shift(shift_id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "shift",
                id: shift_id.to_owned(),
            })?;
        if shift.is_closed() {
            return Err(CoreError::Validation {
                field: "status",
                message: "cannot add payout to a closed shift".into(),
            });
        }

        let payout = CashPayout::new(shift_id, amount_minor, reason);
        let now = &payout.created_at;

        // COR-28 (C18): the check above reads OUTSIDE this transaction, so a
        // concurrent close can land between the read and the write and let
        // cash leave the drawer against a closed shift. The INSERT is
        // therefore a compare-and-set: `status = 'open'` is evaluated at
        // write time inside the transaction, so a shift that closed in that
        // window yields zero rows and is refused with the same closed-shift
        // error (the `void_sale` shape, sales_lifecycle.rs).
        //
        // O-M67: IMMEDIATE, not the DEFERRED `unchecked_transaction` this used
        // to open. A deferred transaction takes no lock until the INSERT, so
        // the read and the compare-and-set above were not atomic and the
        // window was as wide as the gap between the two statements. IMMEDIATE
        // contends at BEGIN, where the connection's 5000 ms busy_timeout
        // applies (the argument at sales_checkout.rs:241), so the caller
        // serialises against a concurrent close before it reads the shift.
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let rows = tx.execute(
            "INSERT INTO cash_payouts (id, shift_id, amount_minor, reason, created_at)
             SELECT ?1, ?2, ?3, ?4, ?5
             WHERE EXISTS (SELECT 1 FROM shifts WHERE id = ?2 AND status = 'open')",
            params![payout.id, shift_id, amount_minor, reason, now],
        )?;
        if rows == 0 {
            tx.rollback()?;
            return Err(CoreError::Validation {
                field: "status",
                message: "cannot add payout to a closed shift".into(),
            });
        }
        // Post the paired journal in the SAME transaction as the payout row, so
        // a configured store can never persist cash leaving the drawer without
        // its expense/cash pair. An unconfigured store posts nothing.
        crate::ledger_store::post_payout_journal_if_configured_in_tx(&tx, &payout.id).map_err(
            |error| CoreError::Validation {
                field: "ledger",
                message: error.to_string(),
            },
        )?;
        tx.commit()?;

        Ok(payout)
    }

    /// List all cash payouts for a shift, ordered by created_at ASC.
    pub fn list_cash_payouts(&self, shift_id: &str) -> Result<Vec<CashPayout>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, shift_id, amount_minor, reason, created_at
             FROM cash_payouts WHERE shift_id = ?1
             ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![shift_id], |row| {
            Ok(CashPayout {
                id: row.get("id")?,
                shift_id: row.get("shift_id")?,
                amount_minor: row.get("amount_minor")?,
                reason: row.get("reason")?,
                created_at: row.get("created_at")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Get the total amount of all cash payouts for a shift (0 if none).
    pub fn get_total_payouts_for_shift(&self, shift_id: &str) -> Result<i64, CoreError> {
        let total: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(amount_minor), 0) FROM cash_payouts WHERE shift_id = ?1",
            params![shift_id],
            |row| row.get(0),
        )?;
        Ok(total)
    }
}

#[cfg(test)]
#[path = "cash_payouts_tests.rs"]
mod tests;
