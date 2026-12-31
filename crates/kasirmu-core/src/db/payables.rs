//! Accounts Payable (Hutang) repository — the persistence behind the
//! "received stock, not yet paid the supplier" ledger (Phase 4 of
//! `docs/plans/_done/done-payment-methods-plan.md`).
//!
//! Owns the `payables` and `payable_payments` tables. Every read/write is
//! tenant-scoped (`WHERE tenant_id = ?`). The repository enforces DATA
//! invariants (positive amounts, no over-payment, valid state transitions);
//! AUTHORIZATION (who may raise / settle / write off a payable) is the scoped
//! IPC command's gate, mirroring how the memo store separates persistence
//! from permission.
//!
//! Money is fixed-point [`Money`] (i64 minor units). A payment is a
//! two-row write (insert a `payable_payments` history row + accumulate
//! `payables.paid_minor`) and runs in one transaction, so a crash can never
//! record a payment that the payable does not reflect. Creation is atomic in
//! the same way: the amount/supplier checks and the INSERT share one
//! transaction, so a row exists only if every check passed (see
//! [`Store::create_payable`]).

use rusqlite::{OptionalExtension, params};

use super::row_currency;
use crate::error::CoreError;
use crate::payable::{
    NewPayable, Payable, PayableAgingBucket, PayableAgingReport, PayablePayment, PayableStatus,
    VendorAgingRow,
};
use crate::{Money, Store};

