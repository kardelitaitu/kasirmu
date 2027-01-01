//! Standard chart-of-accounts seeding for a tenant and currency.
//!
//! A new install has an empty `ledger_accounts` table, so no journal can post
//! until an operator builds a chart by hand. This module supplies the default
//! chart a retail, cafe, or restaurant tenant starts from: cash and clearing
//! assets, receivables, inventory, payables, equity, revenue, contra-revenue,
//! cost of goods sold, and operating expenses.
//!
//! Seeding is idempotent and non-destructive: an account code that already
//! exists for the tenant is left exactly as the operator configured it, and a
//! repeat call inserts nothing. Account identifiers are deterministic
//! (`coa:<tenant>:<currency>:<code>`), so two terminals seeding the same scope
//! converge on the same rows instead of duplicating the chart.

use rusqlite::{Connection, Transaction};

use crate::ledger::AccountType;
use crate::ledger_store::LedgerStoreError;

/// One entry in the default chart of accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StandardAccount {
    /// Human-facing account code, unique within the tenant.
    pub code: &'static str,
    /// Default display name.
    pub name: &'static str,
    /// Accounting class of the account.
    pub account_type: AccountType,
}

/// Default chart of accounts seeded for every tenant and currency.
pub const STANDARD_CHART: &[StandardAccount] = &[
    StandardAccount {
        code: "1000",
        name: "Cash on Hand",
        account_type: AccountType::Asset,
    },
    StandardAccount {
        code: "1010",
        name: "Bank",
        account_type: AccountType::Asset,
    },
    StandardAccount {
        code: "1020",
        name: "Card and QRIS Clearing",
        account_type: AccountType::Asset,
    },
    StandardAccount {
        code: "1100",
        name: "Accounts Receivable",
        account_type: AccountType::Asset,
    },
    StandardAccount {
        code: "1200",
        name: "Inventory",
        account_type: AccountType::Asset,
    },
    StandardAccount {
        code: "1500",
        name: "Fixed Assets",
        account_type: AccountType::Asset,
    },
    StandardAccount {
        code: "2000",
        name: "Accounts Payable",
        account_type: AccountType::Liability,
    },
    StandardAccount {
        code: "2100",
        name: "Tax Payable",
        account_type: AccountType::Liability,
    },
    StandardAccount {
        code: "2200",
        name: "Gift Card Liability",
        account_type: AccountType::Liability,
    },
    StandardAccount {
        code: "3000",
        name: "Owner's Equity",
        account_type: AccountType::Equity,
    },
    StandardAccount {
        code: "3100",
        name: "Retained Earnings",
        account_type: AccountType::Equity,
    },
    StandardAccount {
        code: "4000",
        name: "Sales Revenue",
        account_type: AccountType::Revenue,
    },
    StandardAccount {
        code: "4900",
        name: "Sales Returns and Discounts",
        account_type: AccountType::Revenue,
    },
    StandardAccount {
        code: "5000",
        name: "Cost of Goods Sold",
        account_type: AccountType::CostOfGoodsSold,
    },
    StandardAccount {
        code: "6000",
        name: "Operating Expenses",
        account_type: AccountType::Expense,
    },
    StandardAccount {
        code: "6100",
        name: "Cash Payouts",
        account_type: AccountType::Expense,
    },
];

/// Seed the default chart of accounts for one tenant and currency.
///
/// Returns the number of accounts created; a repeat call returns zero. An
/// existing account code is never modified, so operator renames, deactivated
/// accounts, and custom hierarchies survive a re-seed. Tenant and currency are
/// trimmed and currency is upper-cased before use, matching the resolver, and
/// blank values are refused rather than seeded into an unnamed scope.
pub fn seed_chart_of_accounts(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
) -> Result<usize, LedgerStoreError> {
    let tenant_id = tenant_id.trim();
    let currency = currency.trim().to_ascii_uppercase();
    if tenant_id.is_empty() {
        return Err(LedgerStoreError::InvalidJournal(
            crate::ledger::LedgerError::EmptyAccountField { field: "tenant_id" },
        ));
    }
    if currency.is_empty() {
        return Err(LedgerStoreError::InvalidJournal(
            crate::ledger::LedgerError::EmptyAccountField { field: "currency" },
        ));
    }

    let tx = conn.unchecked_transaction()?;
    let created = seed_chart_of_accounts_in_tx(&tx, tenant_id, &currency)?;
    tx.commit()?;
    Ok(created)
}

/// Seed the standard chart inside a caller-owned transaction.
///
/// This is the atomic provisioning seam: the chart commits together with the
/// location, owner, and provisioning marker instead of becoming visible during
/// a partially failed first-run flow.
pub fn seed_chart_of_accounts_in_tx(
    tx: &Transaction<'_>,
    tenant_id: &str,
    currency: &str,
) -> Result<usize, LedgerStoreError> {
    let tenant_id = tenant_id.trim();
    let currency = currency.trim().to_ascii_uppercase();
    if tenant_id.is_empty() {
        return Err(LedgerStoreError::InvalidJournal(
            crate::ledger::LedgerError::EmptyAccountField { field: "tenant_id" },
        ));
    }
    if currency.is_empty() {
        return Err(LedgerStoreError::InvalidJournal(
            crate::ledger::LedgerError::EmptyAccountField { field: "currency" },
        ));
    }
    let mut created = 0_usize;
    for account in STANDARD_CHART {
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT id, currency FROM ledger_accounts WHERE tenant_id = ?1 AND code = ?2",
                rusqlite::params![tenant_id, account.code],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok();
        if let Some((_id, existing_currency)) = existing {
            if existing_currency.trim() != currency {
                return Err(LedgerStoreError::ConflictingAccountCurrency {
                    tenant_id: tenant_id.to_owned(),
                    code: account.code.to_owned(),
                    existing_currency,
                });
            }
            continue;
        }
        let id = format!("coa:{tenant_id}:{currency}:{}", account.code);
        tx.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                id,
                tenant_id,
                account.code,
                account.name,
                account.account_type.as_str(),
                currency
            ],
        )?;
        created += 1;
    }
    Ok(created)
}

#[cfg(test)]
#[path = "ledger_seed_tests.rs"]
mod tests;
