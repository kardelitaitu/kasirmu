//! Refund CRUD — create, list, and query refunds.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 4: refunds deep read)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: refund stock restoration per ADR-19 §5.3 is well built (FIFO full / reverse partial crediting via deduction_locations JSON, qty<=deducted guard, legacy fallback with warn audit, audit row inside the same tx); COR-25 MEDIUM: FIXED 30-08-26 — the over-refund guard now runs inside the transaction and propagates cumulative-SUM read errors (was: outside the tx with .unwrap_or(0), fail-open on a money guard); COR-26 LOW: FIXED 30-08-26 — create_refund now rejects a refund currency that differs from the sale currency (was: sale_currency read then discarded, trusting callers)
next: none for the guard path | perf: N/A
*/
//!
//! ADR-19 §5.3: On refund, stock is credited back to the original deduction
//! source locations in FIFO order (oldest deduction first for full refunds;
//! reverse-chronological for partial refunds). The `deduction_locations` JSON
//! column on the `sales` table records the per-line, per-location breakdown.
//!
//! Two cumulative bounds run inside the refund transaction, both reading the
//! rows already persisted for the same sale: a MONEY bound (cumulative
//! refunded minor units may not exceed the sale total) and a QUANTITY bound
//! (cumulative refunded units per sale line may not exceed the units that
//! line sold). The money bound alone does not stop stock leakage — a partial
//! refund priced below the line's unit price can be repeated inside the sale
//! total while restoring more units than were ever deducted.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use crate::audit::AuditEntry;
use crate::error::CoreError;
use crate::money::Currency;
use crate::{Money, Refund, RefundLine};
use foundation::money::refund_line_claim_ceiling;

use super::Store;
use super::row_currency;

enum RefundLedger<'a> {
    Explicit(
        &'a [crate::ledger::SaleTender],
        &'a str,
        &'a BTreeMap<String, String>,
    ),
    Mapped(&'a [crate::ledger::SaleTender]),
}

/// Sale-row facts a refund is validated and settled against, read in its transaction.
struct RefundSaleContext {
    total: i64,
    currency: String,
    customer_id: Option<String>,
    base_total: Option<i64>,
    tenant: Option<String>,
    status: String,
}

