//! Posted account history: ledger rows and running statements per account.
//!
//! Statements derive the account's normal direction from its class, so assets,
//! cost of goods sold, and expenses increase on debits while liabilities,
//! equity, and revenue increase on credits. Running balances use checked
//! arithmetic and the query returns rows in posting order.

use rusqlite::{Connection, OptionalExtension, params};

use crate::ledger::EntryDirection;
use crate::ledger_store::LedgerStoreError;

/// One posted line in an account's journal history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountLedgerRow {
    /// Journal identifier.
    pub journal_id: String,
    /// Journal posting timestamp.
    pub posted_at: String,
    /// Source event kind.
    pub source_type: String,
    /// Source event identifier.
    pub source_id: String,
    /// Journal description.
    pub description: String,
    /// Debit or credit direction.
    pub direction: EntryDirection,
    /// Posted amount in minor units.
    pub amount_minor: i64,
    /// Posting currency.
    pub currency: String,
}

/// Query one tenant's posted account activity in deterministic order.
pub fn account_ledger(
    conn: &Connection,
    tenant_id: &str,
    account_id: &str,
    currency: &str,
) -> Result<Vec<AccountLedgerRow>, LedgerStoreError> {
    let mut statement = conn.prepare(
        "SELECT j.id, j.posted_at, j.source_type, j.source_id, j.description,
                l.direction, l.amount_minor, l.currency
         FROM ledger_lines l
         JOIN ledger_journals j ON j.id = l.journal_id
         JOIN ledger_accounts a ON a.id = l.account_id AND a.tenant_id = j.tenant_id AND a.currency = l.currency
         WHERE j.tenant_id = ?1
           AND l.account_id = ?2 AND j.currency = ?3 AND l.currency = ?3
         ORDER BY j.posted_at, j.id, l.id",
    )?;
    let rows = statement.query_map(params![tenant_id, account_id, currency.trim()], |row| {
        let direction: String = row.get(5)?;
        let direction = match direction.as_str() {
            "debit" => EntryDirection::Debit,
            "credit" => EntryDirection::Credit,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        Ok(AccountLedgerRow {
            journal_id: row.get(0)?,
            posted_at: row.get(1)?,
            source_type: row.get(2)?,
            source_id: row.get(3)?,
            description: row.get(4)?,
            direction,
            amount_minor: row.get(6)?,
            currency: row.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// One account statement line with its running normal-direction balance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStatementRow {
    /// Journal identifier.
    pub journal_id: String,
    /// Journal posting timestamp.
    pub posted_at: String,
    /// Source event kind.
    pub source_type: String,
    /// Source event identifier.
    pub source_id: String,
    /// Journal description.
    pub description: String,
    /// Debit or credit direction.
    pub direction: EntryDirection,
    /// Posted amount in minor units.
    pub amount_minor: i64,
    /// Running balance in the account's normal direction.
    pub balance_minor: i64,
    /// Posting currency.
    pub currency: String,
}

/// Query one account's statement for a half-open posting period.
/// The running balance includes only rows in the requested period.
pub fn account_statement(
    conn: &Connection,
    tenant_id: &str,
    account_id: &str,
    currency: &str,
    from_posted_at: &str,
    to_posted_at: &str,
) -> Result<Vec<AccountStatementRow>, LedgerStoreError> {
    let account_type: Option<String> = conn
        .query_row(
            "SELECT account_type FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3",
            params![account_id, tenant_id, currency.trim()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(account_type) = account_type else {
        return Ok(Vec::new());
    };
    let debit_normal = matches!(
        account_type.as_str(),
        "asset" | "cost_of_goods_sold" | "expense"
    );
    let mut statement = conn.prepare(
        "SELECT j.id, j.posted_at, j.source_type, j.source_id, j.description,
                l.direction, l.amount_minor, l.currency
         FROM ledger_lines l
         JOIN ledger_journals j ON j.id = l.journal_id
         WHERE j.tenant_id = ?1 AND j.currency = ?4
           AND l.account_id = ?2 AND l.currency = ?4
           AND j.posted_at >= ?5 AND j.posted_at < ?6
         ORDER BY j.posted_at, j.id, l.id",
    )?;
    let rows = statement.query_map(
        params![
            tenant_id,
            account_id,
            currency.trim(),
            currency.trim(),
            from_posted_at,
            to_posted_at
        ],
        |row| {
            let direction: String = row.get(5)?;
            let direction = match direction.as_str() {
                "debit" => EntryDirection::Debit,
                "credit" => EntryDirection::Credit,
                _ => return Err(rusqlite::Error::InvalidQuery),
            };
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                direction,
                row.get::<_, i64>(6)?,
                row.get::<_, String>(7)?,
            ))
        },
    )?;
    let mut balance_minor = 0_i64;
    let mut result = Vec::new();
    for row in rows {
        let (
            journal_id,
            posted_at,
            source_type,
            source_id,
            description,
            direction,
            amount_minor,
            row_currency,
        ) = row?;
        let increases_normal = matches!(direction, EntryDirection::Debit) == debit_normal;
        let change = if increases_normal {
            amount_minor
        } else {
            -amount_minor
        };
        balance_minor =
            balance_minor
                .checked_add(change)
                .ok_or_else(|| LedgerStoreError::BalanceOverflow {
                    account_id: account_id.to_owned(),
                    journal_id: journal_id.clone(),
                })?;
        result.push(AccountStatementRow {
            journal_id,
            posted_at,
            source_type,
            source_id,
            description,
            direction,
            amount_minor,
            balance_minor,
            currency: row_currency,
        });
    }
    Ok(result)
}

/// An account statement with the balance carried in from earlier postings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStatement {
    /// Normal-direction balance immediately before the requested period.
    pub opening_balance_minor: i64,
    /// Statement rows whose running balances include the opening balance.
    pub rows: Vec<AccountStatementRow>,
}

/// Query an account statement with its pre-period opening balance.
/// The period is half-open: it includes from_posted_at and excludes to_posted_at.
pub fn account_statement_with_opening_balance(
    conn: &Connection,
    tenant_id: &str,
    account_id: &str,
    currency: &str,
    from_posted_at: &str,
    to_posted_at: &str,
) -> Result<AccountStatement, LedgerStoreError> {
    let opening_rows =
        account_statement(conn, tenant_id, account_id, currency, "", from_posted_at)?;
    let opening_balance_minor = opening_rows.last().map_or(0, |row| row.balance_minor);
    let mut rows = account_statement(
        conn,
        tenant_id,
        account_id,
        currency,
        from_posted_at,
        to_posted_at,
    )?;
    for row in &mut rows {
        row.balance_minor = opening_balance_minor
            .checked_add(row.balance_minor)
            .ok_or_else(|| LedgerStoreError::BalanceOverflow {
                account_id: account_id.to_owned(),
                journal_id: row.journal_id.clone(),
            })?;
    }
    Ok(AccountStatement {
        opening_balance_minor,
        rows,
    })
}
