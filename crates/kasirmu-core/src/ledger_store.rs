//! Atomic SQLite persistence for validated general-ledger journals.
//!
//! The posting boundary validates the pure journal contract, checks that every
//! account belongs to the tenant and currency, then inserts the journal header
//! and lines in one transaction. The source key makes retries idempotent.

use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, HashSet};
use thiserror::Error;

use crate::ledger::{
    Account, EntryDirection, Journal, JournalLine, LedgerError, SaleTender, refund_journal,
    sale_journal, validate_account,
};
use crate::ledger_mapping::{LedgerMappingError, LedgerMappingKey, resolve_ledger_account_mapping};

/// Outcome of attempting to post a source journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostStatus {
    /// A new journal header and all of its lines were committed.
    Posted,
    /// The same journal identifier was already committed for this source.
    AlreadyPosted,
}

/// Errors returned by the atomic journal persistence boundary.
#[derive(Debug, Error)]
pub enum LedgerStoreError {
    /// The pure journal contract was invalid.
    #[error(transparent)]
    InvalidJournal(#[from] LedgerError),
    /// SQLite rejected a query or write.
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    /// Account mapping configuration was missing or invalid.
    #[error(transparent)]
    Mapping(#[from] LedgerMappingError),
    /// A journal line referenced no active account in its tenant and currency.
    #[error(
        "ledger account {account_id} is missing or mismatched for tenant {tenant_id} and currency {currency}"
    )]
    MissingAccount {
        /// Account identifier from the journal line.
        account_id: String,
        /// Tenant that owns the journal.
        tenant_id: String,
        /// Currency required by the journal line.
        currency: String,
    },
    /// An account identifier is already owned by another tenant.
    #[error("ledger account {account_id} already belongs to tenant {existing_tenant_id}")]
    ConflictingAccountTenant {
        /// Reused account identifier.
        account_id: String,
        /// Tenant that already owns the identifier.
        existing_tenant_id: String,
    },
    /// An account code is already used by another account in the tenant.
    #[error(
        "ledger account code {code} already belongs to account {existing_id} for tenant {tenant_id}"
    )]
    ConflictingAccountCode {
        /// Tenant that owns the code.
        tenant_id: String,
        /// Duplicate account code.
        code: String,
        /// Existing account identifier.
        existing_id: String,
    },
    /// A source key was already used by a different journal identifier.
    #[error("ledger source {source_type}/{source_id} already belongs to journal {existing_id}")]
    ConflictingSource {
        /// Source event kind.
        source_type: String,
        /// Source event identifier.
        source_id: String,
        /// Existing journal identifier.
        existing_id: String,
    },
    /// A journal identifier was already committed for another source event.
    #[error(
        "ledger journal {journal_id} already belongs to source {existing_source_type}/{existing_source_id}"
    )]
    ConflictingJournal {
        /// Reused journal identifier.
        journal_id: String,
        /// Source event kind already stored on the journal.
        existing_source_type: String,
        /// Source event identifier already stored on the journal.
        existing_source_id: String,
    },
    /// A journal identifier was already committed by another tenant.
    #[error("ledger journal {journal_id} already belongs to tenant {existing_tenant_id}")]
    ConflictingJournalTenant {
        /// Reused journal identifier.
        journal_id: String,
        /// Tenant that already owns the journal identifier.
        existing_tenant_id: String,
    },
    /// A persisted journal header currency disagreed with its lines.
    #[error(
        "ledger journal {journal_id} header currency {header_currency} differs from line currency {line_currency}"
    )]
    JournalCurrencyMismatch {
        /// Journal identifier with inconsistent currency metadata.
        journal_id: String,
        /// Currency stored on the journal header.
        header_currency: String,
        /// Currency stored on the first journal line.
        line_currency: String,
    },
    /// A persisted journal line referenced an account outside its tenant and currency.
    #[error(
        "ledger journal {journal_id} line account {account_id} is mismatched for tenant {tenant_id} and currency {currency}"
    )]
    JournalAccountMismatch {
        /// Journal identifier containing the inconsistent line.
        journal_id: String,
        /// Account identifier from the journal line.
        account_id: String,
        /// Tenant that owns the journal.
        tenant_id: String,
        /// Currency required by the journal line.
        currency: String,
    },
    /// A retry reused a journal identity with different immutable content.
    #[error("ledger journal {journal_id} payload differs from the committed journal")]
    JournalPayloadMismatch {
        /// Journal identifier whose payload changed.
        journal_id: String,
    },
    /// A running account balance exceeded the representable minor-unit range.
    #[error("ledger account {account_id} balance overflow while reading journal {journal_id}")]
    BalanceOverflow {
        /// Account whose running balance overflowed.
        account_id: String,
        /// Journal that caused the overflow.
        journal_id: String,
    },
    /// Updating an account parent would create a hierarchy cycle.
    #[error(
        "ledger account {account_id} cannot be a descendant of itself through parent {parent_id}"
    )]
    AccountHierarchyCycle {
        /// Account being updated.
        account_id: String,
        /// Candidate parent that reaches the account.
        parent_id: String,
    },
    /// A financial report total exceeded the representable minor-unit range.
    #[error("ledger {report} total {field} overflow")]
    ReportOverflow {
        /// Report whose total overflowed.
        report: &'static str,
        /// Total field that overflowed.
        field: &'static str,
    },
}