impl Store<'_> {
    /// Process a refund — persist refund + lines inside a transaction
    /// and restore stock to the original deduction sources.
    ///
    /// **Two cumulative bounds, both read and enforced inside this
    /// transaction** (the refund rows are written before the stock credit, so
    /// the reads must exclude the refund under construction):
    /// - MONEY — `SUM(refunds.total_minor)` for this sale and currency may not
    ///   exceed `sales.total_minor` (COR-25).
    /// - QUANTITY — `SUM(refund_lines.qty)` per sale line may not exceed the
    ///   quantity that line sold (`sale_lines.qty`), and a line's cumulative
    ///   credit may not exceed what it deducted. The money bound does not
    ///   imply this one: under-priced repeat refunds stay inside the money
    ///   bound while returning more units than were ever sold.
    ///   Both bounds fail CLOSED — a failed cumulative read aborts the refund.
    ///
    /// **Stock restoration (ADR-19 §5.3):**
    /// - Reads the sale's `deduction_locations` JSON column.
    /// - For each refund line, matches it to a sale line and credits stock
    ///   back to the original deduction locations.
    /// - Full refund of a line: iterates deductions forward (FIFO oldest first).
    /// - Partial refund of a line (qty < original line qty): iterates
    ///   deductions in REVERSE, crediting the most recently deducted location
    ///   first, stopping when the refund qty is satisfied.
    pub fn create_refund(&self, refund: &Refund) -> Result<(), CoreError> {
        self.create_refund_impl(refund, None)
    }

    /// Process a refund and post its explicitly allocated tender reversal in the same transaction.
    ///
    /// The caller supplies the refund tender allocation and account mappings. No payment method
    /// is inferred as an account, and partial refunds must state their own allocation explicitly.
    pub fn create_refund_with_ledger(
        &self,
        refund: &Refund,
        tenders: &[crate::ledger::SaleTender],
        returns_account_id: &str,
        tender_accounts: &BTreeMap<String, String>,
    ) -> Result<(), CoreError> {
        self.create_refund_impl(
            refund,
            Some(RefundLedger::Explicit(
                tenders,
                returns_account_id,
                tender_accounts,
            )),
        )
    }

    /// Process a refund and resolve its ledger accounts from persisted mappings.
    ///
    /// The refund tender allocation is explicit because refunds do not have a
    /// separate persisted payment-method row. Mapping resolution and journal
    /// posting share the refund transaction, so missing mappings roll back all
    /// refund, stock, outbox, and ledger writes.
    pub fn create_refund_with_mapped_ledger(
        &self,
        refund: &Refund,
        tenders: &[crate::ledger::SaleTender],
    ) -> Result<(), CoreError> {
        self.create_refund_impl(refund, Some(RefundLedger::Mapped(tenders)))
    }

    fn create_refund_impl(
        &self,
        refund: &Refund,
        ledger: Option<RefundLedger<'_>>,
    ) -> Result<(), CoreError> {
        let (refund_currency, cur_str) = Self::validate_refund_amounts(refund)?;

        // COR-25: the guard reads and the refund writes share one
        // transaction, so the check-then-act window is closed against any
        // other writer on another connection (e.g. sync replay). IMMEDIATE,
        // not DEFERRED: the guard is a read and the refund is a write, so a
        // deferred BEGIN that loses the race fails with SQLITE_BUSY_SNAPSHOT
        // instead of waiting out the busy_timeout at BEGIN.
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;

        let RefundSaleContext {
            total: sale_total,
            currency: sale_currency,
            customer_id: sale_customer_id,
            base_total: sale_base_total,
            tenant: sale_tenant,
            status: sale_status,
        } = Self::load_sale_for_refund(&tx, refund)?;
        // REFUND-MINTS-STOCK-FOR-AN-UNCOMPLETED-SALE-01: nothing read the sale's
        // status, so an ACTIVE cart could be refunded — crediting back stock the
        // cart never deducted and paying out money nobody had paid. The over-refund
        // guard below only bounds VALUE; it cannot tell a completed sale from a
        // draft. Every other money door in this crate refuses a non-completed sale.
        // A refundable sale is one that reached the store floor: checkout writes
        // the row as 'pending' (stock already deducted, KDS tickets raised) and
        // `finalize_sale` promotes it to 'completed'. Both are real, paid sales.
        // 'active' is a DRAFT — the cart a cashier is still editing.
        if sale_status != "completed" && sale_status != "pending" {
            tx.rollback()?;
            return Err(CoreError::Validation {
                field: "status",
                message: format!(
                    "only a sale that reached checkout can be refunded (current: {sale_status})"
                ),
            });
        }
        let (already_refunded, applied) = Self::check_refund_money_bound(
            &tx,
            refund,
            sale_currency,
            refund_currency,
            &cur_str,
            sale_total,
        )?;
        Self::check_cumulative_quantity_bound(&tx, refund, &cur_str)?;
        Self::persist_refund_rows_and_ledger(
            &tx,
            refund,
            &cur_str,
            sale_tenant.as_deref(),
            ledger,
        )?;
        self.restore_refund_stock(&tx, refund)?;
        Self::reverse_refund_loyalty_and_customer_spend(
            &tx,
            refund,
            sale_total,
            sale_customer_id.as_deref(),
            sale_base_total,
        );
        Self::write_refund_audit(&tx, refund, &cur_str)?;
        Self::shrink_refund_kasbon(&tx, refund, &cur_str, applied)?;
        self.cancel_kds_on_full_refund(&tx, refund, already_refunded, sale_total)?;

        tx.commit()?;
        Ok(())
    }

    /// Refuse negative, overflowing, over-ceiling, or foreign-currency refund figures before any write.
    fn validate_refund_amounts(refund: &Refund) -> Result<(Currency, String), CoreError> {
        // Originator parity with the sync ingest currency audit
        // (2b73d96c5): `Currency`'s bytes are pub, so a caller can mint
        // `Currency(*b"usd")` — or garbage — bypassing `FromStr`
        // normalisation. Parse to the typed value here; the canonical
        // code is what is compared, summed, and stored below, never
        // the caller's bytes. Garbage refuses as Validation, not as a
        // mismatch against the sale.
        // MONEY-COMPOSITION-02: typed sign/qty refusal at the door
        // (schema CHECKs refuse too, as raw DB errors). Zero stays legal.
        let bad_line = refund
            .lines
            .iter()
            .any(|l| l.qty <= 0 || l.unit_price.minor_units < 0 || l.line_total.minor_units < 0);
        if refund.total.minor_units < 0 || bad_line {
            return Err(CoreError::Validation {
                field: "total",
                message: "refund amounts must be non-negative, line qty positive".into(),
            });
        }
        // MONEY-BOUNDS (Wave 7): checked fold of the line totals across ALL
        // sale lines — the per-sale-line claimed-value fold below cannot
        // see this sum, and a wrapped total would read as a small refund.
        // Overflow only: the sum may legitimately exceed the header total
        // (sale-level discounts), so it is not capped at the ceiling.
        refund
            .lines
            .iter()
            .try_fold(0_i64, |acc, line| {
                acc.checked_add(line.line_total.minor_units)
            })
            .ok_or_else(|| CoreError::Validation {
                field: "refund_line.line_total",
                message: "refund line totals overflow".into(),
            })?;
        // MONEY-BOUNDS (Wave 7): cap every caller-supplied figure at the
        // ceiling, field-named — the sale-total bound below only caps the
        // refund if the SALE was capped, and a legacy/synced sale above
        // the ceiling would otherwise admit a refund above it (poisoning
        // shift cash reconciliation and revenue netting).
        if !refund.total.within_ceiling() {
            return Err(CoreError::Validation {
                field: "total",
                message: format!(
                    "refund total {} exceeds the maximum of {} minor units",
                    refund.total.minor_units,
                    foundation::money::MAX_MINOR_UNITS
                ),
            });
        }
        for line in &refund.lines {
            if !line.unit_price.within_ceiling() {
                return Err(CoreError::Validation {
                    field: "refund_line.unit_price",
                    message: format!(
                        "refund line unit price {} exceeds the maximum of {} minor units",
                        line.unit_price.minor_units,
                        foundation::money::MAX_MINOR_UNITS
                    ),
                });
            }
            if !line.line_total.within_ceiling() {
                return Err(CoreError::Validation {
                    field: "refund_line.line_total",
                    message: format!(
                        "refund line total {} exceeds the maximum of {} minor units",
                        line.line_total.minor_units,
                        foundation::money::MAX_MINOR_UNITS
                    ),
                });
            }
        }
        let refund_currency = canonical_money_currency(&refund.total, "currency")?;
        let cur_str = refund_currency.to_string();
        // Line currencies likewise: a line denominated unlike its
        // header would measure foreign minor units against the
        // per-line ceiling and store the foreign code verbatim. Both
        // unit price and line total are read — the total's currency
        // was previously never looked at.
        for line in &refund.lines {
            for money in [&line.unit_price, &line.line_total] {
                if canonical_money_currency(money, "refund_line.currency")? != refund_currency {
                    return Err(CoreError::CurrencyMismatch(
                        cur_str.clone(),
                        String::from_utf8_lossy(&money.currency.0).into_owned(),
                    ));
                }
            }
        }
        Ok((refund_currency, cur_str))
    }

    /// Load the sale row a refund is measured against, inside the refund transaction.
    fn load_sale_for_refund(
        tx: &Transaction<'_>,
        refund: &Refund,
    ) -> Result<RefundSaleContext, CoreError> {
        // ── 0. Over-refund guard ──────────────────────────────────
        // A sale may be refunded AT MOST its original total. The sale stays
        // 'completed' (nothing transitions it to 'refunded'), so without
        // this check the same sale could be refunded unlimited times and
        // stock credited each time. Reject when the cumulative refunded
        // amount plus this refund would exceed the sale's total.
        let (
            sale_total,
            sale_currency,
            sale_customer_id,
            sale_base_total,
            sale_tenant,
            sale_status,
        ): (
            i64,
            String,
            Option<String>,
            Option<i64>,
            Option<String>,
            String,
        ) = match tx.query_row(
            "SELECT total_minor, currency, customer_id, base_total_minor, tenant_id, status FROM sales WHERE id = ?1",
            params![refund.sale_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        ) {
            Ok(pair) => pair,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                return Err(CoreError::NotFound {
                    entity: "sale",
                    id: refund.sale_id.clone(),
                });
            }
            Err(e) => return Err(CoreError::Db(e)),
        };
        Ok(RefundSaleContext {
            total: sale_total,
            currency: sale_currency,
            customer_id: sale_customer_id,
            base_total: sale_base_total,
            tenant: sale_tenant,
            status: sale_status,
        })
    }

    /// Enforce the sale-currency and cash-ceiling money bound; returns (already refunded, kasbon applied).
    fn check_refund_money_bound(
        tx: &Transaction<'_>,
        refund: &Refund,
        sale_currency: String,
        refund_currency: Currency,
        cur_str: &str,
        sale_total: i64,
    ) -> Result<(i64, i64), CoreError> {
        // COR-26: the refund must be denominated in the sale's own currency.
        // The per-currency SUM below only bounds refunds that share the
        // sale's unit; a foreign-currency refund would compare minor units
        // against the wrong total (and could be repeated once per currency
        // to bypass the guard). Enforced here so no caller has to be
        // trusted to have folded with `Money::zero(sale.currency)`.
        // Spelling variants of the sale's currency are the same money
        // (a legacy sale row spelled ` usd ` must not refuse a USD
        // refund); an unparseable sale currency proves nothing and
        // refuses in the same direction as a foreign one.
        if sale_currency.trim().parse::<Currency>().ok() != Some(refund_currency) {
            return Err(CoreError::CurrencyMismatch(
                sale_currency,
                cur_str.to_owned(),
            ));
        }
        // COR-25: fail CLOSED — a failed cumulative read must abort the
        // refund, never be mistaken for "no refunds yet" via unwrap_or(0).
        let already_refunded: i64 = tx
            .query_row(
                // UPPER(TRIM(...)): a prior refund stored under a
                // spelling variant is still money already refunded.
                "SELECT COALESCE(SUM(total_minor), 0) FROM refunds
                 WHERE sale_id = ?1 AND UPPER(TRIM(currency)) = ?2",
                params![refund.sale_id, cur_str],
                |row| row.get(0),
            )
            .map_err(CoreError::Db)?;
        // The running total is still overflow-checked; the VALUE bound is now the
        // cash/debt split below (applied + cash <= uncollected + collected).
        already_refunded
            .checked_add(refund.total.minor_units)
            .ok_or_else(|| CoreError::Validation {
                field: "total",
                message: "refund total overflow".into(),
            })?;
        // REFUND-CEILING-IS-THE-SALE-TOTAL-01: the sale TOTAL is not the money the
        // store holds, and a refund on a kasbon sale is not a cash payout either.
        // The two are separated here, in the only place that holds both figures
        // inside one transaction:
        //   applied  = what the refund cancels off the customer's debt
        //   cash_out = the rest, which is money leaving the drawer
        // Bounding only the TOTAL paid cash for money never collected (a pay_later
        // sale with a `pending` tender), and — through the receivable shrink — also
        // cancelled the debt it had just paid out.
        let uncollected: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(amount_minor), 0) FROM payments
                 WHERE sale_id = ?1 AND UPPER(TRIM(currency)) = ?2
                   AND (gateway_status = 'pending'
                        OR method IN ('open_bill', 'pay_later', 'credit'))",
                params![refund.sale_id, cur_str],
                |row| row.get(0),
            )
            .map_err(CoreError::Db)?;
        // Fail CLOSED on an impossible pair (deferred > total), exactly like the
        // cumulative read above: corrupt rows must block a payout, not widen it.
        let collected = sale_total.checked_sub(uncollected).ok_or_else(|| {
            CoreError::Validation {
                field: "total",
                message: format!(
                    "sale {} records {uncollected} uncollected but totals {sale_total}; refusing to refund",
                    refund.sale_id
                ),
            }
        })?;
        // What this sale still owes, as of now.
        let debt_room: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(amount_minor - paid_minor), 0) FROM receivables
                 WHERE sale_id = ?1 AND status IN ('open','partial')",
                params![refund.sale_id],
                |row| row.get(0),
            )
            .map_err(CoreError::Db)?;
        let applied = refund.total.minor_units.min(debt_room);
        let cash_out = refund.total.minor_units - applied;
        // Money already paid out by earlier refunds: whatever they returned beyond
        // the debt they had already cancelled. `uncollected - debt_room` is the
        // debt those refunds applied before this one, so the difference is cash.
        let applied_before = (uncollected - debt_room).max(0);
        let cash_already_out = (already_refunded - applied_before).max(0);
        let cash_ceiling = collected;
        if cash_already_out
            .checked_add(cash_out)
            .is_none_or(|total| total > cash_ceiling)
        {
            return Err(CoreError::Validation {
                field: "total",
                message: format!(
                    "refund total {} would pay out {} in cash, but sale {} collected {} (already paid out {}); {} of its {} is kasbon and can only be cancelled",
                    refund.total.minor_units,
                    cash_out,
                    refund.sale_id,
                    collected,
                    cash_already_out,
                    uncollected,
                    sale_total
                ),
            });
        }
        Ok((already_refunded, applied))
    }

    /// Enforce the cumulative per-sale-line quantity and claimed-value bounds.
    fn check_cumulative_quantity_bound(
        tx: &Transaction<'_>,
        refund: &Refund,
        cur_str: &str,
    ) -> Result<(), CoreError> {
        // ── 0b. Cumulative QUANTITY bound ─────────────────────
        // The money guard above bounds VALUE, never UNITS. A sale line that
        // sold N units can still be refunded over and over in units, as long
        // as each refund is priced low enough to keep the running money total
        // under the sale total — and every one of those refunds pushes stock
        // back into inventory. Reject when the units already refunded for a
        // sale line plus the units requested here exceed the quantity that
        // line sold. Same transaction as the writes below, so the
        // check-then-act window stays closed (the COR-25 shape for money),
        // and the cumulative read fails CLOSED like the money read above.
        //
        // Requested units are aggregated per sale_line_id first: one refund
        // carrying two lines for the same sale line counts as their sum, not
        // as two independent refunds. The bound applies to EVERY refund line,
        // on both credit paths, so it is enforced here before any row is
        // written rather than separately per path.
        let mut requested_qty: HashMap<&str, i64> = HashMap::new();
        let mut claimed_value: HashMap<&str, i64> = HashMap::new();
        let mut claimed_sku: HashMap<&str, &str> = HashMap::new();
        for line in &refund.lines {
            if line.qty > 0 {
                // Two lines naming the SAME sale line must not disagree about
                // which product it was - that would let one of them carry the
                // identity check while the other gets credited.
                if let Some(prior) = claimed_sku.get(line.sale_line_id.as_str()) {
                    if *prior != line.sku.as_str() {
                        return Err(CoreError::Validation {
                            field: "refund_line.sku",
                            message: format!(
                                "sale line {} is claimed as both {} and {} in one refund",
                                line.sale_line_id, prior, line.sku
                            ),
                        });
                    }
                } else {
                    claimed_sku.insert(line.sale_line_id.as_str(), line.sku.as_str());
                }
                let requested = requested_qty.entry(&line.sale_line_id).or_insert(0);
                *requested = requested
                    .checked_add(line.qty)
                    .ok_or(CoreError::Validation {
                        field: "refund_line.qty",
                        message: "refund quantity overflow".into(),
                    })?;
                let claimed = claimed_value.entry(&line.sale_line_id).or_insert(0);
                *claimed = claimed
                    .checked_add(line.line_total.minor_units)
                    .ok_or_else(|| CoreError::Validation {
                        field: "refund_line.line_total",
                        message: "refund line total overflow".into(),
                    })?;
            }
        }
        for (sale_line_id, qty) in &requested_qty {
            // A row that does not exist is a rejection, not a licence.
            // refund_lines.sale_line_id carries NO foreign key (the column is
            // a logical ref only — see 20260813_init.sql), so a bogus id
            // inserts cleanly, and with no sale_lines row there is no sold
            // quantity to bound it against: the credit pass would mint units
            // out of nothing. Legacy and imported sales reach this path
            // because create_sale never writes deduction_locations, so the
            // deduction_locations bound below cannot be relied on to catch it.
            let (sold_qty, line_minor, recorded_sku) =
                Self::sold_line_for_sale_line_in_tx(tx, &refund.sale_id, sale_line_id)?;

            // ── IDENTITY: the claimed sku must BE the sku that line sold ───
            // Both bounds above are measured against the named line, so they
            // are only as good as that line's identity: refund TEA's line
            // claiming GOLD and the quantity ceiling becomes "units of any
            // product" and GOLD is minted at the default location. The
            // deduction_locations arm cannot be spoofed this way (it takes the
            // sku from the recorded JSON, falling back to the caller only when
            // the JSON omits it); the default-location arm credits
            // refund_line.sku directly, which is where the mint lives.
            //
            // Rule, decided once: compare TRIMMED, CASE-SENSITIVE equality -
            // the same normalisation the domain type itself applies
            // (Sku::new trims and requires non-empty, foundation/src/sku.rs
            // :34-38; it does NOT case-fold, so neither does this). No
            // case-insensitive match: 'gold' is not 'GOLD' anywhere else in
            // this path either.
            //
            // Empty or whitespace-only recorded sku (possible in legacy and
            // imported rows; sale_lines.sku is NOT NULL so NULL is not):
            // REFUSE. Falling back to the caller's sku would reopen exactly
            // the mint this check exists to close, and a line that records no
            // product cannot have a unit of any product returned against it.
            // That turns a previously-working refund on a corrupt row into a
            // visible rejection, which is the intended trade: the row is the
            // defect, not the refund.
            let claimed = claimed_sku[sale_line_id];
            if recorded_sku.trim().is_empty() {
                return Err(CoreError::Validation {
                    field: "refund_line.sku",
                    message: format!(
                        "sale line {} of sale {} records no sku, so no refund line can be identified against it",
                        sale_line_id, refund.sale_id
                    ),
                });
            }
            if claimed.trim() != recorded_sku.trim() {
                return Err(CoreError::Validation {
                    field: "refund_line.sku",
                    message: format!(
                        "refund line {} claims sku {} but sale line {} of sale {} sold {}",
                        sale_line_id, claimed, sale_line_id, refund.sale_id, recorded_sku
                    ),
                });
            }
            let (already_refunded_qty, prior_claimed) = Self::refunded_qty_for_sale_line_in_tx(
                tx,
                &refund.sale_id,
                sale_line_id,
                &refund.id,
                cur_str,
            )?;
            let after_qty =
                already_refunded_qty
                    .checked_add(*qty)
                    .ok_or_else(|| CoreError::Validation {
                        field: "refund_line.qty",
                        message: "refund quantity overflow".into(),
                    })?;
            if after_qty > sold_qty {
                return Err(CoreError::Validation {
                    field: "refund_line.qty",
                    message: format!(
                        "refund qty {} exceeds refundable quantity {} for line {} of sale {} (already refunded {} of {} units sold)",
                        qty,
                        sold_qty - already_refunded_qty,
                        sale_line_id,
                        refund.sale_id,
                        already_refunded_qty,
                        sold_qty
                    ),
                });
            }

            // ── per-line MONEY ceiling ─────────────────────────────
            // line_total_minor is the last caller-supplied money figure in
            // this path: it used to be persisted verbatim. The line is now
            // GUARANTEED to exist (the lookup above refuses it otherwise), so
            // the server can always derive what that line can refund and
            // refuse anything above it.
            //
            // A RANGE, not an equality, for two verified reasons. (a) A price
            // override legitimately stores line_minor != unit_minor * qty:
            // CartLine::total uses the overridden price (foundation/src/cart.rs
            // :54-57, :94-106) while the model keeps unit_price as the BASE
            // and line_total as the OVERRIDE (modules/sales/src/models.rs
            // :181-188) - equality would reject refunds on lines the server
            // itself sold at a changed price. (b) The UI rounds: RefundModal
            // derives unitPriceMinor = round(total_minor / qty) and multiplies
            // back (:71-84) while its on-screen estimate uses the fractional
            // form (:59-62, :240), so the two already disagree by up to half
            // of sold_qty minor units whenever line_minor is not divisible.
            // The one-minor-unit tolerance absorbs that; an equality would not.
            //
            // Discounts never touch per-line figures, so this ceiling may sit
            // ABOVE what the customer actually paid for the line: cart percent
            // and fixed discounts apply to the summed total only
            // (foundation/src/cart.rs:338-350), promotions subtract at sale level
            // and promotion_applications carries no sale_line_id
            // (20260813_init.sql:459-466), loyalty is sale-level
            // (db/loyalty.rs:447-459), and tax-inclusive vs exclusive adds to
            // sale.total (db/sales_tax.rs:273-290). The SALE-LEVEL ceiling
            // above - SUM(refunds.total_minor) bounded by sales.total_minor -
            // is what absorbs all of them. A per-line figure at or under its
            // pro-rata share is therefore intended to pass even when the
            // customer paid less for that line; that is not a hole.
            //
            // Booked value: refuse above the ceiling, store the supplied
            // figure UNCHANGED below it. Clamping to min(supplied, ceiling)
            // would silently rewrite a receipt. This also leaves every
            // downstream number alone: loyalty reversal, customer
            // lifetime-spend reversal, is_full_refund KDS cancellation, shift
            // cash reconciliation (db/shifts.rs:158, :170) and report netting
            // (db/reports/revenue.rs:148, :215, :277) all read refunds.total_minor, never
            // refund_lines.line_minor - which only list_refunds_for_sale and
            // the printed line consume.
            //
            // Joining a pattern, not inventing one: create_purchase_order
            // takes no total at all and re-derives it in the insert loop under
            // MONEY-05 (db/purchase_orders.rs:198-214); MONEY-01 recomputes
            // the IPC line total with checked_mul (db/sales_tax.rs:352-362);
            // F2-5 has the client supply only a boolean claim
            // (db/sales_checkout.rs:464-477). It is NOT the case that this
            // codebase always recomputes - hold_cart (kasirmu-bridge/src/pos.rs
            // :621-630) and base_total_minor (:1446) still trust caller money.
            let claimed = claimed_value[sale_line_id];
            // sale_lines.qty has CHECK (qty > 0); the ceiling helper
            // keeps the division infallible without relying on it.
            // Its cumulative arm is what stops split refunds from
            // harvesting the one-unit tolerance once per split (see
            // foundation::money::refund_line_claim_ceiling); the
            // prior-claimed read above fails CLOSED like the qty read.
            let cap = refund_line_claim_ceiling(line_minor, sold_qty, *qty, prior_claimed);
            if i128::from(claimed) > cap.max(0) {
                return Err(CoreError::Validation {
                    field: "refund_line.line_total",
                    message: format!(
                        "refund line total {claimed} exceeds the {cap} minor units refundable for line {sale_line_id} of sale {} (line booked {line_minor}, {sold_qty} units sold, {qty} refunded, {prior_claimed} already claimed)",
                        refund.sale_id
                    ),
                });
            }
        }
        Ok(())
    }

    /// Persist the refund rows, post its ledger journal, and enqueue sync/webhook capture.
    fn persist_refund_rows_and_ledger(
        tx: &Transaction<'_>,
        refund: &Refund,
        cur_str: &str,
        sale_tenant: Option<&str>,
        ledger: Option<RefundLedger<'_>>,
    ) -> Result<(), CoreError> {
        // ── 1. Persist refund + lines ──────────────────────────────
        // TENANT: copied verbatim from the SALE row read in step 0 — the same
        // source the outbox helper and every other refund-adjacent writer
        // resolves a tenant from, and the tenant the sync arm will re-read on
        // the receiving terminal. Not a literal and not a second lookup:
        // `refunds.tenant_id` is NOT NULL DEFAULT 'default' and is RLS-covered
        // in PostgreSQL (scripts/db/generate-pg-migration.py RLS_TABLES), so a
        // hardcoded value files a multi-store refund under the wrong tenant.
        // The value is bound as read, never substituted: a sale with no tenant
        // (unreachable — `sales.tenant_id` is NOT NULL too) binds NULL and the
        // column's own NOT NULL constraint refuses the row, rather than the
        // refund silently becoming 'default'.
        tx.execute(
            "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at, tenant_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![refund.id, refund.sale_id, refund.total.minor_units, cur_str, refund.reason, refund.note, refund.processed_by, refund.created_at, sale_tenant],
        )?;

        for line in &refund.lines {
            // Canonical header id/currency, never the line claim: a
            // foreign refund_id hides it from the cumulative qty bound.
            tx.execute(
                "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![line.id, refund.id, line.sale_line_id, line.sku, line.qty,
                        line.unit_price.minor_units, line.line_total.minor_units, cur_str, line.created_at],
            )?;
        }

        if let Some(ledger) = ledger {
            let tenant_id = sale_tenant.ok_or_else(|| CoreError::Validation {
                field: "tenant_id",
                message: "refund sale has no tenant".into(),
            })?;
            match ledger {
                RefundLedger::Explicit(tenders, returns_account_id, tender_accounts) => {
                    crate::ledger_store::post_refund_journal_in_tx(
                        tx,
                        crate::ledger::RefundJournalParams {
                            tenant_id,
                            refund_id: &refund.id,
                            sale_id: &refund.sale_id,
                            currency: cur_str,
                            refund_total_minor: refund.total.minor_units,
                            tenders,
                            returns_account_id,
                            tender_accounts,
                        },
                    )
                }
                RefundLedger::Mapped(tenders) => {
                    crate::ledger_store::post_refund_journal_from_mappings_in_tx(
                        tx,
                        tenant_id,
                        &refund.id,
                        &refund.sale_id,
                        cur_str,
                        refund.total.minor_units,
                        tenders,
                    )
                }
            }
            .map_err(|error| CoreError::Validation {
                field: "ledger",
                message: error.to_string(),
            })?;
        }

        // ── 1b. TRANSACTIONAL OUTBOX (C4 S2, the producer) ──────────
        // The sync row for this refund is written HERE, inside the refund
        // transaction, after the refunds header and its lines and BEFORE the
        // stock credit. Sync for sales/refunds is outbox-only - push reads
        // `list_pending_offline` and nothing else, and no reconciliation
        // sweep exists - so a refund made on one terminal was never pushed at
        // all until this seat existed: the pull-side `refund_sale` arm was
        // unreachable. The earlier seat (before the credit, not before
        // `tx.commit()`) is what makes the rollback property testable: the
        // credit path can still fail (a line absent from
        // `deduction_locations`), and it must take the queue row down with it.
        Store::enqueue_refund_outbox_in_tx(tx, refund)?;
        // ADR-89 D3: webhook capture at the same seat, before the
        // stock credit, so a credit failure rolls the event back too.
        super::webhook_capture::capture_refund_created_in_tx(tx, refund)?;
        Ok(())
    }

    /// Credit refunded stock back to its deduction locations, or the default location for legacy sales.
    fn restore_refund_stock(&self, tx: &Transaction<'_>, refund: &Refund) -> Result<(), CoreError> {
        // ── 2. Read deduction_locations from the sale ──────────────
        let deduction_locations_json: Option<String> = match tx.query_row(
            "SELECT deduction_locations FROM sales WHERE id = ?1",
            params![refund.sale_id],
            |row| row.get(0),
        ) {
            Ok(j) => j,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                return Err(CoreError::NotFound {
                    entity: "sale",
                    id: refund.sale_id.clone(),
                });
            }
            Err(e) => return Err(CoreError::Db(e)),
        };

        // If deduction_locations is NULL (pre-093 legacy sale), fall
        // back to crediting the canonical default location.
        match deduction_locations_json.as_deref() {
            None | Some("null" | "") => {
                self.credit_refund_to_default_location(tx, refund)?;
            }
            Some(locations) => {
                self.credit_refund_from_deduction_locations(tx, refund, locations)?;
            }
        }
        Ok(())
    }

    /// Reverse loyalty and customer lifetime spend; non-fatal, matching the award hooks.
    fn reverse_refund_loyalty_and_customer_spend(
        tx: &Transaction<'_>,
        refund: &Refund,
        sale_total: i64,
        sale_customer_id: Option<&str>,
        sale_base_total: Option<i64>,
    ) {
        // ── 2b. LOY-03: reverse the loyalty award proportionally ───
        // Same transaction as the refund rows; a loyalty bug must not
        // block the refund itself (same non-fatal policy as the award
        // hook in finalize_sale), so failures are logged, not raised.
        if let Err(e) = crate::db::loyalty::reverse_loyalty_on_refund(
            tx,
            &refund.sale_id,
            &refund.id,
            refund.total.minor_units,
            sale_total,
        ) {
            tracing::warn!(
                "loyalty refund reversal failed for sale {} (refund {}): {e}",
                refund.sale_id,
                refund.id
            );
        }

        // ── 2c. CRM-06: reverse lifetime spend (base currency) ────
        // The ONE writer of this effect is
        // [`reverse_customer_spend_on_refund`], called here on the
        // originator and by the sync lane's remote `refund_sale` arm, so
        // one refund cannot leave two different customer totals depending
        // on which terminal applied it. Same non-fatal policy as step 2b:
        // a customer row that cannot be updated must not roll back money
        // and stock already credited.
        if let Some(customer_id) = sale_customer_id
            && let Err(e) = reverse_customer_spend_on_refund(
                tx,
                CustomerSpendReversal {
                    customer_id,
                    sale_id: &refund.sale_id,
                    refund_id: &refund.id,
                    refund_total_minor: refund.total.minor_units,
                    sale_total_minor: sale_total,
                    sale_base_total_minor: sale_base_total,
                    at: &refund.created_at,
                },
            )
        {
            tracing::warn!(
                "customer spend reversal failed for sale {} (refund {}): {e}",
                refund.sale_id,
                refund.id
            );
        }
    }

    /// Write the chained audit entry for the refund inside its transaction.
    fn write_refund_audit(
        tx: &Transaction<'_>,
        refund: &Refund,
        cur_str: &str,
    ) -> Result<(), CoreError> {
        // ── 3. Write audit log inside the same transaction ─────────
        // REFUND-AUDIT-UNCHAINED-01: through the chain writer, not a
        // hand-rolled eight-column INSERT. That shape left `hash = ''`, and
        // `VERIFY_AUDIT_CHAIN_SQL` walks `WHERE hash != ''` — a filter that
        // grandfathers pre-chain rows — so this row was SKIPPED by the walk
        // rather than failed by it: the audit record of a money refund could be
        // edited or deleted and `verify_audit_chain` still answered
        // `is_valid: true`. Same family as TOPOLOGY-AUDIT-02, which repaired the
        // topology publish row the same way.
        // CHAIN ORDERING INVARIANT: `insert_audit` links the new row to the
        // predecessor in `(created_at, id)` order, and `VERIFY_AUDIT_CHAIN_SQL`
        // walks that same order — so an entry whose timestamp is OLDER than one
        // already written in this transaction lands in the middle of the chain
        // and breaks it at its own row. The stock deductions above wrote their
        // `stock.adjust` entry with `AuditEntry::new` (now), while
        // `refund.created_at` was stamped when the Refund value was built
        // microseconds earlier; carrying it here would sort this row BEFORE the
        // stock entry and report tampering on a perfectly honest refund. `new()`
        // records the entry at the moment it is written, which is the ordering
        // the chain understands, and is the idiom every other writer uses.
        Store::log_audit_in_tx(
            tx,
            &AuditEntry::new(
                refund.processed_by.clone(),
                "sale.refund",
                Some("sale"),
                Some(refund.sale_id.clone()),
                Some(
                    serde_json::json!({
                        "refund_id": refund.id,
                        "reason": refund.reason,
                        "total_minor": refund.total.minor_units,
                        "currency": cur_str,
                        "line_count": refund.lines.len(),
                    })
                    .to_string(),
                ),
                "success",
            ),
        )?;
        Ok(())
    }

    /// Shrink the kasbon receivable by the applied (never-collected) part of the refund.
    fn shrink_refund_kasbon(
        tx: &Transaction<'_>,
        refund: &Refund,
        cur_str: &str,
        applied: i64,
    ) -> Result<(), CoreError> {
        // ── 3b. Shrink the kasbon the sale was bought on ────────────
        // REFUND-DOES-NOT-REDUCE-KASBON-01: a credit sale's debt lives in
        // `receivables`, and nothing on this path touched it — so returning goods
        // shrank the sale while the customer kept owing for them. This is the only
        // place that knows both figures inside one transaction, so the reduction
        // rides along: the debt falls by the part of the refund that was never
        // collected (`applied`), never below what was already paid. The cash half
        // leaves the drawer and must not ALSO reduce the debt.
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let adjusted = tx.execute(
            "UPDATE receivables
                SET amount_minor = MAX(paid_minor, amount_minor - ?2),
                    status = CASE
                               WHEN MAX(paid_minor, amount_minor - ?2) <= paid_minor THEN 'paid'
                               WHEN paid_minor > 0 THEN 'partial'
                               ELSE 'open'
                             END,
                    updated_at = ?3
              WHERE sale_id = ?1
                AND UPPER(TRIM(currency)) = ?4
                AND status IN ('open','partial')",
            // `applied`, not the refund total: the cash half of a refund must not
            // also come off the debt (that is how a kasbon refund paid out money
            // never collected AND cancelled the debt it was paid for).
            params![refund.sale_id, applied, &now, cur_str,],
        )?;
        // When the reduction closed the debt, the credit tender is settled too —
        // otherwise the checkout ceiling keeps counting a receivable that no longer
        // exists (the shape RECEIVABLE-PAID-BUT-CREDIT-STILL-CONSUMED-01 fixed for
        // the payment door).
        if adjusted > 0 {
            let still_open: i64 = tx.query_row(
                "SELECT COUNT(*) FROM receivables
                  WHERE sale_id = ?1 AND status IN ('open','partial')",
                params![refund.sale_id],
                |row| row.get(0),
            )?;
            if still_open == 0 {
                tx.execute(
                    "UPDATE payments SET settled_at = ?1, settled_by = ?2
                      WHERE sale_id = ?3 AND method = 'credit' AND settled_at IS NULL",
                    params![&now, refund.processed_by, refund.sale_id],
                )?;
            }
        }
        Ok(())
    }

    /// Cancel KDS tickets when every sold unit has come back (or a line-less sale is fully repaid).
    fn cancel_kds_on_full_refund(
        &self,
        tx: &Transaction<'_>,
        refund: &Refund,
        already_refunded: i64,
        sale_total: i64,
    ) -> Result<(), CoreError> {
        // ── 4. S3: cancel KDS tickets on full refund ────────────────
        // Only a FULL refund pulls the kitchen's tickets — the food is
        // coming back entirely. Partial refunds keep the board as-is (the
        // kitchen is still cooking the remainder). Inside the same
        // transaction as the refund rows.
        // KDS-FULL-REFUND-USES-DISCOUNTED-TOTAL-01: `sales.total_minor` is the
        // DISCOUNTED total, so on a discounted cart a refund worth only part of the
        // goods could reach it and pull the kitchen's tickets while the rest of the
        // order was still being cooked. The question this branch asks is "is every
        // line back?", which is the LINE value, not what was paid.
        let goods_total: i64 = tx.query_row(
            "SELECT COALESCE(SUM(line_minor), 0) FROM sale_lines WHERE sale_id = ?1",
            params![refund.sale_id],
            |row| row.get(0),
        )?;
        // "Everything came back" is a QUANTITY question. Comparing money cannot
        // answer it: the cap above admits only what the customer PAID, so on a
        // discounted cart the goods value is unreachable and a complete return
        // never fired; comparing against the paid total instead fired while other
        // lines were still cooking. Every sale line whose refunded units have
        // reached its sold units is the honest test. A line-less legacy sale has
        // no units to count, so it keeps the money comparison.
        let lines_still_out: i64 = tx.query_row(
            "SELECT COUNT(*) FROM sale_lines sl
              WHERE sl.sale_id = ?1
                AND sl.qty > (SELECT COALESCE(SUM(rl.qty), 0)
                                FROM refund_lines rl
                                JOIN refunds r ON r.id = rl.refund_id
                               WHERE rl.sale_line_id = sl.id AND r.sale_id = ?1)",
            params![refund.sale_id],
            |row| row.get(0),
        )?;
        let is_full_refund = if goods_total > 0 {
            lines_still_out == 0
        } else {
            already_refunded + refund.total.minor_units >= sale_total
        };
        if is_full_refund {
            self.cancel_kds_orders_for_sale_in_tx(tx, &refund.sale_id)?;
        }
        Ok(())
    }

    /// The quantity a sale line sold, looked up inside the caller's
    /// transaction, or a rejection when it is not one of this sale's lines.
    ///
    /// Deliberately offers no "absent" escape hatch:
    /// refund_lines.sale_line_id carries no foreign key (the column is a
    /// logical ref only), so an unknown id inserts cleanly and would otherwise
    /// reach the credit path unbounded. Scope is enforced by "AND sale_id",
    /// so a line id belonging to a DIFFERENT sale cannot borrow that sale's
    /// sold quantity either.
    ///
    /// Returns (units sold, booked line total in minor units, sold sku) from
    /// ONE read: the quantity bound needs the first, the per-line money
    /// ceiling needs the second, and the identity check needs the third. All
    /// three from the same row, so no bound can be measured against a
    /// different snapshot of it than the one the others saw.
    fn sold_line_for_sale_line_in_tx(
        tx: &rusqlite::Transaction<'_>,
        sale_id: &str,
        sale_line_id: &str,
    ) -> Result<(i64, i64, String), CoreError> {
        tx.query_row(
            "SELECT qty, line_minor, sku FROM sale_lines WHERE id = ?1 AND sale_id = ?2",
            params![sale_line_id, sale_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(CoreError::Db)?
        .ok_or_else(|| CoreError::Validation {
            field: "refund_line.sale_line_id",
            message: format!(
                "sale_line_id {sale_line_id} is not a line of sale {sale_id}; refusing to credit stock or value against an unknown line"
            ),
        })
    }

    /// Cumulative units already refunded for one sale line, across every
    /// prior refund of that sale, read inside the caller's transaction.
    ///
    /// Joined through refunds.sale_id rather than filtered on refund_lines
    /// alone, so the sum cannot pick up an identically-named line belonging to
    /// a different sale. Non-positive quantities contribute nothing (the
    /// refund_lines CHECK rejects them anyway).
    ///
    /// A read failure is returned, never swallowed into a zero: the caller
    /// aborts the refund, matching the fail-closed money guard (COR-25).
    ///
    /// `exclude_refund_id` drops the refund under construction from the sum.
    /// `create_refund` inserts the refund rows BEFORE it restores stock, so a
    /// bound read inside the credit path would otherwise count this refund's
    /// own units twice; passing the id keeps both reads meaning the same thing
    /// — units refunded by EARLIER refunds.
    /// Units already refunded, per sale line, for one sale.
    ///
    /// REFUND-MODAL-NO-CUMULATIVE-CAP-01: the refund dialog keyed its per-line
    /// ceiling on the SOLD quantity only, so a line already partly refunded could be
    /// selected up to its full quantity again — the operator discovered the real
    /// limit only when the server refused at submit. The detail door now carries the
    /// same numbers the server's caps read.
    pub fn refunded_qty_by_sale_line(
        &self,
        sale_id: &str,
    ) -> Result<std::collections::BTreeMap<String, i64>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT rl.sale_line_id, COALESCE(SUM(rl.qty), 0)
               FROM refund_lines rl
               JOIN refunds r ON r.id = rl.refund_id
              WHERE r.sale_id = ?1
              GROUP BY rl.sale_line_id",
        )?;
        let rows = stmt.query_map(params![sale_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut out = std::collections::BTreeMap::new();
        for row in rows {
            let (line_id, qty) = row?;
            out.insert(line_id, qty);
        }
        Ok(out)
    }

    /// Prior refunded (quantity, claimed line value in `currency`)
    /// for one sale line, excluding the refund under construction.
    /// Spelling variants of the currency are the same money, as in
    /// the header SUM; the read fails CLOSED like the money read.
    fn refunded_qty_for_sale_line_in_tx(
        tx: &rusqlite::Transaction<'_>,
        sale_id: &str,
        sale_line_id: &str,
        exclude_refund_id: &str,
        currency: &str,
    ) -> Result<(i64, i64), CoreError> {
        tx.query_row(
            "SELECT COALESCE(SUM(rl.qty), 0), COALESCE(SUM(CASE WHEN UPPER(TRIM(rl.currency)) = ?4
                    THEN rl.line_minor ELSE 0 END), 0) FROM refund_lines rl
             JOIN refunds r ON r.id = rl.refund_id
             WHERE r.sale_id = ?1 AND rl.sale_line_id = ?2 AND rl.qty > 0 AND r.id <> ?3",
            params![sale_id, sale_line_id, exclude_refund_id, currency],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(CoreError::Db)
    }
}

