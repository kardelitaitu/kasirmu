//! Atomic SQLite persistence for validated general-ledger journals.
//!
//! The posting boundary validates the pure journal contract, checks that every
//! account belongs to the tenant and currency, then inserts the journal header
//! and lines in one transaction. The source key makes retries idempotent.

use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, HashSet};
use thiserror::Error;

use crate::ledger::{
    Account, EntryDirection, Journal, JournalCost, JournalLine, JournalTax, LedgerError,
    RefundJournalParams, SaleJournalParams, SaleTender, payable_payment_journal, payout_journal,
    receivable_payment_journal, refund_journal, refund_journal_with_cost, sale_journal,
    sale_journal_with_adjustments, validate_account,
};
use crate::ledger_mapping::{LedgerMappingError, LedgerMappingKey, resolve_ledger_account_mapping};

pub use crate::ledger_history::*;
pub use crate::ledger_journals::*;
pub use crate::ledger_periods::*;
pub use crate::ledger_reports::*;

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
    /// An account code is already used in another currency for the same tenant.
    #[error(
        "ledger account code {code} already belongs to currency {existing_currency} for tenant {tenant_id}; a tenant chart uses one code set"
    )]
    ConflictingAccountCurrency {
        /// Tenant that owns the code.
        tenant_id: String,
        /// Duplicate account code.
        code: String,
        /// Currency already used by that code.
        existing_currency: String,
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
    /// A reversal journal was itself asked to be reversed.
    #[error("ledger journal {journal_id} is a reversal and cannot be reversed again")]
    ReversalOfReversal {
        /// Reversal journal identifier.
        journal_id: String,
    },
    /// A period window was not a valid inclusive date range.
    #[error("ledger period {starts_on}..{ends_on} is not a valid inclusive date range")]
    InvalidPeriodRange {
        /// First day of the refused window.
        starts_on: String,
        /// Last day of the refused window.
        ends_on: String,
    },
    /// A journal would be posted into a closed accounting period.
    #[error("accounting period {period_id} is closed; journal {journal_id} cannot post into it")]
    PeriodClosed {
        /// Closed period identifier.
        period_id: String,
        /// Journal that was refused.
        journal_id: String,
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
    params: SaleJournalParams<'_>,
) -> Result<PostStatus, LedgerStoreError> {
    let journal = sale_journal(params)?;
    post_journal_in_tx(tx, &journal)
}

/// Build and persist a refund journal inside a caller-owned SQLite transaction.
///
/// The returns account and tender mappings are explicit inputs. The caller controls
/// commit or rollback so the posting can share the refund mutation transaction.
pub fn post_refund_journal_in_tx(
    tx: &rusqlite::Transaction<'_>,
    params: RefundJournalParams<'_>,
) -> Result<PostStatus, LedgerStoreError> {
    let journal = refund_journal(params)?;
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
    post_sale_journal_from_payments_with_adjustments_in_tx(
        tx,
        sale_id,
        revenue_account_id,
        tender_accounts,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn post_sale_journal_from_payments_with_adjustments_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
    revenue_account_id: &str,
    tender_accounts: &BTreeMap<String, String>,
    cost: Option<&JournalCost>,
    tax: Option<&JournalTax>,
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
    let journal = sale_journal_with_adjustments(
        &tenant_id,
        sale_id,
        &sale_currency,
        sale_total_minor,
        &tenders,
        revenue_account_id,
        tender_accounts,
        cost,
        tax,
    )?;
    post_journal_in_tx(tx, &journal)
}

/// Resolve an optional mapping, treating a missing or mismatched one as unconfigured.
fn optional_mapping(
    tx: &rusqlite::Transaction<'_>,
    tenant_id: &str,
    currency: &str,
    key: &LedgerMappingKey,
) -> Result<Option<String>, LedgerStoreError> {
    match resolve_ledger_account_mapping(tx, tenant_id, currency, key) {
        Ok(account_id) => Ok(Some(account_id)),
        Err(LedgerMappingError::Missing { .. } | LedgerMappingError::AccountMismatch { .. }) => {
            Ok(None)
        }
        Err(error) => Err(LedgerStoreError::Mapping(error)),
    }
}

/// Build the missing-mapping error for one half of a required mapping pair.
fn missing_pair_mapping(tenant_id: &str, currency: &str, purpose: &str) -> LedgerStoreError {
    LedgerStoreError::Mapping(LedgerMappingError::Missing {
        tenant_id: tenant_id.to_owned(),
        currency: currency.to_owned(),
        purpose: purpose.to_owned(),
        method: String::default(),
    })
}

/// Sum the recorded cost of one sale through the same snapshot-then-product
/// fallback the revenue report uses.
fn sale_cost_of_goods_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
) -> Result<i64, LedgerStoreError> {
    let cost_minor: i64 = tx.query_row(
        "SELECT COALESCE(SUM(COALESCE(sl.cost_minor, p.cost_minor, 0) * sl.qty), 0)
         FROM sale_lines sl
         JOIN sales s ON s.id = sl.sale_id
         LEFT JOIN products p ON p.id = COALESCE(
             (SELECT MIN(p4.id) FROM products p4 WHERE p4.sku = sl.sku AND p4.tenant_id = s.tenant_id),
             (SELECT MIN(p4.id) FROM products p4 WHERE p4.sku = sl.sku))
         WHERE sl.sale_id = ?1",
        [sale_id],
        |row| row.get(0),
    )?;
    Ok(cost_minor)
}

/// Sum the recorded cost of the units one refund returned to stock.
fn refund_cost_of_goods_in_tx(
    tx: &rusqlite::Transaction<'_>,
    refund_id: &str,
) -> Result<i64, LedgerStoreError> {
    let cost_minor: i64 = tx.query_row(
        "SELECT COALESCE(SUM(COALESCE(sl.cost_minor, p.cost_minor, 0) * rl.qty), 0)
         FROM refund_lines rl
         JOIN refunds rf ON rf.id = rl.refund_id
         LEFT JOIN sale_lines sl ON sl.id = rl.sale_line_id
         LEFT JOIN products p ON p.id = COALESCE(
             (SELECT MIN(p5.id) FROM products p5 WHERE p5.sku = sl.sku AND p5.tenant_id = rf.tenant_id),
             (SELECT MIN(p5.id) FROM products p5 WHERE p5.sku = sl.sku))
         WHERE rl.refund_id = ?1",
        [refund_id],
        |row| row.get(0),
    )?;
    Ok(cost_minor)
}

/// Resolve the optional cost pair for a sale.
///
/// A store that has configured neither cogs nor inventory posts no cost lines,
/// exactly as before. A half-configured pair is refused rather than posting
/// inventory movement against an unstated expense account.
fn sale_journal_cost_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
    tenant_id: &str,
    currency: &str,
) -> Result<Option<JournalCost>, LedgerStoreError> {
    let cogs_account_id = optional_mapping(tx, tenant_id, currency, &LedgerMappingKey::Cogs)?;
    let inventory_account_id =
        optional_mapping(tx, tenant_id, currency, &LedgerMappingKey::Inventory)?;
    match (cogs_account_id, inventory_account_id) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err(missing_pair_mapping(tenant_id, currency, "cogs")),
        (Some(_), None) => Err(missing_pair_mapping(tenant_id, currency, "inventory")),
        (Some(cogs_account_id), Some(inventory_account_id)) => {
            let cost_minor = sale_cost_of_goods_in_tx(tx, sale_id)?;
            if cost_minor <= 0 {
                return Ok(None);
            }
            Ok(Some(JournalCost {
                cost_minor,
                cogs_account_id,
                inventory_account_id,
            }))
        }
    }
}