/// Validate and atomically create one chart-of-accounts entry.
/// Parent accounts must share the tenant and currency; duplicate codes fail atomically.
pub fn create_account(conn: &Connection, account: &Account) -> Result<(), LedgerStoreError> {
    validate_account(account).map_err(LedgerStoreError::InvalidJournal)?;
    let tx = conn.unchecked_transaction()?;
    let existing_identity: Option<(String, String)> = tx
        .query_row(
            "SELECT id, tenant_id FROM ledger_accounts WHERE id = ?1",
            [account.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((account_id, existing_tenant_id)) = existing_identity {
        return Err(LedgerStoreError::ConflictingAccountTenant {
            account_id,
            existing_tenant_id,
        });
    }
    let existing_account: Option<String> = tx
        .query_row(
            "SELECT id FROM ledger_accounts WHERE tenant_id = ?1 AND code = ?2",
            params![account.tenant_id, account.code],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(existing_id) = existing_account {
        return Err(LedgerStoreError::ConflictingAccountCode {
            tenant_id: account.tenant_id.clone(),
            code: account.code.clone(),
            existing_id,
        });
    }
    if let Some(parent_id) = &account.parent_id {
        let matches: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3)",
            params![parent_id, account.tenant_id, account.currency.trim()], |row| row.get(0),
        )?;
        if !matches {
            return Err(LedgerStoreError::MissingAccount {
                account_id: parent_id.clone(),
                tenant_id: account.tenant_id.clone(),
                currency: account.currency.clone(),
            });
        }
    }
    tx.execute("INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency, parent_id, active) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)", params![account.id, account.tenant_id, account.code, account.name, account.account_type.as_str(), account.currency.trim(), account.parent_id, account.active])?;
    tx.commit()?;
    Ok(())
}

/// Change an account's optional parent within its tenant and currency.
/// The update rejects missing parents and cycles, and returns false when the account is absent.
pub fn set_account_parent(
    conn: &Connection,
    tenant_id: &str,
    account_id: &str,
    parent_id: Option<&str>,
) -> Result<bool, LedgerStoreError> {
    let tx = conn.unchecked_transaction()?;
    let currency: Option<String> = tx
        .query_row(
            "SELECT currency FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2",
            params![account_id, tenant_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(currency) = currency else {
        tx.commit()?;
        return Ok(false);
    };

    if let Some(candidate_parent) = parent_id {
        let parent_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3)",
            params![candidate_parent, tenant_id, currency],
            |row| row.get(0),
        )?;
        if !parent_exists {
            return Err(LedgerStoreError::MissingAccount {
                account_id: candidate_parent.to_owned(),
                tenant_id: tenant_id.to_owned(),
                currency,
            });
        }

        let mut visited = HashSet::new();
        let mut ancestor = Some(candidate_parent.to_owned());
        while let Some(ancestor_id) = ancestor {
            if ancestor_id == account_id || !visited.insert(ancestor_id.clone()) {
                return Err(LedgerStoreError::AccountHierarchyCycle {
                    account_id: account_id.to_owned(),
                    parent_id: candidate_parent.to_owned(),
                });
            }
            ancestor = tx
                .query_row(
                    "SELECT parent_id FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3",
                    params![ancestor_id, tenant_id, currency],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
        }
    }

    let changed = tx.execute(
        "UPDATE ledger_accounts SET parent_id = ?1, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?2 AND tenant_id = ?3",
        params![parent_id, account_id, tenant_id],
    )?;
    tx.commit()?;
    Ok(changed == 1)
}

/// Change whether an account may receive new postings.
/// The account remains in the chart and its historical lines remain readable.
pub fn set_account_active(
    conn: &Connection,
    tenant_id: &str,
    account_id: &str,
    active: bool,
) -> Result<bool, LedgerStoreError> {
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE ledger_accounts SET active = ?1, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?2 AND tenant_id = ?3",
        params![active, account_id, tenant_id],
    )?;
    tx.commit()?;
    Ok(changed == 1)
}

/// Load one committed journal and its lines in insertion order.
pub fn load_journal(
    conn: &Connection,
    journal_id: &str,
) -> Result<Option<Journal>, LedgerStoreError> {
    let header = conn.query_row(
        "SELECT id, tenant_id, source_type, source_id, description, currency FROM ledger_journals WHERE id = ?1",
        [journal_id],
        |row| Ok((
            row.get::<_, String>(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get::<_, String>(5)?,
        )),
    ).optional()?;
    let Some((id, tenant_id, source_type, source_id, description, header_currency)) = header else {
        return Ok(None);
    };
    let mut lines = Vec::new();
    let mut statement = conn.prepare(
        "SELECT account_id, direction, amount_minor, currency FROM ledger_lines WHERE journal_id = ?1 ORDER BY rowid",
    )?;
    let rows = statement.query_map([journal_id], |row| {
        let direction: String = row.get(1)?;
        let direction = match direction.as_str() {
            "debit" => EntryDirection::Debit,
            "credit" => EntryDirection::Credit,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        Ok(JournalLine {
            account_id: row.get(0)?,
            direction,
            amount_minor: row.get(2)?,
            currency: row.get(3)?,
        })
    })?;
    for row in rows {
        lines.push(row?);
    }
    let journal = Journal {
        id,
        tenant_id,
        source_type,
        source_id,
        description,
        lines,
    };
    journal.validate()?;
    for line in &journal.lines {
        let account_matches: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3)",
            params![line.account_id, journal.tenant_id, line.currency.trim()],
            |row| row.get(0),
        )?;
        if !account_matches {
            return Err(LedgerStoreError::JournalAccountMismatch {
                journal_id: journal.id.clone(),
                account_id: line.account_id.clone(),
                tenant_id: journal.tenant_id.clone(),
                currency: line.currency.clone(),
            });
        }
    }
    let line_currency = journal.lines[0].currency.trim();
    if header_currency.trim() != line_currency {
        return Err(LedgerStoreError::JournalCurrencyMismatch {
            journal_id: journal.id,
            header_currency,
            line_currency: line_currency.to_owned(),
        });
    }
    Ok(Some(journal))
}

/// Load a journal, reverse every line, and post the reversal atomically.
pub fn post_reversal(
    conn: &Connection,
    original_id: &str,
    id: String,
    source_type: String,
    source_id: String,
    description: String,
) -> Result<PostStatus, LedgerStoreError> {
    let original = load_journal(conn, original_id)?
        .ok_or_else(|| LedgerStoreError::Database(rusqlite::Error::QueryReturnedNoRows))?;
    let reversal = original.reversal(id, source_type, source_id, description)?;
    post_journal(conn, &reversal)
}

/// Per-account debit and credit totals for one tenant and currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrialBalanceRow {
    /// Account identifier.
    pub account_id: String,
    /// Human-facing account code.
    pub account_code: String,
    /// Account display name.
    pub account_name: String,
    /// Currency of the totals.
    pub currency: String,
    /// Total debit amount in minor units.
    pub debit_minor: i64,
    /// Total credit amount in minor units.
    pub credit_minor: i64,
}

