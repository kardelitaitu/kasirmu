//! Tenant and currency scoped account mappings for automatic ledger posting.
//!
//! Mappings are explicit configuration. Tender methods are normalized before
//! persistence and lookup; revenue and returns use an empty method. Every write
//! validates the referenced account in the same transaction, and every lookup
//! requires an active account with matching tenant and currency.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use thiserror::Error;

/// The journal purpose represented by an account mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerMappingKey {
    /// Account credited for sales revenue.
    Revenue,
    /// Account debited for refund returns.
    Returns,
    /// Account used for a normalized payment tender method.
    Tender(String),
    /// Account debited when cash leaves the drawer (expense side of a payout).
    PayoutExpense,
    /// Account credited when cash leaves the drawer (cash side of a payout).
    PayoutCash,
    /// Control account credited when a customer settles a receivable.
    ReceivableAccount,
    /// Control account debited when the store settles a payable.
    PayableAccount,
    /// Cost-of-goods-sold account debited when a sale moves inventory.
    Cogs,
    /// Inventory account credited when a sale moves stock.
    Inventory,
    /// Tax payable account credited for tax collected on a sale.
    TaxPayable,
}

impl LedgerMappingKey {
    fn storage_parts(&self) -> Result<(&'static str, String), LedgerMappingError> {
        match self {
            Self::Revenue => Ok(("revenue", String::default())),
            Self::Returns => Ok(("returns", String::default())),
            Self::Tender(method) => {
                let method = normalize_method(method)?;
                Ok(("tender", method))
            }
            Self::PayoutExpense => Ok(("expense", String::default())),
            Self::PayoutCash => Ok(("cash", String::default())),
            Self::ReceivableAccount => Ok(("receivable", String::default())),
            Self::PayableAccount => Ok(("payable", String::default())),
            Self::Cogs => Ok(("cogs", String::default())),
            Self::Inventory => Ok(("inventory", String::default())),
            Self::TaxPayable => Ok(("tax", String::default())),
        }
    }
}

/// A persisted mapping from a journal purpose to a ledger account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerAccountMapping {
    /// Stable mapping identifier.
    pub id: String,
    /// Owning tenant identifier.
    pub tenant_id: String,
    /// Required journal currency.
    pub currency: String,
    /// Journal purpose and optional tender method.
    pub key: LedgerMappingKey,
    /// Referenced ledger account identifier.
    pub account_id: String,
    /// Whether this mapping may be resolved for posting.
    pub active: bool,
}

/// Errors from account mapping validation and lookup.
#[derive(Debug, Error, PartialEq)]
pub enum LedgerMappingError {
    /// A required mapping field was blank.
    #[error("ledger mapping field {field} must not be blank")]
    EmptyField {
        /// Name of the missing field.
        field: &'static str,
    },
    /// A mapping key could not be normalized.
    #[error("ledger mapping tender method must not be blank")]
    EmptyTenderMethod,
    /// No active mapping exists for the requested scope and purpose.
    #[error(
        "no active ledger mapping for tenant {tenant_id}, currency {currency}, purpose {purpose}, method {method}"
    )]
    Missing {
        /// Tenant requested by the journal.
        tenant_id: String,
        /// Currency requested by the journal.
        currency: String,
        /// Stored purpose.
        purpose: String,
        /// Stored method, empty for non-tender purposes.
        method: String,
    },
    /// The mapping points to an account outside the requested scope or inactive account.
    #[error(
        "ledger mapping account {account_id} is inactive or mismatched for tenant {tenant_id} and currency {currency}"
    )]
    AccountMismatch {
        /// Account referenced by the mapping.
        account_id: String,
        /// Mapping tenant.
        tenant_id: String,
        /// Mapping currency.
        currency: String,
    },
    /// SQLite rejected a mapping operation.
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
}

fn normalize_method(method: &str) -> Result<String, LedgerMappingError> {
    let method = method.trim().to_ascii_lowercase();
    if method.is_empty() {
        return Err(LedgerMappingError::EmptyTenderMethod);
    }
    Ok(method)
}

fn validate_mapping(mapping: &LedgerAccountMapping) -> Result<(&str, String), LedgerMappingError> {
    for (field, value) in [
        ("id", mapping.id.as_str()),
        ("tenant_id", mapping.tenant_id.as_str()),
        ("currency", mapping.currency.as_str()),
        ("account_id", mapping.account_id.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(LedgerMappingError::EmptyField { field });
        }
    }
    let currency = mapping.currency.trim().to_ascii_uppercase();
    if currency.is_empty() {
        return Err(LedgerMappingError::EmptyField { field: "currency" });
    }
    let (purpose, method) = mapping.key.storage_parts()?;
    Ok((purpose, method))
}

/// Insert or replace an explicit mapping after validating its account scope.
///
/// The account check and mapping write share one SQLite transaction, so a
/// mapping cannot become visible while pointing at a missing, inactive, or
/// cross-tenant account.
pub fn upsert_ledger_account_mapping(
    conn: &Connection,
    mapping: &LedgerAccountMapping,
) -> Result<(), LedgerMappingError> {
    let tx = conn.unchecked_transaction()?;
    upsert_ledger_account_mapping_in_tx(&tx, mapping)?;
    tx.commit()?;
    Ok(())
}

