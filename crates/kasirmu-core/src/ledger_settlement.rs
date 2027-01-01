//! Configured settlement posting for sales, receivable and payable
//! settlements, and cash payouts.
//!
//! Each entry point is opt-in through its ledger account mappings: an
//! unconfigured tenant posts nothing and keeps legacy behaviour, while a
//! configured tenant posts fail-closed inside the caller transaction.

use rusqlite::{OptionalExtension, params};

use crate::ledger::{payable_payment_journal, payout_journal, receivable_payment_journal};
use crate::ledger_mapping::{LedgerMappingError, LedgerMappingKey, resolve_ledger_account_mapping};
use crate::ledger_store::{
    LedgerStoreError, PostStatus, post_journal_in_tx, post_sale_journal_from_mappings_in_tx,
};

/// Post a sale journal when the tenant has configured ledger revenue.
///
/// Configuration is the enable switch: a tenant with no active revenue
/// mapping has not opted into the ledger, so this returns Ok(None) and the
/// sale completes exactly as before. Once a revenue mapping exists the posting
/// is fail-closed: a missing tender mapping rolls the sale back instead of
/// recording half a journal. Zero-total sales post nothing because a journal
/// needs a positive amount on every line.
///
/// # Errors
///
/// Returns [LedgerStoreError::InvalidJournal] when the resolved mappings do
/// not produce a valid balanced journal, a mapping error when a required
/// mapping is missing or inactive, or a persistence error.
pub fn post_sale_journal_if_configured_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
) -> Result<Option<PostStatus>, LedgerStoreError> {
    let (tenant_id, currency, total_minor): (String, String, i64) = tx.query_row(
        "SELECT tenant_id, currency, total_minor FROM sales WHERE id = ?1",
        [sale_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if total_minor <= 0 {
        return Ok(None);
    }
    let configured: bool = tx.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM ledger_account_mappings
             WHERE tenant_id = ?1 AND currency = ?2 AND purpose = 'revenue' AND active = 1
         )",
        params![tenant_id.trim(), currency.trim().to_ascii_uppercase()],
        |row| row.get(0),
    )?;
    if !configured {
        return Ok(None);
    }
    post_sale_journal_from_mappings_in_tx(tx, sale_id).map(Some)
}

/// One settlement row read from either payment table.
struct SettlementRow {
    tenant_id: String,
    currency: String,
    method: String,
    parent_id: String,
    amount_minor: i64,
}

fn read_settlement_row(
    tx: &rusqlite::Transaction<'_>,
    table: &str,
    parent_column: &str,
    payment_id: &str,
) -> Result<Option<SettlementRow>, LedgerStoreError> {
    let sql = format!(
        "SELECT tenant_id, currency, method, {parent_column} AS parent_id, amount_minor
         FROM {table} WHERE id = ?1"
    );
    let row = tx
        .query_row(&sql, [payment_id], |row| {
            Ok(SettlementRow {
                tenant_id: row.get(0)?,
                currency: row.get(1)?,
                method: row.get(2)?,
                parent_id: row.get(3)?,
                amount_minor: row.get(4)?,
            })
        })
        .optional()?;
    Ok(row)
}

/// Resolve the tender account for a settlement method, failing closed.
fn settlement_tender_account(
    tx: &rusqlite::Transaction<'_>,
    row: &SettlementRow,
) -> Result<String, LedgerStoreError> {
    resolve_ledger_account_mapping(
        tx,
        &row.tenant_id,
        &row.currency,
        &LedgerMappingKey::Tender(row.method.clone()),
    )
    .map_err(LedgerStoreError::Mapping)
}

/// Post the journal for one receivable collection when the store is configured.
///
/// The enable switch is the receivable control mapping: a store without one has
/// not opted into settlement accounting and this returns Ok(None). Once that
/// mapping exists the posting is fail-closed — a settlement whose method has no
/// tender mapping rolls the collection back instead of recording debt relief
/// with no cash side.
///
/// # Errors
///
/// A mapping error when the tender mapping is missing or inactive, an invalid
/// journal, or a persistence error.
pub fn post_receivable_payment_journal_if_configured_in_tx(
    tx: &rusqlite::Transaction<'_>,
    payment_id: &str,
) -> Result<Option<PostStatus>, LedgerStoreError> {
    let Some(row) = read_settlement_row(tx, "receivable_payments", "receivable_id", payment_id)?
    else {
        return Ok(None);
    };
    if row.amount_minor <= 0 {
        return Ok(None);
    }
    let receivable_account_id = match resolve_ledger_account_mapping(
        tx,
        &row.tenant_id,
        &row.currency,
        &LedgerMappingKey::ReceivableAccount,
    ) {
        Ok(account_id) => account_id,
        Err(LedgerMappingError::Missing { .. } | LedgerMappingError::AccountMismatch { .. }) => {
            return Ok(None);
        }
        Err(error) => return Err(LedgerStoreError::Mapping(error)),
    };
    let tender_account_id = settlement_tender_account(tx, &row)?;
    let journal = receivable_payment_journal(
        &row.tenant_id,
        payment_id,
        &row.parent_id,
        &row.currency,
        row.amount_minor,
        &tender_account_id,
        &receivable_account_id,
    )?;
    post_journal_in_tx(tx, &journal).map(Some)
}

