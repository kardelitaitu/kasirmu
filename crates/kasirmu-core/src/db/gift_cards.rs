//! Gift cards CRUD — issue, redeem, top-up, freeze, balance checks.
/*
findings: stored-value paths sound (PA-01 atomic conditional UPDATE both directions with i64::MAX overflow guard on top-up; in-tx balance re-read keeps ledger rows accurate under concurrency; expiry parse-fail treats card as expired — fail-safe; RUST-07 recoverable lookups documented). COR-17 RESOLVED 2026-09-29 — the plaintext PIN was REMOVED, not hashed: it had no verifier anywhere and `skip_serializing` meant it could not even be read back, so the column carried a secret nothing could check (migration 20261015_gift_cards_drop_pin.sql).
OPEN (2026-10-26, round 245) — the `expired` STATUS IS NEVER WRITTEN. The schema allows it
(`20260813_init.sql:143` CHECK IN ('active','frozen','redeemed','expired')), the UI styles it
(the gift-cards screen's status map, line 29) and offers a filter for it (`:169`), and
nothing produces it: expiry
is evaluated only AT REDEEM (:361-370) and the status column's only writers are 'active',
'frozen' and 'redeemed'. An expired card therefore lists as Active with its full balance, and
the Expired filter is guaranteed empty. This is a product decision (persist on expiry via a
sweep, vs. keep it computed-at-redeem and drop the dead state from the UI), NOT a code fix,
which is why it is recorded here instead of changed. Cost of the gap: the gift-cards list
advertises spendable stored value the redeem path will refuse.
next: the expired-status decision above | perf: N+1 txn fetch in list_gift_cards is bounded at 5/card
*/

use foundation::gift_card::{
    GiftCardListParam, GiftCardRefusal, SaleSettlementRow, gift_card_list_query, issue_ledger_note,
    redeem_ledger_note, standalone_redemption_refusal, top_up_ledger_note,
    validate_card_for_redemption, validate_card_for_top_up, validate_freeze_status,
    validate_issue_input, validate_redeem_amount, validate_redemption_due, validate_replay_amount,
    validate_sale_for_redemption, validate_top_up_amount, validate_unfreeze_status,
};
use rusqlite::{Transaction, TransactionBehavior, params};

use crate::error::CoreError;
use crate::gift_card::{
    GiftCard, GiftCardFilter, GiftCardTransaction, GiftCardWithTransactions, IssueGiftCardInput,
    RedeemGiftCardResult,
};

use super::Store;

/// Map a pure gift-card refusal onto the core error it has always
/// surfaced as — same variant, same field, same message.
impl From<GiftCardRefusal> for CoreError {
    fn from(refusal: GiftCardRefusal) -> Self {
        match refusal {
            GiftCardRefusal::Validation { field, message } => Self::Validation { field, message },
            GiftCardRefusal::CurrencyMismatch(card, caller) => Self::CurrencyMismatch(card, caller),
            GiftCardRefusal::MoneyOverflow {
                left,
                right,
                currency,
            } => Self::MoneyOverflow {
                left,
                right,
                currency,
            },
        }
    }
}

/// Map a `gift_cards` row — in the column order every lookup in this module
/// selects — to a [`GiftCard`].
fn gift_card_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<GiftCard> {
    Ok(GiftCard {
        id: row.get("id")?,
        card_number: row.get("card_number")?,
        initial_balance_minor: row.get("initial_balance_minor")?,
        current_balance_minor: row.get("current_balance_minor")?,
        currency: row.get("currency")?,
        status: row.get("status")?,
        issued_to: row.get("issued_to")?,
        issue_date: row.get("issue_date")?,
        expiry_date: row.get("expiry_date")?,
        created_by: row.get("created_by")?,
        updated_at: row.get("updated_at")?,
    })
}