/// Current UTC time in the schema's canonical ISO-8601 millisecond form.
fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl Store<'_> {
    /// Create a payable (a debt owed to a supplier). The id, timestamps,
    /// `status = open`, and `paid = 0` are assigned here; the caller supplies
    /// the commercial facts via [`NewPayable`].
    ///
    /// The checks and the INSERT are ONE unit: the transaction is opened
    /// before the first check, so a payable row can only exist if every check
    /// passed, and a refused create leaves nothing behind (no row, no open
    /// transaction). Callers that already hold a transaction on this
    /// connection MUST use [`Self::create_payable_in_tx`] instead to avoid a
    /// nested `BEGIN` (same split as `update_user`/`update_user_in_tx`).
    pub fn create_payable(&self, input: &NewPayable) -> Result<Payable, CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let payable = Store::new(&tx).create_payable_in_tx(input)?;
        tx.commit()?;
        Ok(payable)
    }

    /// The body of [`Self::create_payable`], writing on `self.conn` WITHOUT
    /// opening a transaction — the caller must already hold one on this
    /// connection.
    pub fn create_payable_in_tx(&self, input: &NewPayable) -> Result<Payable, CoreError> {
        if input.tenant_id.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "tenant_id",
                message: "must not be empty".into(),
            });
        }
        if input.supplier_id.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "supplier_id",
                message: "must not be empty".into(),
            });
        }
        if input.amount.minor_units <= 0 {
            return Err(CoreError::Validation {
                field: "amount",
                message: "payable amount must be positive".into(),
            });
        }
        // MONEY-BOUNDS: ceiling twin of the sign guard above — a manual
        // payable above the ceiling poisons AP aging the same way an
        // over-ceiling sale does (see foundation::money::MAX_MINOR_UNITS).
        if !input.amount.within_ceiling() {
            return Err(CoreError::Validation {
                field: "amount",
                message: format!(
                    "payable amount {} exceeds the maximum of {} minor units",
                    input.amount.minor_units,
                    foundation::money::MAX_MINOR_UNITS
                ),
            });
        }
        let id = uuid::Uuid::now_v7().to_string();
        let now = now_iso();
        let currency = input.amount.currency.to_string();
        let source = {
            let s = input.source.trim();
            if s.is_empty() {
                "manual".to_string()
            } else {
                s.to_string()
            }
        };
        self.conn.execute(
            "INSERT INTO payables
                (id, tenant_id, supplier_id, po_id, source, reference,
                 amount_minor, paid_minor, currency, due_date, status, note,
                 created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, 'open', ?10, ?11, ?11)",
            params![
                id,
                input.tenant_id,
                input.supplier_id,
                input.po_id,
                source,
                input.reference,
                input.amount.minor_units,
                currency,
                input.due_date,
                input.note,
                now,
            ],
        )?;
        self.get_payable(&input.tenant_id, &id)?
            .ok_or_else(|| CoreError::Internal("payable vanished after insert".into()))
    }

    /// Fetch one payable scoped to its tenant.
    pub fn get_payable(
        &self,
        tenant_id: &str,
        payable_id: &str,
    ) -> Result<Option<Payable>, CoreError> {
        self.conn
            .query_row(
                "SELECT id, tenant_id, supplier_id, po_id, source, reference,
                        amount_minor, paid_minor, currency, due_date, status, note,
                        created_at, updated_at, settled_at, written_off_at
                 FROM payables WHERE tenant_id = ?1 AND id = ?2",
                params![tenant_id, payable_id],
                Self::row_to_payable,
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// List payables for a tenant, newest first. `status = Some(s)` filters to
    /// one lifecycle state; `None` returns all.
    pub fn list_payables(
        &self,
        tenant_id: &str,
        status: Option<PayableStatus>,
    ) -> Result<Vec<Payable>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tenant_id, supplier_id, po_id, source, reference,
                    amount_minor, paid_minor, currency, due_date, status, note,
                    created_at, updated_at, settled_at, written_off_at
             FROM payables
             WHERE tenant_id = ?1 AND (?2 IS NULL OR status = ?2)
             ORDER BY created_at DESC",
        )?;
        let status_str = status.map(|s| s.as_str());
        let rows = stmt.query_map(params![tenant_id, status_str], Self::row_to_payable)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Payables still owed (`open`/`partial`) whose due date is strictly
    /// before `today` (ISO `YYYY-MM-DD`). Open-ended payables (no due date)
    /// are never overdue. Oldest-due first (most overdue leading).
    pub fn list_overdue_payables(
        &self,
        tenant_id: &str,
        today: &str,
    ) -> Result<Vec<Payable>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tenant_id, supplier_id, po_id, source, reference,
                    amount_minor, paid_minor, currency, due_date, status, note,
                    created_at, updated_at, settled_at, written_off_at
             FROM payables
             WHERE tenant_id = ?1
               AND status IN ('open','partial')
               AND due_date IS NOT NULL
               AND due_date < ?2
             ORDER BY due_date ASC",
        )?;
        let rows = stmt.query_map(params![tenant_id, today], Self::row_to_payable)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Still-owed balance (sum of `amount - paid` over open/partial
    /// payables), **grouped by currency**, for a tenant.
    ///
    /// REP-06: amounts in different currencies are never added together — a
    /// tenant owing IDR 1,000 and USD 500 owes two balances, not 1,500 of
    /// something. A caller that wants one figure must pick a currency; the
    /// single-sum predecessor of this method (`outstanding_payable_total`)
    /// did the addition unconditionally and had no production caller.
    pub fn outstanding_payable_totals_by_currency(
        &self,
        tenant_id: &str,
    ) -> Result<std::collections::HashMap<String, i64>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT currency, COALESCE(SUM(amount_minor - paid_minor), 0)
             FROM payables
             WHERE tenant_id = ?1 AND status IN ('open','partial')
             GROUP BY currency",
        )?;
        let rows = stmt.query_map(params![tenant_id], |r| {
            let currency: String = r.get(0)?;
            let total: i64 = r.get(1)?;
            Ok((currency, total))
        })?;
        let mut totals = std::collections::HashMap::new();
        for row in rows {
            let (currency, total) = row?;
            totals.insert(currency, total);
        }
        Ok(totals)
    }

    /// Record a payment toward a payable, supporting partial settlement.
    ///
    /// Inserts a `payable_payments` history row and accumulates
    /// `payables.paid_minor`, recomputing status (`open → partial → paid`)
    /// and stamping `settled_at` on full settlement. Rejects non-positive
    /// amounts, currency mismatch, and over-payment beyond the outstanding
    /// balance. The UPDATE carries a `status IN ('open','partial')` race
    /// guard and its affected-row count is checked (the `revise_memo`
    /// lesson): if a concurrent settle/write-off moved the row out from under
    /// us, the transaction rolls back and the payment is not recorded.
    #[allow(clippy::too_many_arguments)]
    pub fn record_payable_payment(
        &self,
        tenant_id: &str,
        payable_id: &str,
        amount: Money,
        method: &str,
        recorded_by: Option<&str>,
        note: &str,
    ) -> Result<(Payable, PayablePayment), CoreError> {
        let payable =
            self.get_payable(tenant_id, payable_id)?
                .ok_or_else(|| CoreError::NotFound {
                    entity: "payable",
                    id: payable_id.into(),
                })?;
        if payable.status.is_terminal() {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "cannot pay a payable in state '{}'",
                    payable.status.as_str()
                ),
            });
        }
        if amount.minor_units <= 0 {
            return Err(CoreError::Validation {
                field: "amount",
                message: "payment must be positive".into(),
            });
        }
        // MONEY-BOUNDS (Wave 7): cap the payment itself, not only via the
        // payable amount — a legacy/synced payable above the ceiling
        // (create refuses those now) must not admit a single payment above
        // it, which would poison paid totals and AP aging.
        if !amount.within_ceiling() {
            return Err(CoreError::Validation {
                field: "amount",
                message: format!(
                    "payment amount {} exceeds the maximum of {} minor units",
                    amount.minor_units,
                    foundation::money::MAX_MINOR_UNITS
                ),
            });
        }
        if amount.currency != payable.amount.currency {
            return Err(CoreError::Validation {
                field: "currency",
                message: format!(
                    "payment currency {} does not match payable currency {}",
                    amount.currency, payable.amount.currency
                ),
            });
        }
        // COR-29, the same convention the purchase-order receive path already uses
        // (purchase_orders.rs:508): a bare `+` on money silently WRAPS, and the guard
        // below reads a wrapped NEGATIVE as "fits", so an over-sized payment would be
        // accepted. Today the schema stops it -- `CHECK (paid_minor >= 0)` and
        // `CHECK (paid_minor <= amount_minor)` (20260918_payables.sql:29,40) -- so the
        // write is refused by SQLite rather than persisted. That is a rescue, not a
        // validation: it fires at the SQL layer with a driver error instead of the
        // field-named one a caller can act on, and it disappears entirely if the
        // CHECK is ever relaxed. Refusing here is earlier, names the field, and holds
        // without the schema. `payable_overflow_is_stopped_by_the_schema_constraint_
        // not_by_the_guard` in payables_tests.rs pins both halves of that claim: with
        // this checked_add the arithmetic no longer wraps, and with the CHECK dropped
        // the test still fails.
        let new_paid = payable
            .paid
            .minor_units
            .checked_add(amount.minor_units)
            .ok_or_else(|| CoreError::Validation {
                field: "amount",
                message: "payment overflows the paid total".into(),
            })?;
        if new_paid > payable.amount.minor_units {
            return Err(CoreError::Validation {
                field: "amount",
                message: format!(
                    "payment of {paid} exceeds outstanding balance {balance}",
                    paid = amount.minor_units,
                    balance = payable.balance_minor()
                ),
            });
        }
        let paid_at = now_iso();
        let payment_id = uuid::Uuid::now_v7().to_string();
        let currency = amount.currency.to_string();

        let tx = self.conn.unchecked_transaction()?;
        // Relative and bounded, for the same reason as its receivable twin: the
        // read above is outside this transaction, so an ABSOLUTE total lets two
        // settlements both pass a bound they cannot both satisfy, leaving the
        // payable under-recorded while `payable_payments` holds both rows. The
        // refusal lives in the WHERE so it survives a stale snapshot, and
        // `status`/`settled_at` are derived in SQL because every SET expression
        // sees the OLD row - a Rust-side value would be the snapshot's answer.
        let changed = tx.execute(
            "UPDATE payables
             SET paid_minor = paid_minor + ?2,
                 status = CASE
                     WHEN paid_minor + ?2 >= amount_minor THEN 'paid'
                     WHEN paid_minor + ?2 > 0 THEN 'partial'
                     ELSE 'open'
                 END,
                 settled_at = CASE WHEN paid_minor + ?2 >= amount_minor THEN ?3 ELSE NULL END,
                 updated_at = ?3
             WHERE tenant_id = ?1
               AND id = ?4
               AND status IN ('open','partial')
               AND paid_minor + ?2 <= amount_minor",
            params![tenant_id, amount.minor_units, paid_at, payable_id],
        )?;
        if changed == 0 {
            // The row left open/partial between the read and this write; drop
            // the tx (rollback) rather than record an orphaned payment.
            return Err(CoreError::Validation {
                field: "status",
                message: "payable was settled or written off concurrently; payment not recorded"
                    .into(),
            });
        }
        tx.execute(
            "INSERT INTO payable_payments
                (id, tenant_id, payable_id, amount_minor, currency, method, paid_at, recorded_by, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                payment_id,
                tenant_id,
                payable_id,
                amount.minor_units,
                currency,
                method,
                paid_at,
                recorded_by,
                note,
            ],
        )?;
        // Post the settlement journal in the SAME transaction as the payment row,
        // so a configured store cannot record debt relief with no cash side. A
        // store without the control mapping posts nothing.
        crate::ledger_store::post_payable_payment_journal_if_configured_in_tx(&tx, &payment_id).map_err(|error| {
            CoreError::Validation {
                field: "ledger",
                message: error.to_string(),
            }
        })?;
        tx.commit()?;

        let updated = self
            .get_payable(tenant_id, payable_id)?
            .ok_or_else(|| CoreError::Internal("payable vanished after payment".into()))?;
        let payment = PayablePayment {
            id: payment_id,
            tenant_id: tenant_id.to_string(),
            payable_id: payable_id.to_string(),
            amount,
            method: method.to_string(),
            paid_at,
            recorded_by: recorded_by.map(str::to_string),
            note: note.to_string(),
        };
        Ok((updated, payment))
    }

    /// Write off a payable (forgive the remaining balance without payment).
    /// A money-destruction event: terminal, and the caller is expected to
    /// audit-log it. The paid portion is left recorded; only the status and
    /// `written_off_at` change. Race-guarded like [`Store::record_payable_payment`].
    pub fn write_off_payable(
        &self,
        tenant_id: &str,
        payable_id: &str,
    ) -> Result<Payable, CoreError> {
        self.write_off_payable_audited(tenant_id, payable_id, "system", "")
    }

    /// Write off a payable and record the money-destruction in `audit_log`,
    /// **in the same transaction** as the status change.
    ///
    /// The refund and stock write-off paths already log their destruction; this
    /// one did not, while its own doc comment promised an audited action and
    /// the bridge wrapper's comment still says "terminal and audited". A
    /// forgiven balance changes profit, and without a row nobody can answer
    /// who forgave it, when, or how much — while the *payments* on the same
    /// payable were always recorded in `payable_payments`. The forgiveness
    /// amount is captured at write time (`balance_minor()` of the pre-write
    /// row) because the row it describes never stores it.
    pub fn write_off_payable_audited(
        &self,
        tenant_id: &str,
        payable_id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<Payable, CoreError> {
        let payable =
            self.get_payable(tenant_id, payable_id)?
                .ok_or_else(|| CoreError::NotFound {
                    entity: "payable",
                    id: payable_id.into(),
                })?;
        if !PayableStatus::can_transition(payable.status, PayableStatus::WrittenOff) {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "cannot write off a payable in state '{}'",
                    payable.status.as_str()
                ),
            });
        }
        let now = now_iso();
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE payables
             SET status = 'written_off', written_off_at = ?2, updated_at = ?2
             WHERE tenant_id = ?1 AND id = ?3 AND status IN ('open','partial')",
            params![tenant_id, now, payable_id],
        )?;
        if changed == 0 {
            return Err(CoreError::Validation {
                field: "status",
                message: "payable was settled or written off concurrently; write-off not applied"
                    .into(),
            });
        }
        let audit = crate::AuditEntry::new(
            actor,
            "payable.write_off",
            Some("payable"),
            Some(payable_id),
            Some(
                serde_json::json!({
                    "forgiven_minor": payable.balance_minor(),
                    "amount_minor": payable.amount.minor_units,
                    "paid_minor": payable.paid.minor_units,
                    "currency": payable.amount.currency.to_string(),
                    "supplier_id": payable.supplier_id,
                    "reason": reason,
                })
                .to_string(),
            ),
            "success",
        );
        Self::log_audit_in_tx(&tx, &audit)?;
        tx.commit()?;
        self.get_payable(tenant_id, payable_id)?
            .ok_or_else(|| CoreError::Internal("payable vanished after write-off".into()))
    }

    /// The payment history for a payable, oldest first.
    pub fn list_payable_payments(
        &self,
        tenant_id: &str,
        payable_id: &str,
    ) -> Result<Vec<PayablePayment>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tenant_id, payable_id, amount_minor, currency, method,
                    paid_at, recorded_by, note
             FROM payable_payments
             WHERE tenant_id = ?1 AND payable_id = ?2
             ORDER BY paid_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![tenant_id, payable_id], Self::row_to_payable_payment)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Map a `payables` row (all 16 columns, in the SELECT order used above).
    fn row_to_payable(row: &rusqlite::Row<'_>) -> Result<Payable, rusqlite::Error> {
        let currency = row_currency(row)?;
        Ok(Payable {
            id: row.get("id")?,
            tenant_id: row.get("tenant_id")?,
            supplier_id: row.get("supplier_id")?,
            po_id: row.get("po_id")?,
            source: row.get("source")?,
            reference: row.get("reference")?,
            amount: Money {
                minor_units: row.get("amount_minor")?,
                currency,
            },
            paid: Money {
                minor_units: row.get("paid_minor")?,
                currency,
            },
            due_date: row.get("due_date")?,
            status: PayableStatus::from_db(&row.get::<_, String>("status")?),
            note: row.get("note")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            settled_at: row.get("settled_at")?,
            written_off_at: row.get("written_off_at")?,
        })
    }

    /// Map a `payable_payments` row.
    fn row_to_payable_payment(row: &rusqlite::Row<'_>) -> Result<PayablePayment, rusqlite::Error> {
        let currency = row_currency(row)?;
        Ok(PayablePayment {
            id: row.get("id")?,
            tenant_id: row.get("tenant_id")?,
            payable_id: row.get("payable_id")?,
            amount: Money {
                minor_units: row.get("amount_minor")?,
                currency,
            },
            method: row.get("method")?,
            paid_at: row.get("paid_at")?,
            recorded_by: row.get("recorded_by")?,
            note: row.get("note")?,
        })
    }

    /// Calculate accounts payable aging report as of `as_of_date` (defaults to current UTC date `YYYY-MM-DD`).
    /// Buckets vendor bills by days elapsed since creation (0-30, 31-60, 61-90, 90+ days)
    /// across all open/partial payables, aggregated per supplier.
    pub fn get_ap_aging_report(
        &self,
        tenant_id: &str,
        as_of_date: Option<&str>,
    ) -> Result<PayableAgingReport, CoreError> {
        let date_str = match as_of_date {
            Some(d) if !d.trim().is_empty() => d.trim().to_string(),
            _ => chrono::Utc::now().format("%Y-%m-%d").to_string(),
        };
        // AP-AGING-ACCEPTS-A-NON-DATE-01: the receivable report's twin — a malformed
        // date makes every `julianday()` NULL, so every bucket sums to zero while the
        // total still names the balance. Refuse the input.
        if chrono::NaiveDate::parse_from_str(&date_str, "%Y-%m-%d").is_err() {
            return Err(CoreError::Validation {
                field: "as_of_date",
                message: format!("as_of_date must be YYYY-MM-DD, got {date_str:?}"),
            });
        }

        let mut stmt = self.conn.prepare(
            "SELECT
                COALESCE(s.id, p.supplier_id),
                COALESCE(s.name, 'Unknown Supplier'),
                COALESCE(SUM(CASE WHEN CAST(julianday(?2) - julianday(DATE(p.created_at)) AS INTEGER) <= 30 THEN p.amount_minor - p.paid_minor ELSE 0 END), 0) AS current_minor,
                COALESCE(SUM(CASE WHEN CAST(julianday(?2) - julianday(DATE(p.created_at)) AS INTEGER) > 30 AND CAST(julianday(?2) - julianday(DATE(p.created_at)) AS INTEGER) <= 60 THEN p.amount_minor - p.paid_minor ELSE 0 END), 0) AS days_31_60_minor,
                COALESCE(SUM(CASE WHEN CAST(julianday(?2) - julianday(DATE(p.created_at)) AS INTEGER) > 60 AND CAST(julianday(?2) - julianday(DATE(p.created_at)) AS INTEGER) <= 90 THEN p.amount_minor - p.paid_minor ELSE 0 END), 0) AS days_61_90_minor,
                COALESCE(SUM(CASE WHEN CAST(julianday(?2) - julianday(DATE(p.created_at)) AS INTEGER) > 90 THEN p.amount_minor - p.paid_minor ELSE 0 END), 0) AS days_over_90_minor,
                COALESCE(SUM(p.amount_minor - p.paid_minor), 0) AS total_minor,
                COUNT(p.id) AS open_count,
                p.currency AS currency
             FROM payables p
             LEFT JOIN suppliers s ON p.supplier_id = s.id
             WHERE p.tenant_id = ?1 AND p.status IN ('open', 'partial')
             GROUP BY COALESCE(s.id, p.supplier_id), s.name, p.currency
             ORDER BY total_minor DESC",
        )?;

        let rows = stmt.query_map(params![tenant_id, date_str], |row| {
            Ok(VendorAgingRow {
                vendor_id: row.get(0)?,
                vendor_name: row.get(1)?,
                currency: row.get(8)?,
                current_minor: row.get(2)?,
                days_31_60_minor: row.get(3)?,
                days_61_90_minor: row.get(4)?,
                days_over_90_minor: row.get(5)?,
                total_minor: row.get(6)?,
                open_count: row.get(7)?,
            })
        })?;

        let mut vendors = Vec::new();
        let mut summary: std::collections::BTreeMap<String, PayableAgingBucket> =
            std::collections::BTreeMap::new();

        for row in rows {
            let v = row?;
            let bucket = summary
                .entry(v.currency.clone())
                .or_insert_with(|| PayableAgingBucket {
                    currency: v.currency.clone(),
                    current_minor: 0,
                    days_31_60_minor: 0,
                    days_61_90_minor: 0,
                    days_over_90_minor: 0,
                    total_outstanding_minor: 0,
                });
            // MONEY-BOUNDS: checked folds, AR twin — refuse on overflow
            // rather than wrap outstanding payables negative.
            let add = |acc: i64, x: i64| -> Result<i64, CoreError> {
                acc.checked_add(x).ok_or_else(|| CoreError::Validation {
                    field: "amount_minor",
                    message: "payable aging total overflow".into(),
                })
            };
            bucket.current_minor = add(bucket.current_minor, v.current_minor)?;
            bucket.days_31_60_minor = add(bucket.days_31_60_minor, v.days_31_60_minor)?;
            bucket.days_61_90_minor = add(bucket.days_61_90_minor, v.days_61_90_minor)?;
            bucket.days_over_90_minor = add(bucket.days_over_90_minor, v.days_over_90_minor)?;
            bucket.total_outstanding_minor = add(bucket.total_outstanding_minor, v.total_minor)?;
            vendors.push(v);
        }

        Ok(PayableAgingReport {
            as_of_date: date_str,
            summary: summary.into_values().collect(),
            vendors,
        })
    }
}

#[cfg(test)]
#[path = "payables_tests.rs"]
mod tests;