/// Resolve the optional cost pair for a refund.
fn refund_journal_cost_in_tx(
    tx: &rusqlite::Transaction<'_>,
    refund_id: &str,
    tenant_id: &str,
    currency: &str,
) -> Result<Option<JournalCost>, LedgerStoreError> {
    let cogs_account_id = optional_mapping(tx, tenant_id, currency, &LedgerMappingKey::Cogs)?;
    let inventory_account_id =
        optional_mapping(tx, tenant_id, currency, &LedgerMappingKey::Inventory)?;
    match (cogs_account_id, inventory_account_id) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err(missing_pair_mapping(tenant_id, currency, "cogs")),
        (Some(_), None) => Err(missing_pair_mapping(tenant_id, currency, "inventory")),
        (Some(cogs_account_id), Some(inventory_account_id)) => {
            let cost_minor = refund_cost_of_goods_in_tx(tx, refund_id)?;
            if cost_minor <= 0 {
                return Ok(None);
            }
            Ok(Some(JournalCost {
                cost_minor,
                cogs_account_id,
                inventory_account_id,
            }))
        }
    }
}

/// Resolve the optional tax pair for a sale.
///
/// Tax is split out only when the sale recorded tax AND a tax mapping is
/// active; a store with tax but no tax mapping keeps the gross-revenue journal
/// it posted before, so enabling cost/tax accounting never silently rewrites an
/// existing bookstore's revenue.
fn sale_journal_tax_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
    tenant_id: &str,
    currency: &str,
) -> Result<Option<JournalTax>, LedgerStoreError> {
    let tax_minor: i64 = tx.query_row(
        "SELECT tax_total_minor FROM sales WHERE id = ?1",
        [sale_id],
        |row| row.get(0),
    )?;
    if tax_minor <= 0 {
        return Ok(None);
    }
    let tax_account_id = optional_mapping(tx, tenant_id, currency, &LedgerMappingKey::TaxPayable)?;
    Ok(tax_account_id.map(|tax_account_id| JournalTax {
        tax_minor,
        tax_account_id,
    }))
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
    let cost = sale_journal_cost_in_tx(tx, sale_id, &tenant_id, &currency)?;
    let tax = sale_journal_tax_in_tx(tx, sale_id, &tenant_id, &currency)?;
    post_sale_journal_from_payments_with_adjustments_in_tx(
        tx,
        sale_id,
        &revenue_account_id,
        &tender_accounts,
        cost.as_ref(),
        tax.as_ref(),
    )
}

