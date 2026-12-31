//! General-ledger financial reports: trial balance, balances, statements, and cash flow.
//!
//! Every query scopes rows by tenant and currency, joins accounts through the
//! journal's owning tenant and the line's own currency so a persisted
//! cross-currency line cannot leak into a report, and returns checked
//! minor-unit totals. Rows are ordered by account code, journal posting time,
//! and line insertion, so repeated calls return deterministic output.

use rusqlite::{Connection, params};

use crate::ledger_store::LedgerStoreError;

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
            // INVARIANT: the is_some_and guard above just proved current
            // is Some, and nothing between the check and here takes it.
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
