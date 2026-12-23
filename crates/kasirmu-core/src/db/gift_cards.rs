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

use rusqlite::{Transaction, TransactionBehavior, params};

use crate::error::CoreError;
use crate::gift_card::{
    GiftCard, GiftCardFilter, GiftCardTransaction, GiftCardWithTransactions, IssueGiftCardInput,
    RedeemGiftCardResult,
};
use crate::{Currency, format_minor};

use super::Store;

/// Parse a stored currency code for `format_minor`, falling back to USD
/// (exp 2) if the code is somehow malformed — transaction notes must
/// never fail to render. Mirrors `export::email_report::format_amount`.
fn parse_currency(code: &str) -> Currency {
    code.parse::<Currency>().unwrap_or(Currency(*b"USD"))
}

/// Refuse when `currency` is supplied and differs from `card_currency`.
///
/// The guard both money-writing helpers share. `amount_minor` is a DENOMINATION, not
/// a value: 5000 is Rp 5.000 on an IDR card and 5.000 KWD on a KWD one, so an amount
/// quoted in one currency must never be applied to a balance stored in another.
/// `None` means the caller could not know its currency (tests), and is allowed.
///
/// Extracted 2026-10-26 (round 254) from two identical inline blocks: the duplication
/// put `kasirmu-core` 18 production lines over its size ceiling, and one helper is one
/// place for the rule to be right.
fn refuse_currency_mismatch(currency: Option<&str>, card_currency: &str) -> Result<(), CoreError> {
    match currency {
        Some(caller_currency) if caller_currency != card_currency => Err(
            CoreError::CurrencyMismatch(card_currency.to_owned(), caller_currency.to_owned()),
        ),
        _ => Ok(()),
    }
}

/// Refuse a card whose `expiry_date` has passed.
///
/// Shared by `redeem_gift_card` and `top_up_gift_card` (GIFT-CARD-TOPUP-IGNORES-EXPIRY-01):
/// the two money paths must answer the expiry question identically, or a top-up can
/// credit a card that the redemption path will never release.
fn refuse_expired_card(expiry_date: Option<&str>) -> Result<(), CoreError> {
    if let Some(expiry) = expiry_date
        && chrono::Utc::now()
            > chrono::DateTime::parse_from_rfc3339(expiry)
                .unwrap_or(chrono::DateTime::UNIX_EPOCH.into())
    {
        return Err(CoreError::Validation {
            field: "expiry_date",
            message: "gift card has expired".into(),
        });
    }
    Ok(())
}