/// Query deterministic per-account debit and credit totals.
pub fn trial_balance(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
) -> Result<Vec<TrialBalanceRow>, LedgerStoreError> {
    let mut statement = conn.prepare(
        "SELECT a.id, a.code, a.name, l.currency, l.direction, l.amount_minor
         FROM ledger_lines l
         JOIN ledger_journals j ON j.id = l.journal_id
         JOIN ledger_accounts a ON a.id = l.account_id AND a.tenant_id = j.tenant_id AND a.currency = l.currency
         WHERE j.tenant_id = ?1 AND j.currency = ?2 AND l.currency = ?2
         ORDER BY a.code, a.id, l.id",
    )?;
    let mapped = statement.query_map(params![tenant_id, currency.trim()], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, i64>(5)?,
        ))
    })?;
    let mut result: Vec<TrialBalanceRow> = Vec::new();
    for row in mapped {
        let (account_id, account_code, account_name, row_currency, direction, amount_minor) = row?;
        let Some(existing) = result.iter_mut().find(|item| item.account_id == account_id) else {
            result.push(TrialBalanceRow {
                account_id,
                account_code,
                account_name,
                currency: row_currency,
                debit_minor: if direction == "debit" {
                    amount_minor
                } else {
                    0
                },
                credit_minor: if direction == "credit" {
                    amount_minor
                } else {
                    0
                },
            });
            continue;
        };
        match direction.as_str() {
            "debit" => {
                existing.debit_minor = existing.debit_minor.checked_add(amount_minor).ok_or(
                    LedgerStoreError::ReportOverflow {
                        report: "trial_balance",
                        field: "debit_minor",
                    },
                )?;
            }
            "credit" => {
                existing.credit_minor = existing.credit_minor.checked_add(amount_minor).ok_or(
                    LedgerStoreError::ReportOverflow {
                        report: "trial_balance",
                        field: "credit_minor",
                    },
                )?;
            }
            _ => return Err(LedgerStoreError::Database(rusqlite::Error::InvalidQuery)),
        }
    }
    Ok(result)
}

/// A signed balance for one chart-of-accounts entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountBalanceRow {
    /// Account identifier.
    pub account_id: String,
    /// Human-facing account code.
    pub account_code: String,
    /// Account display name.
    pub account_name: String,
    /// Accounting class.
    pub account_type: crate::ledger::AccountType,
    /// Balance currency.
    pub currency: String,
    /// Balance in the account's normal direction, in minor units.
    pub balance_minor: i64,
}

/// Query signed account balances for one tenant and currency.
/// Balances use the account class's normal direction and include zero-activity accounts.
pub fn account_balances(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
) -> Result<Vec<AccountBalanceRow>, LedgerStoreError> {
    let mut statement = conn.prepare(
        "SELECT a.id, a.code, a.name, a.account_type, a.currency,
                l.direction, l.amount_minor
         FROM ledger_accounts a
         LEFT JOIN (
             SELECT l.id, l.account_id, l.direction, l.amount_minor, l.currency
             FROM ledger_lines l
             JOIN ledger_journals j ON j.id = l.journal_id
             WHERE j.tenant_id = ?1 AND j.currency = ?2 AND l.currency = ?2
         ) l ON l.account_id = a.id AND l.currency = a.currency
         WHERE a.tenant_id = ?1 AND a.currency = ?2
         ORDER BY a.code, a.id, l.id",
    )?;
    let mapped = statement.query_map(params![tenant_id, currency.trim()], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<i64>>(6)?,
        ))
    })?;
    let mut result: Vec<AccountBalanceRow> = Vec::new();
    for row in mapped {
        let (account_id, account_code, account_name, account_type, row_currency, direction, amount) =
            row?;
        let account_type = match account_type.as_str() {
            "asset" => crate::ledger::AccountType::Asset,
            "liability" => crate::ledger::AccountType::Liability,
            "equity" => crate::ledger::AccountType::Equity,
            "revenue" => crate::ledger::AccountType::Revenue,
            "cost_of_goods_sold" => crate::ledger::AccountType::CostOfGoodsSold,
            "expense" => crate::ledger::AccountType::Expense,
            _ => return Err(LedgerStoreError::Database(rusqlite::Error::InvalidQuery)),
        };
        let Some(direction) = direction else {
            result.push(AccountBalanceRow {
                account_id,
                account_code,
                account_name,
                account_type,
                currency: row_currency,
                balance_minor: 0,
            });
            continue;
        };
        let amount = amount.ok_or(LedgerStoreError::Database(rusqlite::Error::InvalidQuery))?;
        let debit_normal = matches!(
            account_type,
            crate::ledger::AccountType::Asset
                | crate::ledger::AccountType::CostOfGoodsSold
                | crate::ledger::AccountType::Expense
        );
        let increases_normal = (direction == "debit") == debit_normal;
        let change = if increases_normal { amount } else { -amount };
        let Some(existing) = result.iter_mut().find(|item| item.account_id == account_id) else {
            result.push(AccountBalanceRow {
                account_id,
                account_code,
                account_name,
                account_type,
                currency: row_currency,
                balance_minor: change,
            });
            continue;
        };
        existing.balance_minor =
            existing
                .balance_minor
                .checked_add(change)
                .ok_or(LedgerStoreError::ReportOverflow {
                    report: "account_balances",
                    field: "balance_minor",
                })?;
    }
    Ok(result)
}

