//! Pure general-ledger posting contracts and double-entry invariants.
//! Journal validation runs before persistence; amounts are positive integer minor units.
//!
//! Moved here from `kasirmu-core` on 2026-12-30 (core-ceiling extraction,
//! no behaviour change): pure domain types with no database access, so
//! they belong in this tier; `kasirmu_core::ledger` paths are unchanged
//! via re-export.

use thiserror::Error;

/// General-ledger chart-of-accounts class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountType {
    /// Resources controlled by the business.
    Asset,
    /// Obligations owed by the business.
    Liability,
    /// Owner residual interest.
    Equity,
    /// Ordinary income.
    Revenue,
    /// Direct cost of goods sold.
    CostOfGoodsSold,
    /// Operating or indirect cost.
    Expense,
}
impl AccountType {
    /// Return the stable storage key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asset => "asset",
            Self::Liability => "liability",
            Self::Equity => "equity",
            Self::Revenue => "revenue",
            Self::CostOfGoodsSold => "cost_of_goods_sold",
            Self::Expense => "expense",
        }
    }

    /// Return the debit or credit side that normally increases this class.
    pub const fn normal_direction(self) -> EntryDirection {
        match self {
            Self::Asset | Self::CostOfGoodsSold | Self::Expense => EntryDirection::Debit,
            Self::Liability | Self::Equity | Self::Revenue => EntryDirection::Credit,
        }
    }
}

/// One tenant-scoped chart-of-accounts entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// Stable account identifier.
    pub id: String,
    /// Owning tenant identifier.
    pub tenant_id: String,
    /// Human-facing account code, unique within the tenant.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Accounting class.
    pub account_type: AccountType,
    /// ISO currency code.
    pub currency: String,
    /// Optional parent account identifier.
    pub parent_id: Option<String>,
    /// Whether new postings may use this account.
    pub active: bool,
}

/// Validate a chart-of-accounts entry before persistence.
pub fn validate_account(account: &Account) -> Result<(), LedgerError> {
    for (field, value) in [
        ("id", &account.id),
        ("tenant_id", &account.tenant_id),
        ("code", &account.code),
        ("name", &account.name),
        ("currency", &account.currency),
    ] {
        if value.trim().is_empty() {
            return Err(LedgerError::EmptyAccountField { field });
        }
    }
    if account.parent_id.as_deref() == Some(account.id.as_str()) {
        return Err(LedgerError::SelfParent);
    }
    Ok(())
}

/// The side of a double-entry line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryDirection {
    /// Increase the debit side.
    Debit,
    /// Increase the credit side.
    Credit,
}

/// One positive monetary posting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalLine {
    /// Chart-of-accounts identifier.
    pub account_id: String,
    /// ISO currency code.
    pub currency: String,
    /// Positive minor-unit amount.
    pub amount_minor: i64,
    /// Debit or credit direction.
    pub direction: EntryDirection,
}

/// A source event and its complete journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Journal {
    /// Stable journal identifier.
    pub id: String,
    /// Owning tenant identifier.
    pub tenant_id: String,
    /// Source event kind for idempotency.
    pub source_type: String,
    /// Source event identifier for idempotency.
    pub source_id: String,
    /// Human-readable posting explanation.
    pub description: String,
    /// Lines that must balance.
    pub lines: Vec<JournalLine>,
}

/// Posting-contract violations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum LedgerError {
    /// A required account field was blank.
    #[error("account {field} must not be empty")]
    EmptyAccountField {
        /// Blank account field name.
        field: &'static str,
    },
    /// An account cannot be its own parent.
    #[error("account cannot be its own parent")]
    SelfParent,
    /// A required journal identity field was blank.
    #[error("journal {field} must not be empty")]
    EmptyJournalField {
        /// Blank field name.
        field: &'static str,
    },
    /// Fewer than two lines were supplied.
    #[error("journal must contain at least two lines")]
    TooFewLines,
    /// A line account was blank.
    #[error("journal line {index} account_id must not be empty")]
    EmptyAccountId {
        /// Zero-based line index.
        index: usize,
    },
    /// A line currency was blank.
    #[error("journal line {index} currency must not be empty")]
    EmptyCurrency {
        /// Zero-based line index.
        index: usize,
    },
    /// A line amount was not positive.
    #[error("journal line {index} amount must be positive")]
    NonPositiveAmount {
        /// Zero-based line index.
        index: usize,
    },
    /// Lines used different currencies.
    #[error("journal lines must use one currency")]
    MixedCurrencies,
    /// Debit and credit totals differed.
    #[error("journal is unbalanced: debits {debits} != credits {credits}")]
    Unbalanced {
        /// Debit total in minor units.
        debits: i64,
        /// Credit total in minor units.
        credits: i64,
    },
    /// A debit or credit total exceeded the representable minor-unit range.
    #[error("journal line {index} amount total overflow")]
    AmountOverflow {
        /// Zero-based line index that overflowed its side total.
        index: usize,
    },
}

impl Journal {
    /// Build a balanced journal that reverses every line in this journal.
    ///
    /// The caller supplies a new journal identity and source key. The original
    /// journal is validated before its debit and credit directions are inverted.
    pub fn reversal(
        &self,
        id: String,
        source_type: String,
        source_id: String,
        description: String,
    ) -> Result<Self, LedgerError> {
        self.validate()?;
        Ok(Self {
            id,
            tenant_id: self.tenant_id.clone(),
            source_type,
            source_id,
            description,
            lines: self
                .lines
                .iter()
                .map(|line| JournalLine {
                    account_id: line.account_id.clone(),
                    currency: line.currency.clone(),
                    amount_minor: line.amount_minor,
                    direction: match line.direction {
                        EntryDirection::Debit => EntryDirection::Credit,
                        EntryDirection::Credit => EntryDirection::Debit,
                    },
                })
                .collect(),
        })
    }

    /// Validate identity, line shape, currency, positivity, and balance.
    pub fn validate(&self) -> Result<(), LedgerError> {
        for (field, value) in [
            ("id", &self.id),
            ("tenant_id", &self.tenant_id),
            ("source_type", &self.source_type),
            ("source_id", &self.source_id),
        ] {
            if value.trim().is_empty() {
                return Err(LedgerError::EmptyJournalField { field });
            }
        }
        if self.lines.len() < 2 {
            return Err(LedgerError::TooFewLines);
        }
        let currency = self.lines[0].currency.trim();
        if currency.is_empty() {
            return Err(LedgerError::EmptyCurrency { index: 0 });
        }
        let (mut debits, mut credits) = (0_i64, 0_i64);
        for (index, line) in self.lines.iter().enumerate() {
            if line.account_id.trim().is_empty() {
                return Err(LedgerError::EmptyAccountId { index });
            }
            if line.currency.trim().is_empty() {
                return Err(LedgerError::EmptyCurrency { index });
            }
            if line.currency.trim() != currency {
                return Err(LedgerError::MixedCurrencies);
            }
            if line.amount_minor <= 0 {
                return Err(LedgerError::NonPositiveAmount { index });
            }
            match line.direction {
                EntryDirection::Debit => {
                    debits = debits
                        .checked_add(line.amount_minor)
                        .ok_or(LedgerError::AmountOverflow { index })?;
                }
                EntryDirection::Credit => {
                    credits = credits
                        .checked_add(line.amount_minor)
                        .ok_or(LedgerError::AmountOverflow { index })?;
                }
            }
        }
        if debits != credits {
            return Err(LedgerError::Unbalanced { debits, credits });
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