impl Store<'_> {
    /// Issue a new gift card and record the initial issue transaction.
    pub fn issue_gift_card(
        &self,
        input: IssueGiftCardInput,
    ) -> Result<GiftCardWithTransactions, CoreError> {
        if input.initial_amount_minor <= 0 {
            return Err(CoreError::Validation {
                field: "initial_amount_minor",
                message: "initial amount must be positive".into(),
            });
        }

        if input.card_number.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "card_number",
                message: "card number is required".into(),
            });
        }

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
                input.currency,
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
                format!(
                    "Issued gift card {} with {}",
                    input.card_number.trim(),
                    format_minor(amount, parse_currency(&input.currency)),
                ),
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

        let result = stmt.query_row(params![card_number_or_id], |row| {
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
        });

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

        let result = stmt.query_row(params![id], |row| {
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
        });

        match result {
            Ok(card) => Ok(Some(card)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// List gift cards with optional filters.
    pub fn list_gift_cards(
        &self,
        filter: GiftCardFilter,
    ) -> Result<Vec<GiftCardWithTransactions>, CoreError> {
        let mut where_clauses: Vec<String> = Vec::new();
        let mut param_values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
        let mut param_idx = 1;

        if let Some(ref search) = filter.search {
            // COR-16: escape LIKE wildcards so user input with literal % or _
            // does not broaden the match (same pattern as customers.rs/audit.rs).
            let escaped = search
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let pattern = format!("%{escaped}%");
            where_clauses.push(format!(
                "(g.card_number LIKE ?{param_idx} ESCAPE '\\' OR g.issued_to LIKE ?{param_idx} ESCAPE '\\')"
            ));
            param_values.push(Box::new(pattern));
            param_idx += 1;
        }

        if let Some(ref status) = filter.status {
            where_clauses.push(format!("g.status = ?{param_idx}"));
            param_values.push(Box::new(status.clone()));
            param_idx += 1;
        }

        if let Some(ref issued_to) = filter.issued_to {
            // COR-16: same wildcard escaping as the search filter.
            let escaped = issued_to
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let pattern = format!("%{escaped}%");
            where_clauses.push(format!("g.issued_to LIKE ?{param_idx} ESCAPE '\\'"));
            param_values.push(Box::new(pattern));
            param_idx += 1;
        }

        if let Some(min_balance) = filter.min_balance {
            where_clauses.push(format!("g.current_balance_minor >= ?{param_idx}"));
            param_values.push(Box::new(min_balance));
        }

        let where_sql = if where_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_clauses.join(" AND "))
        };

        let sql = format!(
            "SELECT g.id, g.card_number, g.initial_balance_minor, g.current_balance_minor,
             g.currency, g.status, g.issued_to, g.issue_date, g.expiry_date, g.created_by, g.updated_at
             FROM gift_cards g {where_sql} ORDER BY g.updated_at DESC"
        );

        let mut stmt = self.conn.prepare(&sql)?;

        let param_refs: Vec<&dyn rusqlite::types::ToSql> = param_values
            .iter()
            .map(std::convert::AsRef::as_ref)
            .collect();
        let cards: Vec<GiftCard> = stmt
            .query_map(param_refs.as_slice(), |row| {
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
            })?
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

    /// Redeem a gift card and record who spent the stored value, in the same
    /// transaction as the deduction.
    ///
    /// `gift_card_transactions` has no actor column — it records the card, the
    /// sale, the amount and the balance after, but not the person — so a
    /// balance burned here had no attribution anywhere, while the shift close
    /// and both write-offs gained theirs through `audit_log`. Stored value is
    /// fraud-sensitive: the redemption is the event an investigation starts
    /// from.
    pub fn redeem_gift_card_with_actor(
        &self,
        card_number_or_id: &str,
        amount_minor: i64,
        sale_id: &str,
        currency: Option<&str>,
        actor: &str,
    ) -> Result<RedeemGiftCardResult, CoreError> {
        if amount_minor <= 0 {
            return Err(CoreError::Validation {
                field: "amount_minor",
                message: "redemption amount must be positive".into(),
            });
        }

        let Some(card) = self.get_gift_card(card_number_or_id)? else {
            return Err(CoreError::NotFound {
                entity: "gift_card",
                id: card_number_or_id.to_owned(),
            });
        };

        if card.status != "active" {
            return Err(CoreError::Validation {
                field: "status",
                message: format!("gift card is not active (status: {})", card.status),
            });
        }

        // Check expiry.
        refuse_expired_card(card.expiry_date.as_deref())?;

        // Placed BEFORE the balance and idempotency checks so a mismatch is reported as a
        // currency error rather than as "insufficient balance" on a card that is in fact
        // well funded in its own denomination.
        refuse_currency_mismatch(currency, &card.currency)?;

        if card.current_balance_minor < amount_minor {
            return Err(CoreError::Validation {
                field: "current_balance_minor",
                message: format!(
                    "insufficient balance: have {}, requested {}",
                    card.current_balance_minor, amount_minor
                ),
            });
        }

        // Idempotency check: if we already have a redeem txn for this sale + card, return it.
        let existing = self.conn.query_row(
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
            if -txn.amount_minor != amount_minor {
                return Err(CoreError::Validation {
                    field: "amount_minor",
                    message: format!(
                        "gift card already redeemed {} for sale {}; a second redemption of {} is not possible on the same sale",
                        format_minor(-txn.amount_minor, parse_currency(&card.currency)),
                        sale_id,
                        format_minor(amount_minor, parse_currency(&card.currency))
                    ),
                });
            }
            let updated = self.get_gift_card_by_raw_id(&card.id)?;
            return Ok(RedeemGiftCardResult {
                card: updated.unwrap_or(card),
                transaction: txn,
            });
        }

        let txn_id = uuid::Uuid::now_v7().to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        let tx = self.conn.unchecked_transaction()?;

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
            tx.rollback()?;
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
                format!(
                    "Redeemed {} on sale {}",
                    format_minor(amount_minor, parse_currency(&card.currency)),
                    sale_id
                ),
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
        Self::log_audit_in_tx(&tx, &audit)?;

        tx.commit()?;

        let updated_card =
            self.get_gift_card_by_raw_id(&card.id)?
                .ok_or_else(|| CoreError::NotFound {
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
                notes: format!(
                    "Redeemed {} on sale {}",
                    format_minor(amount_minor, parse_currency(&card.currency)),
                    sale_id
                ),
                created_at: now,
            },
        })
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
        if amount_minor <= 0 {
            return Err(CoreError::Validation {
                field: "amount_minor",
                message: "top-up amount must be positive".into(),
            });
        }

        let Some(card) = self.get_gift_card(card_number_or_id)? else {
            return Err(CoreError::NotFound {
                entity: "gift_card",
                id: card_number_or_id.to_owned(),
            });
        };

        if card.status != "active" && card.status != "frozen" {
            return Err(CoreError::Validation {
                field: "status",
                message: format!("cannot top-up card with status: {}", card.status),
            });
        }

        // GIFT-CARD-TOPUP-IGNORES-EXPIRY-01: the redemption path refuses an expired
        // card, so crediting one here would take money onto a balance that path will
        // never release. Same check, same field, placed before the currency check for
        // the same reason the status check is.
        refuse_expired_card(card.expiry_date.as_deref())?;

        // After the status check, so a frozen card in the wrong currency still reports
        // its status rather than the currency.
        refuse_currency_mismatch(currency, &card.currency)?;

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
                format!(
                    "Top-up of {} on card {}",
                    format_minor(amount_minor, parse_currency(&card.currency)),
                    card.card_number
                ),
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

        if card.status != "active" {
            return Err(CoreError::Validation {
                field: "status",
                message: format!("cannot freeze card with status: {}", card.status),
            });
        }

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

        if card.status != "frozen" {
            return Err(CoreError::Validation {
                field: "status",
                message: format!("card is not frozen (status: {})", card.status),
            });
        }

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