impl Store<'_> {
    /// Issue a new gift card and record the initial issue transaction.
    pub fn issue_gift_card(
        &self,
        input: IssueGiftCardInput,
    ) -> Result<GiftCardWithTransactions, CoreError> {
        let currency = validate_issue_input(&input)?;

        let id = uuid::Uuid::now_v7().to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let issued_to = input.issued_to.unwrap_or_default();
        let amount = input.initial_amount_minor;

        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;

        // Create the gift card.
        tx.execute(
            "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor,
             currency, status, issued_to, issue_date, expiry_date, created_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, ?7, ?8, ?9, ?10)",
            params![
                id,
                input.card_number.trim(),
                amount,
                amount,
                currency,
                issued_to,
                now,
                input.expiry_date,
                input.created_by,
                now,
            ],
        )?;

        // Record the issue transaction.
        let txn_id = uuid::Uuid::now_v7().to_string();
        tx.execute(
            "INSERT INTO gift_card_transactions (id, gift_card_id, sale_id, txn_type, amount_minor,
             balance_after_minor, notes, created_at)
             VALUES (?1, ?2, NULL, 'issue', ?3, ?4, ?5, ?6)",
            params![
                txn_id,
                id,
                amount,
                amount,
                issue_ledger_note(&input.card_number, amount, &currency),
                now,
            ],
        )?;

        tx.commit()?;

        // RUST-07: recoverable — a lookup after commit should succeed, but a
        // concurrent deletion could race ahead of this read. Surface NotFound
        // instead of panicking on the `Option`.
        let card = self
            .get_gift_card_by_raw_id(&id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "gift_card",
                id: id.clone(),
            })?;
        Ok(GiftCardWithTransactions {
            transactions: vec![GiftCardTransaction {
                id: txn_id,
                gift_card_id: id,
                sale_id: None,
                txn_type: "issue".into(),
                amount_minor: amount,
                balance_after_minor: amount,
                notes: format!("Issued gift card {}", input.card_number.trim()),
                created_at: now,
            }],
            card,
        })
    }

    /// Look up a gift card by card number or id.
    pub fn get_gift_card(&self, card_number_or_id: &str) -> Result<Option<GiftCard>, CoreError> {
        // Try id first, then card_number.
        let mut stmt = self.conn.prepare(
            "SELECT id, card_number, initial_balance_minor, current_balance_minor,
             currency, status, issued_to, issue_date, expiry_date, created_by, updated_at
             FROM gift_cards WHERE id = ?1 OR card_number = ?1",
        )?;

        let result = stmt.query_row(params![card_number_or_id], gift_card_from_row);

        match result {
            Ok(card) => Ok(Some(card)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn get_gift_card_by_raw_id(&self, id: &str) -> Result<Option<GiftCard>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, card_number, initial_balance_minor, current_balance_minor,
             currency, status, issued_to, issue_date, expiry_date, created_by, updated_at
             FROM gift_cards WHERE id = ?1",
        )?;

        let result = stmt.query_row(params![id], gift_card_from_row);

        match result {
            Ok(card) => Ok(Some(card)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Look up a gift card by card number or id INSIDE the caller's transaction.
    ///
    /// The in-transaction twin of [`Store::get_gift_card`]: a redemption must
    /// read the card it is about to debit from the same transaction it debits
    /// in, or the balance the guard compares against is a read from outside the
    /// settlement.
    fn gift_card_in_tx(
        tx: &Transaction<'_>,
        card_number_or_id: &str,
    ) -> Result<Option<GiftCard>, CoreError> {
        let mut stmt = tx.prepare(
            "SELECT id, card_number, initial_balance_minor, current_balance_minor,
             currency, status, issued_to, issue_date, expiry_date, created_by, updated_at
             FROM gift_cards WHERE id = ?1 OR card_number = ?1",
        )?;
        match stmt.query_row(params![card_number_or_id], gift_card_from_row) {
            Ok(card) => Ok(Some(card)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Look up a gift card by raw id inside the caller's transaction.
    fn gift_card_by_raw_id_in_tx(
        tx: &Transaction<'_>,
        id: &str,
    ) -> Result<Option<GiftCard>, CoreError> {
        let mut stmt = tx.prepare(
            "SELECT id, card_number, initial_balance_minor, current_balance_minor,
             currency, status, issued_to, issue_date, expiry_date, created_by, updated_at
             FROM gift_cards WHERE id = ?1",
        )?;
        match stmt.query_row(params![id], gift_card_from_row) {
            Ok(card) => Ok(Some(card)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// The store this database belongs to, if it records one (ADR-82 D3).
    ///
    /// `sales.store_id` is nullable and both checkout doors leave it unset,
    /// so only a sale that carries a stamp is checked against this value.
    fn primary_store_id_in_tx(tx: &Transaction<'_>) -> Result<Option<String>, CoreError> {
        // The site unit is `locations` since migration
        // 20260906_rename_store_to_location.sql renamed `store_profiles`.
        let result = tx.query_row(
            "SELECT id FROM locations WHERE is_primary = 1
             ORDER BY created_at ASC LIMIT 1",
            [],
            |row| row.get::<_, String>(0),
        );
        match result {
            Ok(id) => Ok(Some(id)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// List gift cards with optional filters.
    pub fn list_gift_cards(
        &self,
        filter: GiftCardFilter,
    ) -> Result<Vec<GiftCardWithTransactions>, CoreError> {
        let query = gift_card_list_query(&filter);
        let mut stmt = self.conn.prepare(&query.sql)?;
        let param_values: Vec<Box<dyn rusqlite::types::ToSql>> = query
            .params
            .into_iter()
            .map(|param| match param {
                GiftCardListParam::Text(text) => Box::new(text) as Box<dyn rusqlite::types::ToSql>,
                GiftCardListParam::MinBalance(value) => {
                    Box::new(value) as Box<dyn rusqlite::types::ToSql>
                }
            })
            .collect();
        let param_refs: Vec<&dyn rusqlite::types::ToSql> = param_values
            .iter()
            .map(std::convert::AsRef::as_ref)
            .collect();
        let cards: Vec<GiftCard> = stmt
            .query_map(param_refs.as_slice(), gift_card_from_row)?
            .map(|r| Ok(r?))
            .collect::<Result<Vec<_>, CoreError>>()?;

        let mut results = Vec::new();
        for card in cards {
            let transactions = self.get_transactions_for_card(&card.id, 5)?;
            results.push(GiftCardWithTransactions { transactions, card });
        }

        Ok(results)
    }

    fn get_transactions_for_card(
        &self,
        gift_card_id: &str,
        limit: i64,
    ) -> Result<Vec<GiftCardTransaction>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, gift_card_id, sale_id, txn_type, amount_minor, balance_after_minor, notes, created_at
             FROM gift_card_transactions WHERE gift_card_id = ?1
             ORDER BY created_at DESC LIMIT ?2",
        )?;

        let rows = stmt.query_map(params![gift_card_id, limit], |row| {
            Ok(GiftCardTransaction {
                id: row.get("id")?,
                gift_card_id: row.get("gift_card_id")?,
                sale_id: row.get("sale_id")?,
                txn_type: row.get("txn_type")?,
                amount_minor: row.get("amount_minor")?,
                balance_after_minor: row.get("balance_after_minor")?,
                notes: row.get("notes")?,
                created_at: row.get("created_at")?,
            })
        })?;

        rows.map(|r| Ok(r?)).collect()
    }

    /// Get full gift card detail with transaction history.
    pub fn get_gift_card_detail(
        &self,
        card_number_or_id: &str,
    ) -> Result<Option<GiftCardWithTransactions>, CoreError> {
        let Some(card) = self.get_gift_card(card_number_or_id)? else {
            return Ok(None);
        };

        let transactions = self.get_transactions_for_card(&card.id, 50)?;

        Ok(Some(GiftCardWithTransactions { card, transactions }))
    }

    /// Get the current balance of a gift card.
    pub fn get_gift_card_balance(
        &self,
        card_number_or_id: &str,
    ) -> Result<Option<(i64, String, String)>, CoreError> {
        let Some(card) = self.get_gift_card(card_number_or_id)? else {
            return Ok(None);
        };
        Ok(Some((
            card.current_balance_minor,
            card.currency,
            card.status,
        )))
    }

    /// Redeem a gift card for a sale. Idempotent for retry — if the same
    /// `(card_id, sale_id)` pair already has a redeem transaction, returns
    /// the existing result instead of double-deducting.
    ///
    /// `currency` is the currency `amount_minor` was entered in. When supplied and it
    /// differs from the CARD's own currency the redemption is REFUSED — `amount_minor`
    /// is a denomination, not a value, so 5000 on a KWD card is 5.000 KWD and 5000 on
    /// an IDR card is Rp 5.000. Pass `None` only from a caller that cannot know it
    /// (tests); every money-writing sibling compares in its own payment door:
    /// `receivables.rs`, `payables.rs`, `refunds.rs` (named by file — the lines are
    /// refactor-sensitive, and a stale number is worse than no number).
    pub fn redeem_gift_card(
        &self,
        card_number_or_id: &str,
        amount_minor: i64,
        sale_id: &str,
        currency: Option<&str>,
    ) -> Result<RedeemGiftCardResult, CoreError> {
        self.redeem_gift_card_with_actor(
            card_number_or_id,
            amount_minor,
            sale_id,
            currency,
            "system",
        )
    }

    /// Redeem a gift card inside the CALLER's settlement transaction — the one
    /// door a balance may leave by (ADR-82 D1-D6).
    ///
    /// The card, its `gift_card_transactions` row, the sale's `payments` tender
    /// row (written by the settlement's own tender loop, in this same
    /// transaction) and the sale itself commit or roll back together, so a
    /// settlement that fails leaves the card untouched. There is no window in
    /// which stored value is debited for a sale that never completes: the
    /// rejected design — validate the standalone debit instead — kept exactly
    /// that window.
    ///
    /// The caller must already hold the write transaction its reads run under
    /// (`BEGIN IMMEDIATE`, as both checkout doors take it). SQLite is the
    /// backend these doors target: it has no `SELECT ... FOR UPDATE`, and the
    /// door's write lock plus the row-touching UPDATE below are the equivalent
    /// — a second settlement cannot interleave a read and a debit.
    ///
    /// Refused, each with its own error: a non-positive amount; an unknown,
    /// frozen or expired card; an unknown sale; a sale of another tenant or
    /// store; a sale that is not open; and an amount above the sale's amount
    /// due, which is re-derived here from the sale's own line items and the
    /// tenders already recorded — never from anything the caller supplies.
    ///
    /// Idempotency stays keyed on (card, sale): a replay returns the original
    /// transaction, and `uq_gift_card_redeem_sale` makes the pair structurally
    /// single-use. The replay is looked up BEFORE the sale checks so a replay
    /// of a sale that has since been finalized still returns its original
    /// outcome instead of "sale is closed".
    ///
    /// The debit is ONE guarded UPDATE (`... WHERE current_balance_minor >= ?`)
    /// whose affected-row count is checked: the DB re-reads the balance it is
    /// about to subtract from, so two concurrent redemptions cannot overdraw.
    pub fn redeem_gift_card_in_tx(
        tx: &Transaction<'_>,
        card_number_or_id: &str,
        amount_minor: i64,
        sale_id: &str,
        currency: Option<&str>,
        store_id: Option<&str>,
        actor: &str,
    ) -> Result<RedeemGiftCardResult, CoreError> {
        validate_redeem_amount(amount_minor)?;

        let Some(card) = Self::gift_card_in_tx(tx, card_number_or_id)? else {
            return Err(CoreError::NotFound {
                entity: "gift_card",
                id: card_number_or_id.to_owned(),
            });
        };

        validate_card_for_redemption(&card, amount_minor, currency)?;

        // Idempotency check: if we already have a redeem txn for this sale + card, return it.
        let existing = tx.query_row(
            "SELECT id, amount_minor, balance_after_minor, notes, created_at
             FROM gift_card_transactions
             WHERE gift_card_id = ?1 AND sale_id = ?2 AND txn_type = 'redeem'",
            params![card.id, sale_id],
            |row| {
                Ok(GiftCardTransaction {
                    id: row.get(0)?,
                    gift_card_id: card.id.clone(),
                    sale_id: Some(sale_id.to_owned()),
                    txn_type: "redeem".into(),
                    amount_minor: row.get(1)?,
                    balance_after_minor: row.get(2)?,
                    notes: row.get(3)?,
                    created_at: row.get(4)?,
                })
            },
        );

        // A decode/read failure is NOT "no prior redemption": reading it as
        // absence let the function redeem a second time, a fail-open on the
        // money path. Only `QueryReturnedNoRows` means absence; every other
        // error propagates. `db/loyalty.rs` `fetch_earn_txn` (the sibling
        // idempotency lookup) already draws exactly this line.
        let existing = match existing {
            Ok(txn) => Some(txn),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(e.into()),
        };

        if let Some(txn) = existing {
            // GIFT-CARD-REDEEM-AMOUNT-REPLAY-01: the replay key is (card, sale),
            // and `uq_gift_card_redeem_sale` makes that pair structurally
            // single-use — so a second redemption of a DIFFERENT amount cannot be
            // honoured. Returning the first transaction regardless told the
            // caller "redeemed" for money that was never taken off the card
            // (measured: redeem 200, then 300 on the same sale → Ok with the
            // 200 txn, balance unchanged at 800). A replay must carry the same
            // amount; anything else is a distinct intent this key cannot express.
            validate_replay_amount(txn.amount_minor, amount_minor, sale_id, &card.currency)?;
            let updated = Self::gift_card_by_raw_id_in_tx(tx, &card.id)?;
            return Ok(RedeemGiftCardResult {
                card: updated.unwrap_or(card),
                transaction: txn,
            });
        }

        // ── D3: resolve the sale under a real row lock ────────────────────
        // SQLite has no `SELECT ... FOR UPDATE`; the write lock this no-op
        // UPDATE takes on the row is the equivalent the settlement doors
        // already hold (they open `BEGIN IMMEDIATE` before their first read).
        // A missing row is an error, never a default: zero touched rows means
        // the id names no sale in this database.
        let touched = tx.execute(
            "UPDATE sales SET version = version WHERE id = ?1",
            params![sale_id],
        )?;
        if touched == 0 {
            return Err(CoreError::NotFound {
                entity: "sale",
                id: sale_id.to_owned(),
            });
        }

        let sale_row = tx.query_row(
            "SELECT status, tenant_id, store_id, total_minor,
                    COALESCE(tip_minor, 0), COALESCE(service_charge_minor, 0), currency
             FROM sales WHERE id = ?1",
            params![sale_id],
            |row| {
                Ok(SaleSettlementRow {
                    status: row.get(0)?,
                    tenant_id: row.get(1)?,
                    store_id: row.get(2)?,
                    total_minor: row.get(3)?,
                    tip_minor: row.get(4)?,
                    service_charge_minor: row.get(5)?,
                    currency: row.get(6)?,
                })
            },
        )?;

        // Store scope resolution stays here (it may need the primary-store
        // lookup); the scope verdict itself is pure.
        let resolved_store_id = if sale_row.store_id.is_some() {
            match store_id {
                Some(explicit) => Some(explicit.to_owned()),
                None => Self::primary_store_id_in_tx(tx)?,
            }
        } else {
            None
        };
        validate_sale_for_redemption(
            &sale_row,
            sale_id,
            &card.currency,
            resolved_store_id.as_deref(),
        )?;

        // ── D2: the amount due is RE-DERIVED here, never supplied ─────────
        // The ceiling comes from the sale's OWN line items: a stored total can be
        // SMALLER than the lines that produced it (discounts, promotions), so the
        // cap is the smaller of the two and a caller cannot inflate it by writing a
        // total the lines never summed to. A sale with no line rows (legacy/manual
        // rows) keeps its stored total as the ceiling — still the sale's own number,
        // never one the caller passes in.
        let (line_rows, line_sum, line_tax): (i64, i64, i64) = tx.query_row(
            "SELECT COUNT(*), COALESCE(SUM(line_minor), 0), COALESCE(SUM(tax_minor), 0)
             FROM sale_lines WHERE sale_id = ?1",
            params![sale_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let already_tendered: i64 = tx.query_row(
            "SELECT COALESCE(SUM(amount_minor), 0) FROM payments WHERE sale_id = ?1",
            params![sale_id],
            |row| row.get(0),
        )?;
        validate_redemption_due(
            amount_minor,
            &sale_row,
            sale_id,
            line_rows,
            line_sum,
            line_tax,
            already_tendered,
        )?;

        let txn_id = uuid::Uuid::now_v7().to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        // PA-01: atomic conditional UPDATE — matches the loyalty redeem
        // pattern. The DB computes `current_balance_minor - amount_minor`,
        // so a concurrent redeem (different sale, same card) that started
        // between the read and this write will see the updated balance and
        // the `>= amount_minor` guard will fail, rolling back.
        // This prevents the lost-update race that the unconditional
        // `SET current_balance_minor = <stale value>` would allow.
        let changed = tx.execute(
            "UPDATE gift_cards SET
                current_balance_minor = current_balance_minor - ?1,
                updated_at = ?2
             WHERE id = ?3 AND current_balance_minor >= ?1",
            params![amount_minor, now, card.id],
        )?;
        if changed != 1 {
            // The caller owns this transaction and must roll it back; every
            // settlement door propagates this error out of its own `?`, which
            // drops the transaction (rusqlite's Drop rolls back). Nothing was
            // written here — a zero-row guard means the balance moved.
            return Err(CoreError::Validation {
                field: "current_balance_minor",
                message: "gift card balance changed during redemption — try again".into(),
            });
        }

        // Re-read the balance inside the transaction so the ledger row's
        // `balance_after_minor` reflects the true post-deduction value even
        // under concurrent redemptions (a value computed before the txn
        // could be stale).
        let balance_after: i64 = tx.query_row(
            "SELECT current_balance_minor FROM gift_cards WHERE id = ?1",
            params![card.id],
            |row| row.get(0),
        )?;

        tx.execute(
            "INSERT INTO gift_card_transactions (id, gift_card_id, sale_id, txn_type, amount_minor,
             balance_after_minor, notes, created_at)
             VALUES (?1, ?2, ?3, 'redeem', ?4, ?5, ?6, ?7)",
            params![
                txn_id,
                card.id,
                sale_id,
                -amount_minor,
                balance_after,
                redeem_ledger_note(amount_minor, &card.currency, sale_id),
                now,
            ],
        )?;

        // If balance is zero, auto-set status to redeemed.
        if balance_after == 0 {
            tx.execute(
                "UPDATE gift_cards SET status = 'redeemed' WHERE id = ?1",
                params![card.id],
            )?;
        }

        let audit = crate::AuditEntry::new(
            actor,
            "gift_card.redeem",
            Some("gift_card"),
            Some(card.id.clone()),
            Some(
                serde_json::json!({
                    "gift_card_id": card.id,
                    "card_number": card.card_number,
                    "sale_id": sale_id,
                    "amount_minor": amount_minor,
                    "balance_after_minor": balance_after,
                    "currency": card.currency,
                })
                .to_string(),
            ),
            "success",
        );
        Self::log_audit_in_tx(tx, &audit)?;

        // No commit here: the settlement transaction this runs inside owns the
        // commit boundary (ADR-82 D1).
        let updated_card =
            Self::gift_card_by_raw_id_in_tx(tx, &card.id)?.ok_or_else(|| CoreError::NotFound {
                entity: "gift_card",
                id: card.id.clone(),
            })?;

        Ok(RedeemGiftCardResult {
            card: updated_card,
            transaction: GiftCardTransaction {
                id: txn_id,
                gift_card_id: card.id,
                sale_id: Some(sale_id.to_owned()),
                txn_type: "redeem".into(),
                amount_minor: -amount_minor,
                balance_after_minor: balance_after,
                notes: redeem_ledger_note(amount_minor, &card.currency, sale_id),
                created_at: now,
            },
        })
    }

    /// Redeem a gift card — the LEGACY standalone lane, which now REFUSES.
    ///
    /// ADR-82 D6: a gift card is a TENDER, and the balance may only leave the
    /// card inside the sale's own settlement transaction, where the amount due
    /// is re-derived and the card's ledger row commits with the sale (see
    /// [`Store::redeem_gift_card_in_tx`]). This lane has no settlement to join:
    /// it would debit a card against a sale id nothing checked, and a settlement
    /// that failed afterwards would leave stored value burnt for a sale that
    /// never happened — the window ADR-82 rejects.
    ///
    /// The function stays so its call sites (the bridge command, the desktop
    /// shims) keep compiling, and so the refusal is ONE error they all surface:
    /// tender the card at checkout instead.
    pub fn redeem_gift_card_with_actor(
        &self,
        card_number_or_id: &str,
        amount_minor: i64,
        sale_id: &str,
        currency: Option<&str>,
        actor: &str,
    ) -> Result<RedeemGiftCardResult, CoreError> {
        let _ = (card_number_or_id, amount_minor, sale_id, currency, actor);
        Err(standalone_redemption_refusal().into())
    }

    /// Top up a gift card with additional funds.
    /// `currency` is the currency `amount_minor` was entered in; when supplied and it
    /// differs from the CARD's currency the top-up is REFUSED, for the same reason given
    /// on `redeem_gift_card` — a bare minor-unit integer means different money on a
    /// 0-exponent currency than on a 3-exponent one.
    pub fn top_up_gift_card(
        &self,
        card_number_or_id: &str,
        amount_minor: i64,
        currency: Option<&str>,
    ) -> Result<GiftCardWithTransactions, CoreError> {
        validate_top_up_amount(amount_minor)?;

        let Some(card) = self.get_gift_card(card_number_or_id)? else {
            return Err(CoreError::NotFound {
                entity: "gift_card",
                id: card_number_or_id.to_owned(),
            });
        };

        validate_card_for_top_up(&card, currency)?;

        let txn_id = uuid::Uuid::now_v7().to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        let tx = self.conn.unchecked_transaction()?;

        // If frozen, reactivate.
        if card.status == "frozen" {
            tx.execute(
                "UPDATE gift_cards SET status = 'active' WHERE id = ?1",
                params![card.id],
            )?;
        }

        // PA-01: atomic conditional UPDATE (same pattern as redeem). The DB
        // computes the new balance, so a concurrent redeem/top-up that
        // started between the read and this write cannot be lost. The
        // `<= i64::MAX - amount` guard rejects overflow.
        let changed = tx.execute(
            "UPDATE gift_cards SET
                current_balance_minor = current_balance_minor + ?1,
                updated_at = ?2
             WHERE id = ?3 AND current_balance_minor <= ?4",
            params![amount_minor, now, card.id, i64::MAX - amount_minor],
        )?;
        if changed != 1 {
            tx.rollback()?;
            return Err(CoreError::Validation {
                field: "current_balance_minor",
                message: "gift card balance overflow on top-up — try again".into(),
            });
        }

        // Re-read the balance inside the transaction so the ledger row's
        // `balance_after_minor` reflects the true post-addition value.
        let balance_after: i64 = tx.query_row(
            "SELECT current_balance_minor FROM gift_cards WHERE id = ?1",
            params![card.id],
            |row| row.get(0),
        )?;

        tx.execute(
            "INSERT INTO gift_card_transactions (id, gift_card_id, sale_id, txn_type, amount_minor,
             balance_after_minor, notes, created_at)
             VALUES (?1, ?2, NULL, 'topup', ?3, ?4, ?5, ?6)",
            params![
                txn_id,
                card.id,
                amount_minor,
                balance_after,
                top_up_ledger_note(amount_minor, &card.currency, &card.card_number),
                now,
            ],
        )?;

        tx.commit()?;

        let updated_card =
            self.get_gift_card_by_raw_id(&card.id)?
                .ok_or_else(|| CoreError::NotFound {
                    entity: "gift_card",
                    id: card.id.clone(),
                })?;
        let transactions = self.get_transactions_for_card(&card.id, 5)?;

        Ok(GiftCardWithTransactions {
            card: updated_card,
            transactions,
        })
    }

    /// Freeze a gift card (prevent further redemptions).
    ///
    /// C18: the transition is a compare-and-set, not a blind write. The status
    /// the card carries is read first (`Self::get_gift_card`) and the guarded
    /// UPDATE carries it as a predicate, so a competing writer that commits in
    /// between makes the predicate match zero rows and this call is refused
    /// instead of overwriting the winner. That matters because `status` gates
    /// redemption of a stored-value row: the unguarded write could relabel a
    /// card the winner had just exhausted to `redeemed` as `frozen`, leaving a
    /// money-bearing row in a state no writer intended.
    ///
    /// The status is read OUTSIDE the transaction on purpose (the
    /// `update_po_status` / `void_sale` shape, ADR #6) — reading it inside
    /// would just observe the winner's value and then overwrite it, which is
    /// the lost update this guard exists to prevent.
    ///
    /// # Errors
    ///
    /// `CoreError::NotFound` when no card carries `card_number_or_id`, and
    /// `CoreError::Validation { field: "status" }` for a card that is not
    /// `active` — whether that was true at the read or became true before the
    /// write landed.
    pub fn freeze_gift_card(&self, card_number_or_id: &str) -> Result<GiftCard, CoreError> {
        let Some(card) = self.get_gift_card(card_number_or_id)? else {
            return Err(CoreError::NotFound {
                entity: "gift_card",
                id: card_number_or_id.to_owned(),
            });
        };

        validate_freeze_status(&card.status)?;

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE gift_cards SET status = 'frozen', updated_at = ?1
             WHERE id = ?2 AND status = 'active'",
            params![now, card.id],
        )?;
        if changed != 1 {
            tx.rollback()?;
            return Err(CoreError::Validation {
                field: "status",
                message: "gift card status changed during freeze — try again".into(),
            });
        }
        tx.commit()?;

        self.get_gift_card_by_raw_id(&card.id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "gift_card",
                id: card.id,
            })
    }

    /// Unfreeze a gift card (re-enable redemptions).
    ///
    /// C18: same compare-and-set as [`Self::freeze_gift_card`], in the other
    /// direction. A rival writer that moved the card off `frozen` between the
    /// read and this write makes the guarded UPDATE match zero rows, so the
    /// rival's state survives and this call is refused rather than silently
    /// reopening a card the winner had already consumed.
    ///
    /// The status is read outside the transaction for the same reason as the
    /// freeze path — an in-transaction read would observe the winner and then
    /// overwrite it.
    ///
    /// # Errors
    ///
    /// `CoreError::NotFound` when no card carries `card_number_or_id`, and
    /// `CoreError::Validation { field: "status" }` for a card that is not
    /// `frozen` — whether that was true at the read or became true before the
    /// write landed.
    pub fn unfreeze_gift_card(&self, card_number_or_id: &str) -> Result<GiftCard, CoreError> {
        let Some(card) = self.get_gift_card(card_number_or_id)? else {
            return Err(CoreError::NotFound {
                entity: "gift_card",
                id: card_number_or_id.to_owned(),
            });
        };

        validate_unfreeze_status(&card.status)?;

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE gift_cards SET status = 'active', updated_at = ?1
             WHERE id = ?2 AND status = 'frozen'",
            params![now, card.id],
        )?;
        if changed != 1 {
            tx.rollback()?;
            return Err(CoreError::Validation {
                field: "status",
                message: "gift card status changed during unfreeze — try again".into(),
            });
        }
        tx.commit()?;

        self.get_gift_card_by_raw_id(&card.id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "gift_card",
                id: card.id,
            })
    }
}

#[cfg(test)]
#[path = "gift_cards_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "gift_cards_dynamic_where_tests.rs"]
mod dynamic_where_tests;