/// Insert or replace a mapping inside a caller-owned transaction.
pub fn upsert_ledger_account_mapping_in_tx(
    tx: &Transaction<'_>,
    mapping: &LedgerAccountMapping,
) -> Result<(), LedgerMappingError> {
    let (purpose, method) = validate_mapping(mapping)?;
    let currency = mapping.currency.trim().to_ascii_uppercase();
    let account_ok: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM ledger_accounts
             WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3 AND active = 1",
            params![mapping.account_id, mapping.tenant_id, currency],
            |row| row.get(0),
        )
        .optional()?;
    if account_ok.is_none() {
        return Err(LedgerMappingError::AccountMismatch {
            account_id: mapping.account_id.clone(),
            tenant_id: mapping.tenant_id.clone(),
            currency,
        });
    }
    tx.execute(
        "INSERT INTO ledger_account_mappings
            (id, tenant_id, currency, purpose, method, account_id, active)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (tenant_id, currency, purpose, method) DO UPDATE SET
            id = excluded.id, account_id = excluded.account_id,
            active = excluded.active, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
        params![
            mapping.id,
            mapping.tenant_id,
            currency,
            purpose,
            method,
            mapping.account_id,
            i64::from(mapping.active),
        ],
    )?;
    Ok(())
}

fn mapping_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LedgerAccountMapping> {
    let purpose: String = row.get(3)?;
    let method: String = row.get(4)?;
    let key = match purpose.as_str() {
        "revenue" if method.is_empty() => LedgerMappingKey::Revenue,
        "returns" if method.is_empty() => LedgerMappingKey::Returns,
        "tender" if !method.trim().is_empty() => LedgerMappingKey::Tender(method),
        "expense" if method.is_empty() => LedgerMappingKey::PayoutExpense,
        "cash" if method.is_empty() => LedgerMappingKey::PayoutCash,
        "receivable" if method.is_empty() => LedgerMappingKey::ReceivableAccount,
        "payable" if method.is_empty() => LedgerMappingKey::PayableAccount,
        "cogs" if method.is_empty() => LedgerMappingKey::Cogs,
        "inventory" if method.is_empty() => LedgerMappingKey::Inventory,
        "tax" if method.is_empty() => LedgerMappingKey::TaxPayable,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let active: i64 = row.get(6)?;
    let active = match active {
        0 => false,
        1 => true,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(LedgerAccountMapping {
        id: row.get(0)?,
        tenant_id: row.get(1)?,
        currency: row.get(2)?,
        key,
        account_id: row.get(5)?,
        active,
    })
}

/// List every mapping for one tenant and currency, including inactive mappings.
///
/// Currency matching uses the same trimmed uppercase form as writes and resolver
/// lookups. Rows are returned in stable purpose and method order.
pub fn list_ledger_account_mappings(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
) -> Result<Vec<LedgerAccountMapping>, LedgerMappingError> {
    let tenant_id = tenant_id.trim();
    if tenant_id.is_empty() {
        return Err(LedgerMappingError::EmptyField { field: "tenant_id" });
    }
    let currency = currency.trim().to_ascii_uppercase();
    if currency.is_empty() {
        return Err(LedgerMappingError::EmptyField { field: "currency" });
    }
    let mut statement = conn.prepare(
        "SELECT id, tenant_id, currency, purpose, method, account_id, active
         FROM ledger_account_mappings
         WHERE tenant_id = ?1 AND currency = ?2
         ORDER BY purpose, method, id",
    )?;
    let rows = statement.query_map(params![tenant_id, currency], mapping_from_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Change whether a scoped mapping may be used for automatic posting.
///
/// The mapping remains available to configuration views and historical data.
/// Returns false when no mapping exists for the requested scope and key.
pub fn set_ledger_account_mapping_active(
    conn: &Connection,
    tenant_id: &str,
    currency: &str,
    key: &LedgerMappingKey,
    active: bool,
) -> Result<bool, LedgerMappingError> {
    let tenant_id = tenant_id.trim();
    if tenant_id.is_empty() {
        return Err(LedgerMappingError::EmptyField { field: "tenant_id" });
    }
    let currency = currency.trim().to_ascii_uppercase();
    if currency.is_empty() {
        return Err(LedgerMappingError::EmptyField { field: "currency" });
    }
    let (purpose, method) = key.storage_parts()?;
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE ledger_account_mappings
         SET active = ?1, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE tenant_id = ?2 AND currency = ?3 AND purpose = ?4 AND method = ?5",
        params![i64::from(active), tenant_id, currency, purpose, method],
    )?;
    tx.commit()?;
    Ok(changed == 1)
}

/// Resolve one active account mapping inside a caller-owned transaction.
pub fn resolve_ledger_account_mapping(
    tx: &Transaction<'_>,
    tenant_id: &str,
    currency: &str,
    key: &LedgerMappingKey,
) -> Result<String, LedgerMappingError> {
    let (purpose, method) = key.storage_parts()?;
    let tenant_id = tenant_id.trim();
    let currency = currency.trim().to_ascii_uppercase();
    if tenant_id.is_empty() {
        return Err(LedgerMappingError::EmptyField { field: "tenant_id" });
    }
    if currency.is_empty() {
        return Err(LedgerMappingError::EmptyField { field: "currency" });
    }
    let account_id: Option<String> = tx
        .query_row(
            "SELECT m.account_id
             FROM ledger_account_mappings m
             JOIN ledger_accounts a ON a.id = m.account_id
             WHERE m.tenant_id = ?1 AND m.currency = ?2
               AND m.purpose = ?3 AND m.method = ?4
               AND m.active = 1 AND a.tenant_id = ?1
               AND a.currency = ?2 AND a.active = 1",
            params![tenant_id, currency, purpose, method],
            |row| row.get(0),
        )
        .optional()?;
    account_id.ok_or_else(|| LedgerMappingError::Missing {
        tenant_id: tenant_id.to_owned(),
        currency,
        purpose: purpose.to_owned(),
        method,
    })
}

#[cfg(test)]
#[path = "ledger_mapping_tests.rs"]
mod tests;