/// One income-statement account total for a reporting period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomeStatementRow {
    /// Account identifier.
    pub account_id: String,
    /// Human-facing account code.
    pub account_code: String,
    /// Account display name.
    pub account_name: String,
    /// Revenue, cost of goods sold, or operating expense.
    pub account_type: crate::ledger::AccountType,
    /// Currency of the total.
    pub currency: String,
    /// Balance in the account's normal direction, in minor units.
    pub balance_minor: i64,
}

/// Income-statement totals for one tenant, currency, and posting period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomeStatement {
    /// Per-account revenue, COGS, and expense rows.
    pub rows: Vec<IncomeStatementRow>,
    /// Total revenue in minor units.
    pub total_revenue_minor: i64,
    /// Total cost of goods sold in minor units.
    pub total_cost_of_goods_sold_minor: i64,
    /// Total operating expenses in minor units.
    pub total_expense_minor: i64,
    /// Revenue less COGS and operating expenses, in minor units.
    pub net_income_minor: i64,
}

/// Query an income statement for a half-open posted-at range.
/// The range includes from_posted_at and excludes to_posted_at.
pub fn income_statement(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
    from_posted_at: &str,
    to_posted_at: &str,
) -> Result<IncomeStatement, LedgerStoreError> {
    let mut statement = conn.prepare(
        "SELECT a.id, a.code, a.name, a.account_type, a.currency,
                l.direction, l.amount_minor
         FROM ledger_lines l
         JOIN ledger_journals j ON j.id = l.journal_id
         JOIN ledger_accounts a ON a.id = l.account_id AND a.tenant_id = j.tenant_id AND a.currency = l.currency
         WHERE j.tenant_id = ?1 AND j.currency = ?2 AND l.currency = ?2
           AND j.posted_at >= ?3 AND j.posted_at < ?4
           AND a.account_type IN ('revenue', 'cost_of_goods_sold', 'expense')
         ORDER BY a.code, a.id, l.id",
    )?;
    let mapped = statement.query_map(
        params![tenant_id, currency.trim(), from_posted_at, to_posted_at],
        |row| {
            let account_type: String = row.get(3)?;
            let account_type = match account_type.as_str() {
                "revenue" => crate::ledger::AccountType::Revenue,
                "cost_of_goods_sold" => crate::ledger::AccountType::CostOfGoodsSold,
                "expense" => crate::ledger::AccountType::Expense,
                _ => return Err(rusqlite::Error::InvalidQuery),
            };
            let direction: String = row.get(5)?;
            let amount_minor: i64 = row.get(6)?;
            let increases_normal = match account_type {
                crate::ledger::AccountType::Revenue => direction == "credit",
                _ => direction == "debit",
            };
            let change = if increases_normal {
                amount_minor
            } else {
                -amount_minor
            };
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                account_type,
                row.get::<_, String>(4)?,
                change,
            ))
        },
    )?;
    let mut rows = Vec::new();
    for row in mapped {
        let (account_id, account_code, account_name, account_type, row_currency, change) = row?;
        if let Some(existing) = rows
            .iter_mut()
            .find(|item: &&mut IncomeStatementRow| item.account_id == account_id)
        {
            existing.balance_minor = existing.balance_minor.checked_add(change).ok_or(
                LedgerStoreError::ReportOverflow {
                    report: "income_statement",
                    field: "account_balance_minor",
                },
            )?;
        } else {
            rows.push(IncomeStatementRow {
                account_id,
                account_code,
                account_name,
                account_type,
                currency: row_currency,
                balance_minor: change,
            });
        }
    }
    let mut total_revenue_minor = 0_i64;
    let mut total_cost_of_goods_sold_minor = 0_i64;
    let mut total_expense_minor = 0_i64;
    for row in &rows {
        match row.account_type {
            crate::ledger::AccountType::Revenue => {
                total_revenue_minor = total_revenue_minor.checked_add(row.balance_minor).ok_or(
                    LedgerStoreError::ReportOverflow {
                        report: "income_statement",
                        field: "total_revenue_minor",
                    },
                )?;
            }
            crate::ledger::AccountType::CostOfGoodsSold => {
                total_cost_of_goods_sold_minor = total_cost_of_goods_sold_minor
                    .checked_add(row.balance_minor)
                    .ok_or(LedgerStoreError::ReportOverflow {
                        report: "income_statement",
                        field: "total_cost_of_goods_sold_minor",
                    })?;
            }
            crate::ledger::AccountType::Expense => {
                total_expense_minor = total_expense_minor.checked_add(row.balance_minor).ok_or(
                    LedgerStoreError::ReportOverflow {
                        report: "income_statement",
                        field: "total_expense_minor",
                    },
                )?;
            }
            _ => unreachable!("income statement query only returns income-statement accounts"),
        }
    }
    Ok(IncomeStatement {
        rows,
        total_revenue_minor,
        total_cost_of_goods_sold_minor,
        total_expense_minor,
        net_income_minor: total_revenue_minor
            .checked_sub(total_cost_of_goods_sold_minor)
            .and_then(|value| value.checked_sub(total_expense_minor))
            .ok_or(LedgerStoreError::ReportOverflow {
                report: "income_statement",
                field: "net_income_minor",
            })?,
    })
}