/// Post the journal for one payable settlement when the store is configured.
///
/// The enable switch is the payable control mapping, and the tender mapping is
/// fail-closed once that exists, exactly as on the receivable side.
///
/// # Errors
///
/// A mapping error when the tender mapping is missing or inactive, an invalid
/// journal, or a persistence error.
pub fn post_payable_payment_journal_if_configured_in_tx(
    tx: &rusqlite::Transaction<'_>,
    payment_id: &str,
) -> Result<Option<PostStatus>, LedgerStoreError> {
    let Some(row) = read_settlement_row(tx, "payable_payments", "payable_id", payment_id)? else {
        return Ok(None);
    };
    if row.amount_minor <= 0 {
        return Ok(None);
    }
    let payable_account_id = match resolve_ledger_account_mapping(
        tx,
        &row.tenant_id,
        &row.currency,
        &LedgerMappingKey::PayableAccount,
    ) {
        Ok(account_id) => account_id,
        Err(LedgerMappingError::Missing { .. } | LedgerMappingError::AccountMismatch { .. }) => {
            return Ok(None);
        }
        Err(error) => return Err(LedgerStoreError::Mapping(error)),
    };
    let tender_account_id = settlement_tender_account(tx, &row)?;
    let journal = payable_payment_journal(
        &row.tenant_id,
        payment_id,
        &row.parent_id,
        &row.currency,
        row.amount_minor,
        &payable_account_id,
        &tender_account_id,
    )?;
    post_journal_in_tx(tx, &journal).map(Some)
}

/// Post the two-line journal for one cash payout when the store is configured.
///
/// Payout posting is an opt-in PAIR: it runs only when both the expense and the
/// cash mapping resolve for the payout's tenant and the default currency. One
/// mapping without the other is treated as "not configured yet" rather than an
/// error, because payouts sit inside shift bookkeeping — refusing them would
/// stop a cashier from dropping cash from a drawer that has not been set up for
/// the ledger. A store that has configured both mappings always posts.
///
/// The tenant comes from the user who owns the shift, and the currency from the
/// store's default currency setting; the payout row itself carries neither.
///
/// # Errors
///
/// Returns [LedgerStoreError::InvalidJournal] when the payout amount or
/// accounts cannot form a valid balanced journal, a mapping error other than
/// "missing" when configuration is inconsistent, or a persistence error.
pub fn post_payout_journal_if_configured_in_tx(
    tx: &rusqlite::Transaction<'_>,
    payout_id: &str,
) -> Result<Option<PostStatus>, LedgerStoreError> {
    let payout: Option<(i64, String, String)> = tx
        .query_row(
            "SELECT p.amount_minor, p.reason, u.tenant_id
             FROM cash_payouts p
             JOIN shifts s ON s.id = p.shift_id
             JOIN users u ON u.id = s.user_id
             WHERE p.id = ?1",
            [payout_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((amount_minor, reason, tenant_id)) = payout else {
        return Ok(None);
    };
    if amount_minor <= 0 {
        return Ok(None);
    }
    let stored_currency: Option<String> = tx
        .query_row(
            "SELECT value FROM settings
             WHERE key IN ('currency.default', 'store.default_currency')
             ORDER BY key = 'currency.default' DESC
             LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let currency = stored_currency
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    if currency.is_empty() {
        return Ok(None);
    }
    let resolve = |key: &LedgerMappingKey| -> Result<Option<String>, LedgerStoreError> {
        match resolve_ledger_account_mapping(tx, &tenant_id, &currency, key) {
            Ok(account_id) => Ok(Some(account_id)),
            Err(
                LedgerMappingError::Missing { .. } | LedgerMappingError::AccountMismatch { .. },
            ) => Ok(None),
            Err(error) => Err(LedgerStoreError::Mapping(error)),
        }
    };
    let (Some(expense_account_id), Some(cash_account_id)) = (
        resolve(&LedgerMappingKey::PayoutExpense)?,
        resolve(&LedgerMappingKey::PayoutCash)?,
    ) else {
        return Ok(None);
    };
    let journal = payout_journal(
        &tenant_id,
        payout_id,
        &currency,
        amount_minor,
        &reason,
        &expense_account_id,
        &cash_account_id,
    )?;
    post_journal_in_tx(tx, &journal).map(Some)
}