/// Resolve persisted refund mappings and post the refund journal in a
/// caller-owned transaction.
///
/// The returns account and every tender method resolve from persisted
/// mappings, and the recorded cost of the returned units is reversed out of
/// inventory when the cost pair is configured. Missing or inactive mappings
/// fail before any journal row is written, so the caller can roll the refund
/// and its stock restoration back together.
///
/// # Errors
///
/// A mapping error when a required mapping is missing or inactive, an invalid
/// journal, or a persistence error.
pub fn post_refund_journal_from_mappings_in_tx(
    tx: &rusqlite::Transaction<'_>,
    tenant_id: &str,
    refund_id: &str,
    sale_id: &str,
    currency: &str,
    refund_total_minor: i64,
    tenders: &[SaleTender],
) -> Result<PostStatus, LedgerStoreError> {
    let returns_account_id =
        resolve_ledger_account_mapping(tx, tenant_id, currency, &LedgerMappingKey::Returns)?;
    let mut tender_accounts = BTreeMap::new();
    for tender in tenders {
        let account_id = resolve_ledger_account_mapping(
            tx,
            tenant_id,
            currency,
            &LedgerMappingKey::Tender(tender.method.clone()),
        )?;
        tender_accounts.insert(tender.method.trim().to_ascii_lowercase(), account_id);
    }
    let cost = refund_journal_cost_in_tx(tx, refund_id, tenant_id, currency)?;
    let journal = refund_journal_with_cost(
        tenant_id,
        refund_id,
        sale_id,
        currency,
        refund_total_minor,
        tenders,
        &returns_account_id,
        &tender_accounts,
        cost.as_ref(),
    )?;
    post_journal_in_tx(tx, &journal)
}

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

    if check_existing_journal(tx, journal, currency)? {
        return Ok(PostStatus::AlreadyPosted);
    }

    let posted_on: String = tx.query_row("SELECT date('now')", [], |row| row.get(0))?;
    crate::ledger_periods::ensure_period_open(
        tx,
        &journal.tenant_id,
        currency,
        &posted_on,
        &journal.id,
    )?;

    if check_journal_source(tx, journal)? {
        return Ok(PostStatus::AlreadyPosted);
    }
    ensure_journal_accounts_exist(tx, journal)?;
    insert_journal(tx, journal, currency)?;
    Ok(PostStatus::Posted)
}