/// One balance-sheet account total at a reporting date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceSheetRow {
    /// Account identifier.
    pub account_id: String,
    /// Human-facing account code.
    pub account_code: String,
    /// Account display name.
    pub account_name: String,
    /// Asset, liability, or equity class.
    pub account_type: crate::ledger::AccountType,
    /// Currency of the total.
    pub currency: String,
    /// Balance in the account's normal direction, in minor units.
    pub balance_minor: i64,
}

/// Balance-sheet totals at one posting timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceSheet {
    /// Per-account asset, liability, and equity balances.
    pub rows: Vec<BalanceSheetRow>,
    /// Total assets in minor units.
    pub total_assets_minor: i64,
    /// Total liabilities in minor units.
    pub total_liabilities_minor: i64,
    /// Total posted equity accounts in minor units.
    pub total_equity_minor: i64,
    /// Current net income from revenue, COGS, and expenses in minor units.
    pub current_net_income_minor: i64,
    /// Liabilities plus equity plus current net income in minor units.
    pub total_liabilities_and_equity_minor: i64,
}

/// Query a balance sheet before the supplied posting timestamp.
/// Current net income is included so the accounting equation is directly testable.
pub fn balance_sheet(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
    as_of_posted_at: &str,
) -> Result<BalanceSheet, LedgerStoreError> {
    let mut statement = conn.prepare(
        "SELECT a.id, a.code, a.name, a.account_type, a.currency,
                l.direction, l.amount_minor
         FROM ledger_accounts a
         LEFT JOIN (
             SELECT l.id, l.account_id, l.direction, l.amount_minor, l.currency
             FROM ledger_lines l
             JOIN ledger_journals j ON j.id = l.journal_id
             WHERE j.tenant_id = ?1 AND j.currency = ?2 AND j.posted_at < ?3
               AND l.currency = ?2
         ) l ON l.account_id = a.id AND l.currency = a.currency
         WHERE a.tenant_id = ?1 AND a.currency = ?2
           AND a.account_type IN ('asset', 'liability', 'equity')
         ORDER BY a.code, a.id, l.id",
    )?;
    let mapped = statement.query_map(
        params![tenant_id, currency.trim(), as_of_posted_at],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i64>>(6)?,
            ))
        },
    )?;
    let mut rows: Vec<BalanceSheetRow> = Vec::new();
    for row in mapped {
        let (account_id, account_code, account_name, account_type, row_currency, direction, amount) =
            row?;
        let account_type = match account_type.as_str() {
            "asset" => crate::ledger::AccountType::Asset,
            "liability" => crate::ledger::AccountType::Liability,
            "equity" => crate::ledger::AccountType::Equity,
            _ => return Err(LedgerStoreError::Database(rusqlite::Error::InvalidQuery)),
        };
        let Some(direction) = direction else {
            rows.push(BalanceSheetRow {
                account_id,
                account_code,
                account_name,
                account_type,
                currency: row_currency,
                balance_minor: 0,
            });
            continue;
        };
        let amount = amount.ok_or(LedgerStoreError::Database(rusqlite::Error::InvalidQuery))?;
        let debit_normal = matches!(account_type, crate::ledger::AccountType::Asset);
        let increases_normal = (direction == "debit") == debit_normal;
        let change = if increases_normal { amount } else { -amount };
        let Some(existing) = rows.iter_mut().find(|item| item.account_id == account_id) else {
            rows.push(BalanceSheetRow {
                account_id,
                account_code,
                account_name,
                account_type,
                currency: row_currency,
                balance_minor: change,
            });
            continue;
        };
        existing.balance_minor =
            existing
                .balance_minor
                .checked_add(change)
                .ok_or(LedgerStoreError::ReportOverflow {
                    report: "balance_sheet",
                    field: "account_balance_minor",
                })?;
    }
    let mut total_assets_minor = 0_i64;
    let mut total_liabilities_minor = 0_i64;
    let mut total_equity_minor = 0_i64;
    for row in &rows {
        match row.account_type {
            crate::ledger::AccountType::Asset => {
                total_assets_minor = total_assets_minor.checked_add(row.balance_minor).ok_or(
                    LedgerStoreError::ReportOverflow {
                        report: "balance_sheet",
                        field: "total_assets_minor",
                    },
                )?;
            }
            crate::ledger::AccountType::Liability => {
                total_liabilities_minor = total_liabilities_minor
                    .checked_add(row.balance_minor)
                    .ok_or(LedgerStoreError::ReportOverflow {
                        report: "balance_sheet",
                        field: "total_liabilities_minor",
                    })?;
            }
            crate::ledger::AccountType::Equity => {
                total_equity_minor = total_equity_minor.checked_add(row.balance_minor).ok_or(
                    LedgerStoreError::ReportOverflow {
                        report: "balance_sheet",
                        field: "total_equity_minor",
                    },
                )?;
            }
            _ => unreachable!("balance sheet query only returns balance-sheet accounts"),
        }
    }
    let current_net_income_minor =
        income_statement(conn, tenant_id, currency, "", as_of_posted_at)?.net_income_minor;
    let total_liabilities_and_equity_minor = total_liabilities_minor
        .checked_add(total_equity_minor)
        .and_then(|value| value.checked_add(current_net_income_minor))
        .ok_or(LedgerStoreError::ReportOverflow {
            report: "balance_sheet",
            field: "total_liabilities_and_equity_minor",
        })?;
    Ok(BalanceSheet {
        rows,
        total_assets_minor,
        total_liabilities_minor,
        total_equity_minor,
        current_net_income_minor,
        total_liabilities_and_equity_minor,
    })
}