/// Parse a `Money`'s currency bytes into the typed [`Currency`],
/// normalising spelling (`usd` -> `USD`) and refusing garbage bytes
/// the pub field let a caller mint. Same acceptance as `FromStr`
/// everywhere else: any three ASCII letters, no ISO-list check.
fn canonical_money_currency(money: &Money, field: &'static str) -> Result<Currency, CoreError> {
    std::str::from_utf8(&money.currency.0)
        .ok()
        .and_then(|raw| raw.trim().parse::<Currency>().ok())
        .ok_or_else(|| CoreError::Validation {
            field,
            message: format!(
                "currency bytes {:?} are not an ISO-4217 code",
                String::from_utf8_lossy(&money.currency.0)
            ),
        })
}

pub mod credit;

impl Store<'_> {
    /// List all refunds for a given sale.
    pub fn list_refunds_for_sale(&self, sale_id: &str) -> Result<Vec<Refund>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, sale_id, total_minor, currency, reason, note, processed_by, created_at
             FROM refunds WHERE sale_id = ?1 ORDER BY created_at ASC",
        )?;
        let refunds: Vec<Refund> = stmt
            .query_map(params![sale_id], |row| {
                let currency = row_currency(row)?;
                Ok(Refund {
                    id: row.get("id")?,
                    sale_id: row.get("sale_id")?,
                    total: Money {
                        minor_units: row.get("total_minor")?,
                        currency,
                    },
                    reason: row.get("reason")?,
                    note: row.get("note")?,
                    processed_by: row.get("processed_by")?,
                    created_at: row.get("created_at")?,
                    lines: Vec::new(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut line_stmt = self.conn.prepare(
            "SELECT id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at
             FROM refund_lines WHERE refund_id = ?1 ORDER BY created_at ASC"
        )?;
        let mut result: Vec<Refund> = Vec::new();
        for mut r in refunds {
            let lines: Vec<RefundLine> = line_stmt
                .query_map(params![r.id], Self::row_to_refund_line)?
                .collect::<Result<Vec<_>, _>>()?;
            r.lines = lines;
            result.push(r);
        }

        Ok(result)
    }

    /// Get total refunded amount for a sale.
    ///
    /// Returns `Money::zero` in the sale's currency when the sale genuinely has
    /// no refunds — and an `Err` when the read itself failed. That distinction
    /// is the whole point of this method: a locked row, a disk fault or an
    /// interrupted write used to be swallowed into `Ok(0)` by an
    /// `.unwrap_or(0)`, which reads exactly like "nothing refunded yet". The
    /// in-tx over-refund guard in [`Store::create_refund`] had the same shape
    /// and was converted (COR-25, see the note at the head of this file); this
    /// public read was the last one left. Zero is zero, an error is an error.
    ///
    /// Only refunds in the SALE's currency are summed — a cross-currency refund
    /// line would not be comparable and is excluded from the balance.
    ///
    /// How load-bearing this is today: it has NO production caller (verified
    /// repo-wide — the only hits are this definition and tests), so nothing
    /// bounds a refund on it and the conversion is hygiene, not a live money
    /// bug. Fixed anyway because it is the exact shape a future balance check
    /// would be handed, and the doc used to assert that callers already used it
    /// as one.
    pub fn total_refunded_for_sale(&self, sale_id: &str) -> Result<Money, CoreError> {
        let row = self.conn.query_row(
            "SELECT total_minor, currency FROM sales WHERE id = ?1",
            params![sale_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        );
        let (sale_total_unused, sale_currency_str) = match row {
            Ok(pair) => pair,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                return Err(CoreError::NotFound {
                    entity: "sale",
                    id: sale_id.to_owned(),
                });
            }
            Err(e) => return Err(CoreError::Db(e)),
        };
        let _ = sale_total_unused;
        let sale_currency: Currency =
            sale_currency_str
                .trim()
                .parse()
                .map_err(|e| CoreError::Validation {
                    field: "currency",
                    message: format!("invalid sale currency: {e}"),
                })?;
        let total: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(SUM(total_minor), 0) FROM refunds
                 WHERE sale_id = ?1 AND UPPER(TRIM(currency)) = ?2",
                params![sale_id, sale_currency.to_string()],
                |row| row.get(0),
            )
            // Propagate, do not default: the `COALESCE(SUM(...), 0)` above
            // already gives the honest zero for "no refund rows". Anything this
            // query ERRORS on is a real failure, and turning that into 0 makes a
            // fault indistinguishable from an un-refunded sale.
            .map_err(CoreError::Db)?;
        Ok(Money {
            minor_units: total,
            currency: sale_currency,
        })
    }

    fn row_to_refund_line(row: &rusqlite::Row) -> rusqlite::Result<RefundLine> {
        let currency = row_currency(row)?;
        Ok(RefundLine {
            id: row.get("id")?,
            refund_id: row.get("refund_id")?,
            sale_line_id: row.get("sale_line_id")?,
            sku: row.get("sku")?,
            qty: row.get("qty")?,
            unit_price: Money {
                minor_units: row.get("unit_minor")?,
                currency,
            },
            line_total: Money {
                minor_units: row.get("line_minor")?,
                currency,
            },
            created_at: row.get("created_at")?,
        })
    }
}

/// Arguments for [`reverse_customer_spend_on_refund`], all of them required.
///
/// Bundled into a struct so the three ids and the three minor-unit totals
/// are named at every call site and cannot be transposed positionally —
/// the originator and the sync lane assemble the same values from
/// different rows (a `Refund` plus its sale row, a replicated payload plus
/// its sale row), which is exactly where a swapped pair would hide.
#[derive(Debug, Clone, Copy)]
pub struct CustomerSpendReversal<'a> {
    /// `customers.id` whose lifetime spend is reversed.
    pub customer_id: &'a str,
    /// `sales.id` the refund belongs to.
    pub sale_id: &'a str,
    /// `refunds.id` being applied; distinguishes an already-recorded
    /// refund row from one the caller has yet to record.
    pub refund_id: &'a str,
    /// This refund's total in minor units; a negative value is clamped
    /// to zero rather than credited (see the function doc).
    pub refund_total_minor: i64,
    /// The original sale total in minor units — the denominator the
    /// refund's share of the base-currency accrual is measured against.
    pub sale_total_minor: i64,
    /// The sale total in base currency, minor units, when the sale
    /// recorded one; `None` reverses against the sale total itself.
    pub sale_base_total_minor: Option<i64>,
    /// The refund's timestamp, stamped on the customer row.
    pub at: &'a str,
}

/// CRM-06: reverse the customer's lifetime spend for a refund — the ONE
/// writer of this money value.
///
/// The completion hook accrues spend in BASE currency, so the refund
/// reverses its share of that accrual at the rate recorded on the sale.
/// The share is CUMULATIVE (`foundation::lifetime_spend_reversal_delta`,
/// the CRM twin of the loyalty reversal): rounding each partial refund
/// on its own undershoots a full refund paid in thirds and overshoots
/// it in sevenths, while the delta to the cumulative rounded share
/// telescopes to exactly the accrued base total. The update floors at
/// zero (`MAX(..., 0)`) for legacy customers who accrued nothing during
/// the projection-gap window. A legacy sale with no recorded base total
/// — or a non-positive one, which the accrual likewise disbelieves —
/// reverses against the sale total itself.
///
/// Public because it is the ONE writer of this effect: the local refund path
/// ([Store::create_refund], step 2c) and the sync lane's remote
/// `refund_sale` arm (`platform-sync`, `queue.rs`) both call it, so one
/// refund cannot leave two different customer totals depending on which
/// terminal applied it. A caller reaching it without a refunds row of its own
/// is still replay-safe, because both callers apply it only after the
/// refunds row exists — that row is what the replay probe reads.
///
/// Runs on the CALLER's connection/transaction — like
/// [`crate::db::loyalty::reverse_loyalty_on_refund`] this must commit or
/// roll back atomically with the refund row itself. The caller owns the
/// failure policy: `create_refund` and the sync arm both log and continue,
/// because a customer row that cannot be updated must not roll back money
/// and stock already credited.
pub fn reverse_customer_spend_on_refund(
    conn: &rusqlite::Connection,
    args: CustomerSpendReversal<'_>,
) -> Result<(), CoreError> {
    // A NEGATIVE reversal amount would run the clamp the wrong way. The clamped
    // UPDATE is `MAX(total_spent_minor - ?1, 0)`, so subtracting a negative
    // INCREASES the customer's lifetime spend -- the opposite of the guarantee on
    // `reverse_lifetime_spend_in_tx` ("a refund can never drive the lifetime total
    // negative"). Nothing upstream refuses it: `Refund::new` accepts any `Money`
    // and `create_refund`'s guard is `after > sale_total`, an UPPER bound that a
    // negative total passes trivially. The sync lane takes `payload.total_minor`
    // straight off the wire, so this is reachable from a replicated refund too.
    //
    // Clamped at the source rather than in the SQL: `max(0)` here also covers the
    // base-currency conversion below, which is where a sign would otherwise be
    // reintroduced.
    if args.refund_total_minor < 0 {
        tracing::warn!(
            customer_id = args.customer_id,
            refund_total_minor = args.refund_total_minor,
            "negative refund total on a spend reversal; clamping to zero rather than crediting the customer"
        );
    }
    let refund_total_minor = args.refund_total_minor.max(0);
    // Cumulative share, mirroring reverse_loyalty_on_refund: callers
    // record the refund row first; an unrecorded caller adds its own.
    // `prior` is the cumulative share before this refund either way, so
    // the delta telescopes across partials and caps at the base total.
    let (recorded_total, this_recorded): (i64, bool) = conn.query_row(
        "SELECT COALESCE(SUM(total_minor), 0), EXISTS(SELECT 1 FROM refunds WHERE id = ?2) FROM refunds WHERE sale_id = ?1",
        params![args.sale_id, args.refund_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let cumulative_refunded =
        recorded_total.saturating_add(if this_recorded { 0 } else { refund_total_minor });
    let refund_base = crate::foundation::lifetime_spend_reversal_delta(
        args.sale_base_total_minor,
        cumulative_refunded,
        args.sale_total_minor,
        cumulative_refunded.saturating_sub(refund_total_minor),
    );
    // Phase 5 P5.3: through the core-owned crm surface, the single writer of
    // `customers.total_spent_minor` (the mirror of the completion accrual).
    Store::reverse_lifetime_spend_in_tx(conn, args.customer_id, refund_base, args.at).map(|_| ())
}

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "refunds_tests.rs"]
mod tests;