/// One stored ledger line: `(account_id, direction, amount_minor, currency)`.
type StoredJournalLine = (String, String, i64, String);

/// Replay/conflict gate for a journal id that is already stored.
/// `Ok(true)` is an exact replay (already posted); `Ok(false)`
/// means no journal carries this id yet. Any other stored payload
/// under the id is refused, never overwritten.
fn check_existing_journal(
    tx: &rusqlite::Transaction<'_>,
    journal: &Journal,
    currency: &str,
) -> Result<bool, LedgerStoreError> {
    let existing_journal: Option<(String, String, String, String, String, String)> = tx.query_row(
        "SELECT id, tenant_id, source_type, source_id, description, currency FROM ledger_journals WHERE id = ?1",
        [journal.id.as_str()],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
    ).optional()?;
    let Some((
        journal_id,
        existing_tenant_id,
        existing_source_type,
        existing_source_id,
        existing_description,
        existing_currency,
    )) = existing_journal
    else {
        return Ok(false);
    };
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
    let stored_lines = stored_journal_lines(tx, &journal.id)?;
    if !stored_payload_matches(
        &existing_description,
        &existing_currency,
        currency,
        &stored_lines,
        journal,
    ) {
        return Err(LedgerStoreError::JournalPayloadMismatch { journal_id });
    }
    Ok(true)
}

fn stored_journal_lines(
    tx: &rusqlite::Transaction<'_>,
    journal_id: &str,
) -> Result<Vec<StoredJournalLine>, LedgerStoreError> {
    let mut lines = Vec::new();
    let mut statement = tx.prepare(
        "SELECT account_id, direction, amount_minor, currency FROM ledger_lines WHERE journal_id = ?1 ORDER BY rowid",
    )?;
    let rows = statement.query_map([journal_id], |row| {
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
    Ok(lines)
}

fn stored_payload_matches(
    existing_description: &str,
    existing_currency: &str,
    currency: &str,
    stored_lines: &[StoredJournalLine],
    journal: &Journal,
) -> bool {
    existing_description == journal.description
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
            })
}

/// Source-key gate: `Ok(true)` when this exact journal already
/// owns the source key; a different journal owning it is refused.
fn check_journal_source(
    tx: &rusqlite::Transaction<'_>,
    journal: &Journal,
) -> Result<bool, LedgerStoreError> {
    let existing_id: Option<String> = tx.query_row(
        "SELECT id FROM ledger_journals WHERE tenant_id = ?1 AND source_type = ?2 AND source_id = ?3",
        params![journal.tenant_id, journal.source_type, journal.source_id],
        |row| row.get(0),
    ).optional()?;
    if let Some(existing_id) = existing_id {
        if existing_id == journal.id {
            return Ok(true);
        }
        return Err(LedgerStoreError::ConflictingSource {
            source_type: journal.source_type.clone(),
            source_id: journal.source_id.clone(),
            existing_id,
        });
    }
    Ok(false)
}

fn ensure_journal_accounts_exist(
    tx: &rusqlite::Transaction<'_>,
    journal: &Journal,
) -> Result<(), LedgerStoreError> {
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
    Ok(())
}

fn insert_journal(
    tx: &rusqlite::Transaction<'_>,
    journal: &Journal,
    currency: &str,
) -> Result<(), LedgerStoreError> {
    tx.execute("INSERT INTO ledger_journals (id, tenant_id, source_type, source_id, description, currency) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![journal.id, journal.tenant_id, journal.source_type, journal.source_id, journal.description, currency])?;
    for (index, line) in journal.lines.iter().enumerate() {
        let line_id = format!("{}:{index}", journal.id);
        let direction = match line.direction {
            crate::ledger::EntryDirection::Debit => "debit",
            crate::ledger::EntryDirection::Credit => "credit",
        };
        tx.execute("INSERT INTO ledger_lines (id, journal_id, account_id, direction, amount_minor, currency) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![line_id, journal.id, line.account_id, direction, line.amount_minor, line.currency.trim()])?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "ledger_store_tests.rs"]
mod tests;