/// Direct cash movement for one posted journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashFlowRow {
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
    /// Net cash movement in minor units; debits increase cash and credits decrease it.
    pub net_change_minor: i64,
    /// Posting currency.
    pub currency: String,
}

/// Direct cash-flow totals for selected cash accounts and a posting period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashFlowStatement {
    /// Per-journal direct cash movements in posting order.
    pub rows: Vec<CashFlowRow>,
    /// Sum of all direct cash movements in minor units.
    pub total_net_change_minor: i64,
}

/// Query direct cash movements for selected accounts in a half-open period.
/// The period includes from_posted_at and excludes to_posted_at.
pub fn cash_flow(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
    cash_account_ids: &[String],
    from_posted_at: &str,
    to_posted_at: &str,
) -> Result<CashFlowStatement, LedgerStoreError> {
    if cash_account_ids.is_empty() {
        return Ok(CashFlowStatement {
            rows: Vec::new(),
            total_net_change_minor: 0,
        });
    }
    let mut statement = conn.prepare(
        "SELECT j.id, j.posted_at, j.source_type, j.source_id, j.description,
                l.account_id, l.direction, l.amount_minor, l.currency
         FROM ledger_lines l
         JOIN ledger_journals j ON j.id = l.journal_id
         JOIN ledger_accounts a ON a.id = l.account_id AND a.tenant_id = j.tenant_id AND a.currency = l.currency
         WHERE j.tenant_id = ?1 AND j.currency = ?2 AND l.currency = ?2
           AND j.posted_at >= ?3 AND j.posted_at < ?4
         ORDER BY j.posted_at, j.id, l.id",
    )?;
    let cash_accounts = cash_account_ids
        .iter()
        .map(String::as_str)
        .collect::<std::collections::HashSet<_>>();
    let mut rows = Vec::new();
    let mut current: Option<CashFlowRow> = None;
    let mapped = statement.query_map(
        params![tenant_id, currency.trim(), from_posted_at, to_posted_at],
        |row| {
            let direction: String = row.get(6)?;
            let change = match direction.as_str() {
                "debit" => row.get::<_, i64>(7)?,
                "credit" => -row.get::<_, i64>(7)?,
                _ => return Err(rusqlite::Error::InvalidQuery),
            };
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                change,
                row.get::<_, String>(8)?,
            ))
        },
    )?;
    for row in mapped {
        let (
            journal_id,
            posted_at,
            source_type,
            source_id,
            description,
            account_id,
            change,
            row_currency,
        ) = row?;
        if !cash_accounts.contains(account_id.as_str()) {
            continue;
        }
        if current
            .as_ref()
            .is_some_and(|item| item.journal_id != journal_id)
        {
            rows.push(current.take().expect("checked current row"));
        }
        let item = current.get_or_insert_with(|| CashFlowRow {
            journal_id: journal_id.clone(),
            posted_at,
            source_type,
            source_id,
            description,
            net_change_minor: 0,
            currency: row_currency,
        });
        item.net_change_minor =
            item.net_change_minor
                .checked_add(change)
                .ok_or(LedgerStoreError::ReportOverflow {
                    report: "cash_flow",
                    field: "row_net_change_minor",
                })?;
    }
    if let Some(item) = current {
        rows.push(item);
    }
    let mut total_net_change_minor = 0_i64;
    for row in &rows {
        total_net_change_minor = total_net_change_minor
            .checked_add(row.net_change_minor)
            .ok_or(LedgerStoreError::ReportOverflow {
                report: "cash_flow",
                field: "total_net_change_minor",
            })?;
    }
    Ok(CashFlowStatement {
        rows,
        total_net_change_minor,
    })
}

