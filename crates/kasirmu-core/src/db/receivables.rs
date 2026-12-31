//! Accounts Receivable (Piutang / Jual Tempo / Kasbon) repository — the persistence
//! behind customer debts and deferred payments (Phase 3 of `docs/plans/_done/done-payment-methods-plan.md`).
//!
//! Owns the `receivables` and `receivable_payments` tables. Every read/write is
//! tenant-scoped (`WHERE tenant_id = ?`). The repository enforces DATA
//! invariants (positive amounts, no over-payment, valid state transitions);
//! AUTHORIZATION (who may raise / collect / write off a receivable) is the scoped
//! IPC command's gate, mirroring how the payables store separates persistence
//! from permission.
//!
//! A receivable's CURRENCY is derived from authoritative state, never from the
//! request: the referenced sale's currency when one is cited, else the store's
//! configured currency ([`Store::receivable_currency`]). A caller-supplied code
//! is only a cross-check and a mismatch is refused on field `currency`.
//!
//! Money is fixed-point [`Money`] (i64 minor units). A payment is a
//! two-row write (insert a `receivable_payments` history row + accumulate
//! `receivables.paid_minor`) and runs in one transaction, so a crash can never
//! record a payment that the receivable does not reflect. Creation is atomic in
//! the same way: the amount/customer checks and the INSERT share one
//! transaction, so a row exists only if every check passed (see
//! [`Store::create_receivable`]).

use rusqlite::{OptionalExtension, params};

use super::row_currency;
use crate::error::CoreError;
use crate::receivable::{
    CustomerAgingRow, NewReceivable, Receivable, ReceivableAgingBucket, ReceivableAgingReport,
    ReceivablePayment, ReceivableStatus,
};
use crate::{Currency, Money, Store};

/// Current UTC time in the schema's canonical ISO-8601 millisecond form.
fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Move a receivable's paid total by `delta` minor units inside the caller's
/// transaction, refusing the write when it would leave the receivable
/// over-collected.
///
/// Returns rows changed: `0` means refused - the receivable is no longer
/// `open`/`partial`, or `paid_minor + delta` would exceed `amount_minor`. The
/// refusal lives in the WHERE clause on purpose, so it holds against a snapshot
/// a concurrent collector invalidated between the caller's read and this
/// statement (see `record_payment`).
///
/// `status` and `settled_at` are derived in SQL, not passed in: inside one
/// UPDATE's SET list every expression sees the OLD row, so `paid_minor + delta`
/// is the same authoritative post-payment total the balance predicate is judged
/// on, while a Rust-side value would be the stale snapshot's answer.
fn apply_paid_delta_in_tx(
    tx: &rusqlite::Transaction<'_>,
    tenant_id: &str,
    receivable_id: &str,
    delta: i64,
    paid_at: &str,
) -> Result<usize, CoreError> {
    let changed = tx.execute(
        "UPDATE receivables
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
        params![tenant_id, delta, paid_at, receivable_id],
    )?;
    Ok(changed)
}

impl Store<'_> {
    /// The currency a receivable for this store must be denominated in, derived
    /// from authoritative state — never from the caller.
    ///
    /// M9 / RECEIVABLE-CURRENCY-FROM-CALLER-01. Order of authority:
    ///
    /// 1. **The referenced sale's currency.** A sale-linked debt is the sale's
    ///    own amount, so the two are compared downstream (settlement, credit
    ///    ceiling, AR aging) and must share one denomination. The sale row is
    ///    already committed when the debt is raised, so it — not the request —
    ///    says what the money was.
    /// 2. **The store's configured currency** (`currency.default`) otherwise.
    ///
    /// There is no per-tenant "enabled currencies" set in this schema: the
    /// `currencies` table is the ISO-4217 catalog provisioned at install (39
    /// codes, not a tenant choice, and provisioning writes the configured code
    /// without inserting a catalog row for it). Gating on catalog membership
    /// would therefore refuse the store's OWN configured currency on any
    /// install whose catalog was not seeded with it — a lockout, not a check.
    /// The set the tenant actually trades is `currency.default` plus whatever
    /// currency a referenced sale carries; both are validated here.
    ///
    /// # Errors
    ///
    /// - [`CoreError::NotFound`] when `sale_id` names no sale row: a debt that
    ///   claims to belong to a sale must cite one that exists.
    /// - [`CoreError::Validation`] on field `currency` when no default is
    ///   configured, or when the configured value is not an ISO-4217 code. A
    ///   debt cannot be denominated without a currency, and must not inherit the
    ///   caller's guess instead.
    pub fn receivable_currency(&self, sale_id: Option<&str>) -> Result<Currency, CoreError> {
        if let Some(sale_id) = sale_id.map(str::trim).filter(|s| !s.is_empty()) {
            let stored: Option<String> = self
                .conn
                .query_row(
                    "SELECT currency FROM sales WHERE id = ?1",
                    params![sale_id],
                    |row| row.get(0),
                )
                .optional()?;
            let stored = stored.ok_or_else(|| CoreError::NotFound {
                entity: "sale",
                id: sale_id.to_string(),
            })?;
            return stored.trim().parse::<Currency>().map_err(|_| {
                CoreError::Internal(format!(
                    "sale {sale_id} carries a currency that is not an ISO-4217 code: {stored:?}"
                ))
            });
        }
        let configured = crate::Settings::get_default_currency(self.conn)?;
        let Some(code) = configured
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
        else {
            return Err(CoreError::Validation {
                field: "currency",
                message: "this store has no configured currency (currency.default); a receivable cannot be denominated without one".into(),
            });
        };
        code.parse::<Currency>().map_err(|_| CoreError::Validation {
            field: "currency",
            message: format!(
                "the store's configured currency {code:?} is not an ISO-4217 code (currency.default)"
            ),
        })
    }

    /// Create a receivable (money a customer owes the store). The id, timestamps,
    /// `status = open`, `paid = 0`, and **the currency** are assigned here; the
    /// caller supplies the commercial facts via [`NewReceivable`].
    ///
    /// `NewReceivable::amount.currency` is only a CROSS-CHECK: the row is
    /// denominated in [`Self::receivable_currency`]'s answer (the sale's
    /// currency, else the store's configured one) and a mismatch is refused on
    /// field `currency` rather than silently overridden.
    ///
    /// The checks and the INSERT are ONE unit: the transaction is opened
    /// before the first check, so a receivable row can only exist if every check
    /// passed, and a refused create leaves nothing behind (no row, no open
    /// transaction). Callers that already hold a transaction on this
    /// connection MUST use [`Self::create_receivable_in_tx`] instead to avoid a
    /// nested `BEGIN`.
    pub fn create_receivable(&self, input: &NewReceivable) -> Result<Receivable, CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let receivable = Store::new(&tx).create_receivable_in_tx(input)?;
        tx.commit()?;
        Ok(receivable)
    }

    /// The body of [`Self::create_receivable`], writing on `self.conn` WITHOUT
    /// opening a transaction — the caller must already hold one on this
    /// connection.
    pub fn create_receivable_in_tx(&self, input: &NewReceivable) -> Result<Receivable, CoreError> {
        if input.tenant_id.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "tenant_id",
                message: "must not be empty".into(),
            });
        }
        if input.customer_id.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "customer_id",
                message: "must not be empty".into(),
            });
        }
        if input.amount.minor_units <= 0 {
            return Err(CoreError::Validation {
                field: "amount",
                message: "receivable amount must be positive".into(),
            });
        }
        // MONEY-BOUNDS: ceiling twin of the sign guard above — a manual
        // receivable above the ceiling poisons AR aging the same way an
        // over-ceiling sale does (see foundation::money::MAX_MINOR_UNITS).
        if !input.amount.within_ceiling() {
            return Err(CoreError::Validation {
                field: "amount",
                message: format!(
                    "receivable amount {} exceeds the maximum of {} minor units",
                    input.amount.minor_units,
                    foundation::money::MAX_MINOR_UNITS
                ),
            });
        }
        // ONE DEBT PER SALE. A sale raises its receivable inside the settlement
        // transaction (sales_checkout.rs), and the POS still calls
        // `create_receivable_scoped` afterwards for compatibility. Without this
        // probe the second call inserted a SECOND row for the same sale, so the
        // customer owed the sale twice in the Kasbon screen while the sale's
        // payment row was settled once. Returns the existing debt unchanged.
        if let Some(sale_id) = input.sale_id.as_deref()
            && let Some(existing) = self.receivable_for_sale(&input.tenant_id, sale_id)?
        {
            return Ok(existing);
        }
        // An erased customer cannot take on new debt: the tombstone is
        // kept for the ledger, and a receivable against it (raised
        // directly or by a credit checkout settlement) is uncollectable
        // by construction. Existing debts above stay returnable.
        super::loyalty::require_unerased(self.conn, &input.customer_id, "owe a receivable")?;
        // M9 / RECEIVABLE-CURRENCY-FROM-CALLER-01: the denomination is DERIVED
        // (sale row -> store default), never taken from the request. Before this,
        // the INSERT stored `input.amount.currency` verbatim, so a caller could
        // raise a debt in a currency the store does not trade — or in a different
        // one from the sale it cites — and the credit ceiling, settlement and AR
        // aging then compared (and sometimes summed) amounts that are not
        // commensurable. The caller's value is a cross-check: a mismatch is a
        // typed refusal naming the field, not a silent override.
        let currency = self.receivable_currency(input.sale_id.as_deref())?;
        if input.amount.currency != currency {
            return Err(CoreError::Validation {
                field: "currency",
                message: format!(
                    "receivable currency {} does not match the {} ({}); the receivable's currency is derived, not supplied by the caller",
                    input.amount.currency,
                    if input.sale_id.is_some() {
                        "sale's currency"
                    } else {
                        "store's configured currency"
                    },
                    currency,
                ),
            });
        }
        let id = uuid::Uuid::now_v7().to_string();
        let now = now_iso();
        let currency = currency.to_string();
        let source = {
            let s = input.source.trim();
            if s.is_empty() {
                "pos".to_string()
            } else {
                s.to_string()
            }
        };
        self.conn.execute(
            "INSERT INTO receivables
                (id, tenant_id, customer_id, sale_id, source, reference,
                 amount_minor, paid_minor, currency, due_date, status, note,
                 created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, 'open', ?10, ?11, ?11)",
            params![
                id,
                input.tenant_id,
                input.customer_id,
                input.sale_id,
                source,
                input.reference,
                input.amount.minor_units,
                currency,
                input.due_date,
                input.note,
                now,
            ],
        )?;
        self.get_receivable(&input.tenant_id, &id)?
            .ok_or_else(|| CoreError::Internal("receivable vanished after insert".into()))
    }

    /// The single receivable raised by a sale, if any.
    ///
    /// A sale owns at most one debt: the settlement transaction writes it
    /// (sales_checkout.rs) and [`Self::create_receivable_in_tx`] returns this row
    /// instead of inserting a duplicate when a caller asks again for the same sale.
    pub fn receivable_for_sale(
        &self,
        tenant_id: &str,
        sale_id: &str,
    ) -> Result<Option<Receivable>, CoreError> {
        self.conn
            .query_row(
                "SELECT id, tenant_id, customer_id, sale_id, source, reference,
                        amount_minor, paid_minor, currency, due_date, status, note,
                        created_at, updated_at, settled_at, written_off_at
                 FROM receivables WHERE tenant_id = ?1 AND sale_id = ?2
                 ORDER BY created_at ASC LIMIT 1",
                params![tenant_id, sale_id],
                Self::row_to_receivable,
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// Fetch one receivable scoped to its tenant.
    pub fn get_receivable(
        &self,
        tenant_id: &str,
        receivable_id: &str,
    ) -> Result<Option<Receivable>, CoreError> {
        self.conn
            .query_row(
                "SELECT id, tenant_id, customer_id, sale_id, source, reference,
                        amount_minor, paid_minor, currency, due_date, status, note,
                        created_at, updated_at, settled_at, written_off_at
                 FROM receivables WHERE tenant_id = ?1 AND id = ?2",
                params![tenant_id, receivable_id],
                Self::row_to_receivable,
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// List receivables for a tenant, newest first. `status = Some(s)` filters to
    /// one lifecycle state; `None` returns all.
    pub fn list_receivables(
        &self,
        tenant_id: &str,
        status: Option<ReceivableStatus>,
    ) -> Result<Vec<Receivable>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tenant_id, customer_id, sale_id, source, reference,
                    amount_minor, paid_minor, currency, due_date, status, note,
                    created_at, updated_at, settled_at, written_off_at
             FROM receivables
             WHERE tenant_id = ?1 AND (?2 IS NULL OR status = ?2)
             ORDER BY created_at DESC",
        )?;
        let status_str = status.map(|s| s.as_str());
        let rows = stmt.query_map(params![tenant_id, status_str], Self::row_to_receivable)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// List receivables for a specific customer, newest first.
    pub fn list_receivables_by_customer(
        &self,
        tenant_id: &str,
        customer_id: &str,
        status: Option<ReceivableStatus>,
    ) -> Result<Vec<Receivable>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tenant_id, customer_id, sale_id, source, reference,
                    amount_minor, paid_minor, currency, due_date, status, note,
                    created_at, updated_at, settled_at, written_off_at
             FROM receivables
             WHERE tenant_id = ?1 AND customer_id = ?2 AND (?3 IS NULL OR status = ?3)
             ORDER BY created_at DESC",
        )?;
        let status_str = status.map(|s| s.as_str());
        let rows = stmt.query_map(
            params![tenant_id, customer_id, status_str],
            Self::row_to_receivable,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Receivables still owed (`open`/`partial`) whose due date is strictly
    /// before `today` (ISO `YYYY-MM-DD`). Open-ended receivables (no due date)
    /// are never overdue. Oldest-due first (most overdue leading).
    pub fn list_overdue_receivables(
        &self,
        tenant_id: &str,
        today: &str,
    ) -> Result<Vec<Receivable>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tenant_id, customer_id, sale_id, source, reference,
                    amount_minor, paid_minor, currency, due_date, status, note,
                    created_at, updated_at, settled_at, written_off_at
             FROM receivables
             WHERE tenant_id = ?1
               AND status IN ('open','partial')
               AND due_date IS NOT NULL
               AND due_date < ?2
             ORDER BY due_date ASC",
        )?;
        let rows = stmt.query_map(params![tenant_id, today], Self::row_to_receivable)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// One balance per currency, keyed by the currency code.
    ///
    /// RECEIVABLES-SUMMARY-HARDCODES-IDR-01: the single-total form this replaced was
    /// a SUM with no currency predicate, so a customer holding a USD receivable and an
    /// IDR one was reported as one number "in IDR" — minor units of different
    /// currencies added together. It also had no production caller and was removed, so
    /// the trap cannot be reintroduced by reaching for it. Money is never summable
    /// across currencies; callers pick the bucket they can label honestly.
    pub fn customer_outstanding_totals_by_currency(
        &self,
        tenant_id: &str,
        customer_id: &str,
    ) -> Result<std::collections::BTreeMap<String, i64>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT currency, COALESCE(SUM(amount_minor - paid_minor), 0)
             FROM receivables
             WHERE tenant_id = ?1 AND customer_id = ?2 AND status IN ('open','partial')
             GROUP BY currency",
        )?;
        let rows = stmt.query_map(params![tenant_id, customer_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        let mut totals = std::collections::BTreeMap::new();
        for row in rows {
            let (currency, total) = row?;
            totals.insert(currency, total);
        }
        Ok(totals)
    }

    /// Record a payment collected toward a receivable, supporting partial settlement.
    ///
    /// Inserts a `receivable_payments` history row and accumulates
    /// `receivables.paid_minor`, recomputing status (`open → partial → paid`)
    /// and stamping `settled_at` on full settlement. Rejects non-positive
    /// amounts, currency mismatch, and over-payment beyond the outstanding
    /// balance. The UPDATE carries a `status IN ('open','partial')` race
    /// guard and its affected-row count is checked: if a concurrent settle/write-off
    /// moved the row out from under us, the transaction rolls back and the payment is not recorded.
    #[allow(clippy::too_many_arguments)]
    pub fn record_receivable_payment(
        &self,
        tenant_id: &str,
        receivable_id: &str,
        amount: Money,
        method: &str,
        recorded_by: Option<&str>,
        note: &str,
    ) -> Result<(Receivable, ReceivablePayment), CoreError> {
        let receivable = self
            .get_receivable(tenant_id, receivable_id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "receivable",
                id: receivable_id.into(),
            })?;
        if receivable.status.is_terminal() {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "cannot collect payment for a receivable in state '{}'",
                    receivable.status.as_str()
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
        // receivable amount — a legacy/synced receivable above the ceiling
        // (create refuses those now) must not admit a single payment above
        // it, which would poison paid totals and shift receivable-cash.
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
        if amount.currency != receivable.amount.currency {
            return Err(CoreError::Validation {
                field: "currency",
                message: format!(
                    "payment currency {} does not match receivable currency {}",
                    amount.currency, receivable.amount.currency
                ),
            });
        }
        let new_paid = receivable
            .paid
            .minor_units
            .checked_add(amount.minor_units)
            .ok_or_else(|| CoreError::Validation {
                field: "amount",
                message: "payment overflows the paid total".into(),
            })?;
        if new_paid > receivable.amount.minor_units {
            return Err(CoreError::Validation {
                field: "amount",
                message: format!(
                    "payment of {paid} exceeds outstanding balance {balance}",
                    paid = amount.minor_units,
                    balance = receivable.balance_minor()
                ),
            });
        }
        let paid_at = now_iso();
        let payment_id = uuid::Uuid::now_v7().to_string();
        let currency = amount.currency.to_string();

        let tx = self.conn.unchecked_transaction()?;
        let changed =
            apply_paid_delta_in_tx(&tx, tenant_id, receivable_id, amount.minor_units, &paid_at)?;
        if changed == 0 {
            return Err(CoreError::Validation {
                field: "status",
                message: "receivable was settled, written off, or fully paid concurrently; payment not recorded".into(),
            });
        }
        tx.execute(
            "INSERT INTO receivable_payments
                (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at, recorded_by, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                payment_id,
                tenant_id,
                receivable_id,
                amount.minor_units,
                currency,
                method,
                paid_at,
                recorded_by,
                note,
            ],
        )?;
        // RECEIVABLE-PAID-BUT-CREDIT-STILL-CONSUMED-01: checkout's credit-limit
        // check reads `payments.settled_at` (sales_checkout.rs:395-408) and nothing
        // here stamped it, so a customer who settled a kasbon in full stayed at
        // their ceiling forever. Settle the sale's credit rows in this transaction.
        if new_paid == receivable.amount.minor_units
            && let Some(sale_id) = receivable.sale_id.as_deref()
        {
            tx.execute(
                "UPDATE payments SET settled_at = ?1, settled_by = ?2
                 WHERE sale_id = ?3 AND method = 'credit' AND settled_at IS NULL",
                params![&paid_at, recorded_by, sale_id],
            )?;
        }
        // Post the settlement journal in the SAME transaction as the payment row,
        // so a configured store cannot record debt relief with no cash side. A
        // store without the control mapping posts nothing.
        crate::ledger_store::post_receivable_payment_journal_if_configured_in_tx(&tx, &payment_id).map_err(|error| {
            CoreError::Validation {
                field: "ledger",
                message: error.to_string(),
            }
        })?;
        tx.commit()?;

        let updated = self
            .get_receivable(tenant_id, receivable_id)?
            .ok_or_else(|| CoreError::Internal("receivable vanished after payment".into()))?;
        let payment = ReceivablePayment {
            id: payment_id,
            tenant_id: tenant_id.to_string(),
            receivable_id: receivable_id.to_string(),
            amount,
            method: method.to_string(),
            paid_at,
            recorded_by: recorded_by.map(str::to_string),
            note: note.to_string(),
        };
        Ok((updated, payment))
    }

    /// Write off a receivable (forgive the remaining balance without payment).
    /// A money-destruction event: terminal, and the caller is expected to
    /// audit-log it. The paid portion is left recorded; only the status and
    /// `written_off_at` change.
    pub fn write_off_receivable(
        &self,
        tenant_id: &str,
        receivable_id: &str,
    ) -> Result<Receivable, CoreError> {
        self.write_off_receivable_audited(tenant_id, receivable_id, "system", "")
    }

    /// Write off a receivable and record the money-destruction in `audit_log`,
    /// **in the same transaction** as the status change.
    ///
    /// The exact twin of `Store::write_off_payable_audited`: the bridge wrapper
    /// documents this as "terminal and audited", the core method wrote no audit
    /// row, and the payments against the same receivable were always recorded.
    /// The forgiven amount is captured at write time because the row never
    /// stores it.
    pub fn write_off_receivable_audited(
        &self,
        tenant_id: &str,
        receivable_id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<Receivable, CoreError> {
        let receivable = self
            .get_receivable(tenant_id, receivable_id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "receivable",
                id: receivable_id.into(),
            })?;
        if !ReceivableStatus::can_transition(receivable.status, ReceivableStatus::WrittenOff) {
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "cannot write off a receivable in state '{}'",
                    receivable.status.as_str()
                ),
            });
        }
        let now = now_iso();
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE receivables
             SET status = 'written_off', written_off_at = ?2, updated_at = ?2
             WHERE tenant_id = ?1 AND id = ?3 AND status IN ('open','partial')",
            params![tenant_id, now, receivable_id],
        )?;
        if changed == 0 {
            return Err(CoreError::Validation {
                field: "status",
                message:
                    "receivable was settled or written off concurrently; write-off not applied"
                        .into(),
            });
        }
        let audit = crate::AuditEntry::new(
            actor,
            "receivable.write_off",
            Some("receivable"),
            Some(receivable_id),
            Some(
                serde_json::json!({
                    "forgiven_minor": receivable.balance_minor(),
                    "amount_minor": receivable.amount.minor_units,
                    "paid_minor": receivable.paid.minor_units,
                    "currency": receivable.amount.currency.to_string(),
                    "customer_id": receivable.customer_id,
                    "sale_id": receivable.sale_id,
                    "reason": reason,
                })
                .to_string(),
            ),
            "success",
        );
        Self::log_audit_in_tx(&tx, &audit)?;
        tx.commit()?;
        self.get_receivable(tenant_id, receivable_id)?
            .ok_or_else(|| CoreError::Internal("receivable vanished after write-off".into()))
    }

    /// The payment history for a receivable, oldest first.
    pub fn list_receivable_payments(
        &self,
        tenant_id: &str,
        receivable_id: &str,
    ) -> Result<Vec<ReceivablePayment>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tenant_id, receivable_id, amount_minor, currency, method,
                    paid_at, recorded_by, note
             FROM receivable_payments
             WHERE tenant_id = ?1 AND receivable_id = ?2
             ORDER BY paid_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(
            params![tenant_id, receivable_id],
            Self::row_to_receivable_payment,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Map a `receivables` row.
    fn row_to_receivable(row: &rusqlite::Row<'_>) -> Result<Receivable, rusqlite::Error> {
        let currency = row_currency(row)?;
        Ok(Receivable {
            id: row.get("id")?,
            tenant_id: row.get("tenant_id")?,
            customer_id: row.get("customer_id")?,
            sale_id: row.get("sale_id")?,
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
            status: ReceivableStatus::from_db(&row.get::<_, String>("status")?),
            note: row.get("note")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            settled_at: row.get("settled_at")?,
            written_off_at: row.get("written_off_at")?,
        })
    }

    /// Map a `receivable_payments` row.
    fn row_to_receivable_payment(
        row: &rusqlite::Row<'_>,
    ) -> Result<ReceivablePayment, rusqlite::Error> {
        let currency = row_currency(row)?;
        Ok(ReceivablePayment {
            id: row.get("id")?,
            tenant_id: row.get("tenant_id")?,
            receivable_id: row.get("receivable_id")?,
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

    /// Calculate accounts receivable aging report as of `as_of_date` (defaults to current UTC date `YYYY-MM-DD`).
    /// Buckets receivables by days elapsed since creation (0-30, 31-60, 61-90, 90+ days)
    /// across all open/partial receivables, aggregated per customer.
    pub fn get_ar_aging_report(
        &self,
        tenant_id: &str,
        as_of_date: Option<&str>,
    ) -> Result<ReceivableAgingReport, CoreError> {
        let date_str = match as_of_date {
            Some(d) if !d.trim().is_empty() => d.trim().to_string(),
            _ => chrono::Utc::now().format("%Y-%m-%d").to_string(),
        };
        // AR-AGING-ACCEPTS-A-NON-DATE-01: `julianday('2026-13-45')` is NULL, and
        // every CASE in the query then fell through to 0 — so a malformed as-of date
        // reported a book with nothing in any bucket while `total_minor` still named
        // the real balance. Refuse the input instead of publishing zeros.
        if chrono::NaiveDate::parse_from_str(&date_str, "%Y-%m-%d").is_err() {
            return Err(CoreError::Validation {
                field: "as_of_date",
                message: format!("as_of_date must be YYYY-MM-DD, got {date_str:?}"),
            });
        }

        let mut stmt = self.conn.prepare(
            "SELECT
                COALESCE(c.id, r.customer_id),
                COALESCE(c.name, 'Unknown Customer'),
                c.phone,
                COALESCE(SUM(CASE WHEN CAST(julianday(?2) - julianday(DATE(r.created_at)) AS INTEGER) <= 30 THEN r.amount_minor - r.paid_minor ELSE 0 END), 0) AS current_minor,
                COALESCE(SUM(CASE WHEN CAST(julianday(?2) - julianday(DATE(r.created_at)) AS INTEGER) > 30 AND CAST(julianday(?2) - julianday(DATE(r.created_at)) AS INTEGER) <= 60 THEN r.amount_minor - r.paid_minor ELSE 0 END), 0) AS days_31_60_minor,
                COALESCE(SUM(CASE WHEN CAST(julianday(?2) - julianday(DATE(r.created_at)) AS INTEGER) > 60 AND CAST(julianday(?2) - julianday(DATE(r.created_at)) AS INTEGER) <= 90 THEN r.amount_minor - r.paid_minor ELSE 0 END), 0) AS days_61_90_minor,
                COALESCE(SUM(CASE WHEN CAST(julianday(?2) - julianday(DATE(r.created_at)) AS INTEGER) > 90 THEN r.amount_minor - r.paid_minor ELSE 0 END), 0) AS days_over_90_minor,
                COALESCE(SUM(r.amount_minor - r.paid_minor), 0) AS total_minor,
                COUNT(r.id) AS open_count,
                r.currency AS currency
             FROM receivables r
             LEFT JOIN customers c ON r.customer_id = c.id
             WHERE r.tenant_id = ?1 AND r.status IN ('open', 'partial')
             GROUP BY COALESCE(c.id, r.customer_id), c.name, c.phone, r.currency
             ORDER BY total_minor DESC",
        )?;

        let rows = stmt.query_map(params![tenant_id, date_str], |row| {
            Ok(CustomerAgingRow {
                customer_id: row.get(0)?,
                customer_name: row.get(1)?,
                customer_phone: row.get(2)?,
                currency: row.get(9)?,
                current_minor: row.get(3)?,
                days_31_60_minor: row.get(4)?,
                days_61_90_minor: row.get(5)?,
                days_over_90_minor: row.get(6)?,
                total_minor: row.get(7)?,
                open_count: row.get(8)?,
            })
        })?;

        let mut customers = Vec::new();
        // One bucket per currency, keyed so the output is deterministic. A
        // single bucket summed every customer's balance regardless of code;
        // the store default was then printed as if it labelled the sum.
        let mut summary: std::collections::BTreeMap<String, ReceivableAgingBucket> =
            std::collections::BTreeMap::new();

        for row in rows {
            let c = row?;
            let bucket =
                summary
                    .entry(c.currency.clone())
                    .or_insert_with(|| ReceivableAgingBucket {
                        currency: c.currency.clone(),
                        current_minor: 0,
                        days_31_60_minor: 0,
                        days_61_90_minor: 0,
                        days_over_90_minor: 0,
                        total_outstanding_minor: 0,
                    });
            // MONEY-BOUNDS: checked folds — poisoned rows (crafted
            // sync/import) can each fit i64 while their bucket sum does
            // not; refuse instead of wrapping outstanding debt negative.
            let add = |acc: i64, v: i64| -> Result<i64, CoreError> {
                acc.checked_add(v).ok_or_else(|| CoreError::Validation {
                    field: "amount_minor",
                    message: "receivable aging total overflow".into(),
                })
            };
            bucket.current_minor = add(bucket.current_minor, c.current_minor)?;
            bucket.days_31_60_minor = add(bucket.days_31_60_minor, c.days_31_60_minor)?;
            bucket.days_61_90_minor = add(bucket.days_61_90_minor, c.days_61_90_minor)?;
            bucket.days_over_90_minor = add(bucket.days_over_90_minor, c.days_over_90_minor)?;
            bucket.total_outstanding_minor = add(bucket.total_outstanding_minor, c.total_minor)?;
            customers.push(c);
        }

        Ok(ReceivableAgingReport {
            as_of_date: date_str,
            summary: summary.into_values().collect(),
            customers,
        })
    }
}

#[cfg(test)]
#[path = "receivables_tests.rs"]
mod tests;