/// List a tenant's chart of accounts for one currency.
/// Inactive accounts remain included so historical reports can resolve their names.
pub fn list_accounts(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
) -> Result<Vec<Account>, LedgerStoreError> {
    let mut statement = conn.prepare(
        "SELECT id, tenant_id, code, name, account_type, currency, parent_id, active
         FROM ledger_accounts
         WHERE tenant_id = ?1 AND currency = ?2
         ORDER BY code, id",
    )?;
    let rows = statement.query_map(params![tenant_id, currency.trim()], |row| {
        let account_type: String = row.get(4)?;
        let account_type = match account_type.as_str() {
            "asset" => crate::ledger::AccountType::Asset,
            "liability" => crate::ledger::AccountType::Liability,
            "equity" => crate::ledger::AccountType::Equity,
            "revenue" => crate::ledger::AccountType::Revenue,
            "cost_of_goods_sold" => crate::ledger::AccountType::CostOfGoodsSold,
            "expense" => crate::ledger::AccountType::Expense,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        let active: i64 = row.get(7)?;
        Ok(Account {
            id: row.get(0)?,
            tenant_id: row.get(1)?,
            code: row.get(2)?,
            name: row.get(3)?,
            account_type,
            currency: row.get(5)?,
            parent_id: row.get(6)?,
            active: crate::db::exact_bool_row("active", active)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// A journal header in the tenant's posting history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalSummary {
    /// Journal identifier.
    pub id: String,
    /// Source event kind.
    pub source_type: String,
    /// Source event identifier.
    pub source_id: String,
    /// Journal description.
    pub description: String,
    /// Journal currency.
    pub currency: String,
    /// UTC posting timestamp.
    pub posted_at: String,
}

/// List posted journals for one tenant with stable offset pagination.
pub fn list_journals(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
    limit: u32,
    offset: u32,
) -> Result<Vec<JournalSummary>, LedgerStoreError> {
    let mut statement = conn.prepare(
        "SELECT id, source_type, source_id, description, currency, posted_at
         FROM ledger_journals
         WHERE tenant_id = ?1 AND currency = ?2
         ORDER BY posted_at, id
         LIMIT ?3 OFFSET ?4",
    )?;
    let rows = statement.query_map(
        params![
            tenant_id,
            currency.trim(),
            i64::from(limit),
            i64::from(offset)
        ],
        |row| {
            Ok(JournalSummary {
                id: row.get(0)?,
                source_type: row.get(1)?,
                source_id: row.get(2)?,
                description: row.get(3)?,
                currency: row.get(4)?,
                posted_at: row.get(5)?,
            })
        },
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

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

/// Build and persist a sale journal inside a caller-owned SQLite transaction.
///
/// The tender-to-account mapping is explicit: missing mappings fail before any ledger
/// row is written, and the caller controls commit or rollback with the source sale.
///
/// # Errors
///
/// Returns [`LedgerStoreError::InvalidJournal`] when the sale inputs do not produce a
/// valid balanced journal, or a persistence error when the ledger write is rejected.
pub fn post_sale_journal_in_tx(
    tx: &rusqlite::Transaction<'_>,
    tenant_id: &str,
    sale_id: &str,
    currency: &str,
    sale_total_minor: i64,
    tenders: &[SaleTender],
    revenue_account_id: &str,
    tender_accounts: &BTreeMap<String, String>,
) -> Result<PostStatus, LedgerStoreError> {
    let journal = sale_journal(
        tenant_id,
        sale_id,
        currency,
        sale_total_minor,
        tenders,
        revenue_account_id,
        tender_accounts,
    )?;
    post_journal_in_tx(tx, &journal)
}

/// Build and persist a refund journal inside a caller-owned SQLite transaction.
///
/// The returns account and tender mappings are explicit inputs. The caller controls
/// commit or rollback so the posting can share the refund mutation transaction.
pub fn post_refund_journal_in_tx(
    tx: &rusqlite::Transaction<'_>,
    tenant_id: &str,
    refund_id: &str,
    sale_id: &str,
    currency: &str,
    refund_total_minor: i64,
    tenders: &[SaleTender],
    returns_account_id: &str,
    tender_accounts: &BTreeMap<String, String>,
) -> Result<PostStatus, LedgerStoreError> {
    let journal = refund_journal(
        tenant_id,
        refund_id,
        sale_id,
        currency,
        refund_total_minor,
        tenders,
        returns_account_id,
        tender_accounts,
    )?;
    post_journal_in_tx(tx, &journal)
}

/// Load persisted sale payments and post their balanced journal in a caller-owned transaction.
///
/// The sale tenant, total, and currency are read from the sales row. Every payment
/// row must use that currency; tender-to-account and revenue mappings remain explicit
/// caller inputs, so this boundary never infers account identifiers from tender names.
///
/// Missing sales or payment rows are surfaced as database errors, while invalid
/// currencies or totals are returned as [`LedgerStoreError::InvalidJournal`].
pub fn post_sale_journal_from_payments_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
    revenue_account_id: &str,
    tender_accounts: &BTreeMap<String, String>,
) -> Result<PostStatus, LedgerStoreError> {
    let (tenant_id, sale_total_minor, sale_currency): (String, i64, String) = tx.query_row(
        "SELECT tenant_id, total_minor, currency FROM sales WHERE id = ?1",
        [sale_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let tenders = {
        let mut statement = tx.prepare(
            "SELECT method, amount_minor, currency FROM payments WHERE sale_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map([sale_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut tenders = Vec::new();
        for row in rows {
            let (method, amount_minor, currency) = row?;
            if currency.trim() != sale_currency.trim() {
                return Err(LedgerStoreError::InvalidJournal(
                    LedgerError::TenderCurrencyMismatch {
                        currency,
                        expected: sale_currency.clone(),
                    },
                ));
            }
            tenders.push(SaleTender {
                method,
                amount_minor,
            });
        }
        tenders
    };
    post_sale_journal_in_tx(
        tx,
        &tenant_id,
        sale_id,
        &sale_currency,
        sale_total_minor,
        &tenders,
        revenue_account_id,
        tender_accounts,
    )
}

/// Resolve persisted account mappings and post a sale journal in a caller-owned transaction.
///
/// The sale tenant, currency, and payment methods are read from SQLite. Every
/// required mapping must be active and scoped to that tenant and currency; a
/// missing mapping fails before any journal row is written.
///
/// This helper is intended for lifecycle boundaries that must commit the sale
/// transition and its ledger journal atomically.
pub fn post_sale_journal_from_mappings_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
) -> Result<PostStatus, LedgerStoreError> {
    let (tenant_id, currency): (String, String) = tx.query_row(
        "SELECT tenant_id, currency FROM sales WHERE id = ?1",
        [sale_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let revenue_account_id =
        resolve_ledger_account_mapping(tx, &tenant_id, &currency, &LedgerMappingKey::Revenue)?;
    let methods: Vec<String> = {
        let mut statement =
            tx.prepare("SELECT DISTINCT method FROM payments WHERE sale_id = ?1 ORDER BY method")?;
        statement
            .query_map([sale_id], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?
    };
    let mut tender_accounts = BTreeMap::new();
    for method in methods {
        let account_id = resolve_ledger_account_mapping(
            tx,
            &tenant_id,
            &currency,
            &LedgerMappingKey::Tender(method.clone()),
        )?;
        tender_accounts.insert(method.trim().to_ascii_lowercase(), account_id);
    }
    post_sale_journal_from_payments_in_tx(tx, sale_id, &revenue_account_id, &tender_accounts)
}

/// Validate and atomically persist one general-ledger journal.
/// Account checks and all inserts share one transaction; source keys are idempotent.
pub fn post_journal(conn: &Connection, journal: &Journal) -> Result<PostStatus, LedgerStoreError> {
    let tx = conn.unchecked_transaction()?;
    let status = post_journal_in_tx(&tx, journal)?;
    tx.commit()?;
    Ok(status)
}

/// Validate and persist one journal inside a caller-owned SQLite transaction.
///
/// The caller controls commit or rollback, allowing journal posting to share a
/// transaction with the source event that produced it.
pub fn post_journal_in_tx(
    tx: &rusqlite::Transaction<'_>,
    journal: &Journal,
) -> Result<PostStatus, LedgerStoreError> {
    journal.validate()?;
    let currency = journal.lines[0].currency.trim();

    let existing_journal: Option<(String, String, String, String, String, String)> = tx.query_row(
        "SELECT id, tenant_id, source_type, source_id, description, currency FROM ledger_journals WHERE id = ?1",
        [journal.id.as_str()],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
    ).optional()?;
    if let Some((
        journal_id,
        existing_tenant_id,
        existing_source_type,
        existing_source_id,
        existing_description,
        existing_currency,
    )) = existing_journal
    {
        if existing_tenant_id != journal.tenant_id {
            return Err(LedgerStoreError::ConflictingJournalTenant {
                journal_id,
                existing_tenant_id,
            });
        }
        if existing_source_type != journal.source_type || existing_source_id != journal.source_id {
            return Err(LedgerStoreError::ConflictingJournal {
                journal_id,
                existing_source_type,
                existing_source_id,
            });
        }
        let stored_lines = {
            let mut lines = Vec::new();
            let mut statement = tx.prepare(
                "SELECT account_id, direction, amount_minor, currency FROM ledger_lines WHERE journal_id = ?1 ORDER BY rowid",
            )?;
            let rows = statement.query_map([journal.id.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                lines.push(row?);
            }
            lines
        };
        let payload_matches = existing_description == journal.description
            && existing_currency == currency
            && stored_lines.len() == journal.lines.len()
            && stored_lines
                .iter()
                .zip(&journal.lines)
                .all(|(stored, expected)| {
                    let expected_direction = match expected.direction {
                        EntryDirection::Debit => "debit",
                        EntryDirection::Credit => "credit",
                    };
                    stored.0 == expected.account_id
                        && stored.1 == expected_direction
                        && stored.2 == expected.amount_minor
                        && stored.3 == expected.currency.trim()
                });
        if !payload_matches {
            return Err(LedgerStoreError::JournalPayloadMismatch { journal_id });
        }
        return Ok(PostStatus::AlreadyPosted);
    }

    let existing_id: Option<String> = tx.query_row(
        "SELECT id FROM ledger_journals WHERE tenant_id = ?1 AND source_type = ?2 AND source_id = ?3",
        params![journal.tenant_id, journal.source_type, journal.source_id],
        |row| row.get(0),
    ).optional()?;
    if let Some(existing_id) = existing_id {
        if existing_id == journal.id {
            return Ok(PostStatus::AlreadyPosted);
        }
        return Err(LedgerStoreError::ConflictingSource {
            source_type: journal.source_type.clone(),
            source_id: journal.source_id.clone(),
            existing_id,
        });
    }

    for line in &journal.lines {
        let account_exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3 AND active = 1)",
            params![line.account_id, journal.tenant_id, line.currency.trim()],
            |row| row.get(0),
        )?;
        if !account_exists {
            return Err(LedgerStoreError::MissingAccount {
                account_id: line.account_id.clone(),
                tenant_id: journal.tenant_id.clone(),
                currency: line.currency.clone(),
            });
        }
    }

    tx.execute("INSERT INTO ledger_journals (id, tenant_id, source_type, source_id, description, currency) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![journal.id, journal.tenant_id, journal.source_type, journal.source_id, journal.description, currency])?;
    for (index, line) in journal.lines.iter().enumerate() {
        let line_id = format!("{}:{index}", journal.id);
        let direction = match line.direction {
            crate::ledger::EntryDirection::Debit => "debit",
            crate::ledger::EntryDirection::Credit => "credit",
        };
        tx.execute("INSERT INTO ledger_lines (id, journal_id, account_id, direction, amount_minor, currency) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![line_id, journal.id, line.account_id, direction, line.amount_minor, line.currency.trim()])?;
    }
    Ok(PostStatus::Posted)
}

#[cfg(test)]
#[path = "ledger_store_tests.rs"]
mod tests;
