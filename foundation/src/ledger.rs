//! Pure general-ledger posting contracts and double-entry invariants.
//! Journal validation runs before persistence; amounts are positive integer minor units.
//!
//! Moved here from `kasirmu-core` on 2026-12-30 (core-ceiling extraction,
//! no behaviour change): pure domain types with no database access, so
//! they belong in this tier; `kasirmu_core::ledger` paths are unchanged
//! via re-export.

use std::collections::BTreeMap;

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

    /// Parse the stable storage key, refusing any other stored value.
    pub fn from_stored(value: &str) -> Option<Self> {
        Some(match value {
            "asset" => Self::Asset,
            "liability" => Self::Liability,
            "equity" => Self::Equity,
            "revenue" => Self::Revenue,
            "cost_of_goods_sold" => Self::CostOfGoodsSold,
            "expense" => Self::Expense,
            _ => return None,
        })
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

impl EntryDirection {
    /// Return the stable storage key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Debit => "debit",
            Self::Credit => "credit",
        }
    }

    /// Parse the stable storage key, refusing any other stored value.
    pub fn from_stored(value: &str) -> Option<Self> {
        match value {
            "debit" => Some(Self::Debit),
            "credit" => Some(Self::Credit),
            _ => None,
        }
    }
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
    /// A sale tender did not name a payment method.
    #[error("sale tender {index} method must not be empty")]
    EmptyTenderMethod {
        /// Zero-based tender index.
        index: usize,
    },
    /// A sale tender amount was not positive.
    #[error("sale tender {index} amount must be positive")]
    NonPositiveTender {
        /// Zero-based tender index.
        index: usize,
    },
    /// No ledger account was configured for a sale tender method.
    #[error("sale tender account is not configured for method {method}")]
    MissingTenderAccount {
        /// Normalized tender method.
        method: String,
    },
    /// A persisted payment used a different currency than its sale.
    #[error("sale payment currency {currency} differs from sale currency {expected}")]
    TenderCurrencyMismatch {
        /// Payment currency read from persistence.
        currency: String,
        /// Sale currency read from persistence.
        expected: String,
    },
    /// Tender amounts did not equal the persisted sale total.
    #[error("sale total {expected} differs from tender total {tendered}")]
    SaleTotalMismatch {
        /// Persisted sale total in minor units.
        expected: i64,
        /// Sum of tender amounts in minor units.
        tendered: i64,
    },
}

/// One tender included in a sale settlement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleTender {
    /// Payment method key used to resolve the configured ledger account.
    pub method: String,
    /// Tender amount in sale currency minor units.
    pub amount_minor: i64,
}

/// Optional cost-of-goods pair attached to a sale or refund journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalCost {
    /// Total recorded cost of the goods moved, in minor units.
    pub cost_minor: i64,
    /// Cost-of-goods-sold account.
    pub cogs_account_id: String,
    /// Inventory account.
    pub inventory_account_id: String,
}

/// Optional tax pair attached to a sale journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalTax {
    /// Tax collected on the sale, in minor units.
    pub tax_minor: i64,
    /// Tax payable account.
    pub tax_account_id: String,
}

/// Inputs for [`sale_journal`]: one sale settlement and its explicit
/// tender-to-account mapping. Named fields keep the many same-typed
/// identifiers (tenant, sale, currency, accounts) from being transposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaleJournalParams<'a> {
    /// Owning tenant identifier.
    pub tenant_id: &'a str,
    /// Source sale identifier.
    pub sale_id: &'a str,
    /// ISO currency code shared by every line.
    pub currency: &'a str,
    /// Persisted sale total in minor units; tenders must sum to it.
    pub sale_total_minor: i64,
    /// Tenders included in the settlement.
    pub tenders: &'a [SaleTender],
    /// Configured revenue account credited for the sale total.
    pub revenue_account_id: &'a str,
    /// Tender method (trimmed lowercase) to ledger account identifier.
    pub tender_accounts: &'a BTreeMap<String, String>,
}

/// Build a balanced sale journal from explicit tender-to-account mappings.
///
/// Every tender becomes a debit line and the configured revenue account receives
/// one credit for the persisted sale total. Mapping keys are normalized to
/// lowercase ASCII before lookup; no account identifier is guessed.
pub fn sale_journal(params: SaleJournalParams<'_>) -> Result<Journal, LedgerError> {
    let SaleJournalParams {
        tenant_id,
        sale_id,
        currency,
        sale_total_minor,
        tenders,
        revenue_account_id,
        tender_accounts,
    } = params;
    sale_journal_with_adjustments(
        tenant_id,
        sale_id,
        currency,
        sale_total_minor,
        tenders,
        revenue_account_id,
        tender_accounts,
        None,
        None,
    )
}

/// Build a sale journal including optional cost-of-goods and tax pairs.
///
/// Every tender becomes a debit line. The revenue account is credited for the
/// sale total minus any supplied tax, the tax payable account for the tax
/// itself, and a supplied cost debits cost of goods sold against inventory for
/// the recorded cost of the goods the sale moved. Both pairs are optional so a
/// store that has not configured them keeps the plain tender/revenue journal.
#[allow(clippy::too_many_arguments)]
pub fn sale_journal_with_adjustments(
    tenant_id: &str,
    sale_id: &str,
    currency: &str,
    sale_total_minor: i64,
    tenders: &[SaleTender],
    revenue_account_id: &str,
    tender_accounts: &BTreeMap<String, String>,
    cost: Option<&JournalCost>,
    tax: Option<&JournalTax>,
) -> Result<Journal, LedgerError> {
    let mut tendered_minor = 0_i64;
    let mut lines = Vec::with_capacity(tenders.len() + 1);
    for (index, tender) in tenders.iter().enumerate() {
        let method = tender.method.trim().to_ascii_lowercase();
        if method.is_empty() {
            return Err(LedgerError::EmptyTenderMethod { index });
        }
        if tender.amount_minor <= 0 {
            return Err(LedgerError::NonPositiveTender { index });
        }
        tendered_minor = tendered_minor
            .checked_add(tender.amount_minor)
            .ok_or(LedgerError::AmountOverflow { index })?;
        let account_id = tender_accounts
            .get(&method)
            .filter(|account_id| !account_id.trim().is_empty())
            .ok_or(LedgerError::MissingTenderAccount { method })?;
        lines.push(JournalLine {
            account_id: account_id.clone(),
            currency: currency.to_owned(),
            amount_minor: tender.amount_minor,
            direction: EntryDirection::Debit,
        });
    }
    if sale_total_minor <= 0 || tendered_minor != sale_total_minor {
        return Err(LedgerError::SaleTotalMismatch {
            expected: sale_total_minor,
            tendered: tendered_minor,
        });
    }
    let tax_minor = match tax {
        Some(tax) if tax.tax_minor < 0 => {
            return Err(LedgerError::NonPositiveAmount { index: lines.len() });
        }
        Some(tax) => tax.tax_minor,
        None => 0,
    };
    let revenue_minor = sale_total_minor
        .checked_sub(tax_minor)
        .ok_or(LedgerError::AmountOverflow { index: 0 })?;
    if tax_minor > 0 {
        let tax = tax.expect("a positive tax amount came from a tax pair");
        lines.push(JournalLine {
            account_id: tax.tax_account_id.clone(),
            currency: currency.to_owned(),
            amount_minor: tax_minor,
            direction: EntryDirection::Credit,
        });
    }
    if revenue_minor > 0 {
        lines.push(JournalLine {
            account_id: revenue_account_id.to_owned(),
            currency: currency.to_owned(),
            amount_minor: revenue_minor,
            direction: EntryDirection::Credit,
        });
    }
    if let Some(cost) = cost {
        if cost.cost_minor > 0 {
            lines.push(JournalLine {
                account_id: cost.cogs_account_id.clone(),
                currency: currency.to_owned(),
                amount_minor: cost.cost_minor,
                direction: EntryDirection::Debit,
            });
            lines.push(JournalLine {
                account_id: cost.inventory_account_id.clone(),
                currency: currency.to_owned(),
                amount_minor: cost.cost_minor,
                direction: EntryDirection::Credit,
            });
        } else if cost.cost_minor < 0 {
            return Err(LedgerError::NonPositiveAmount { index: lines.len() });
        }
    }
    let journal = Journal {
        id: format!("sale:{sale_id}"),
        tenant_id: tenant_id.to_owned(),
        source_type: "sale".into(),
        source_id: sale_id.to_owned(),
        description: format!("Sale {sale_id}"),
        lines,
    };
    journal.validate()?;
    Ok(journal)
}

/// Inputs for [`refund_journal`]: one refund settlement and its explicit
/// tender-to-account mapping. Named fields keep the many same-typed
/// identifiers (tenant, refund, sale, currency, accounts) from being
/// transposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefundJournalParams<'a> {
    /// Owning tenant identifier.
    pub tenant_id: &'a str,
    /// Source refund identifier.
    pub refund_id: &'a str,
    /// Sale the refund reverses, named in the journal description.
    pub sale_id: &'a str,
    /// ISO currency code shared by every line.
    pub currency: &'a str,
    /// Refund total in minor units; tenders must sum to it.
    pub refund_total_minor: i64,
    /// Caller-allocated tender reversal; partial refunds state their own.
    pub tenders: &'a [SaleTender],
    /// Configured sales-returns account debited for the refund total.
    pub returns_account_id: &'a str,
    /// Tender method (trimmed lowercase) to ledger account identifier.
    pub tender_accounts: &'a BTreeMap<String, String>,
}

/// Build a balanced refund journal from explicit tender-to-account mappings.
///
/// The configured returns account receives one debit and each tender account
/// receives a credit. The tender amounts must equal the refund total; no account
/// identifier is inferred from a payment method.
pub fn refund_journal(params: RefundJournalParams<'_>) -> Result<Journal, LedgerError> {
    let RefundJournalParams {
        tenant_id,
        refund_id,
        sale_id,
        currency,
        refund_total_minor,
        tenders,
        returns_account_id,
        tender_accounts,
    } = params;
    refund_journal_with_cost(
        tenant_id,
        refund_id,
        sale_id,
        currency,
        refund_total_minor,
        tenders,
        returns_account_id,
        tender_accounts,
        None,
    )
}

/// Build a refund journal including the cost of the goods returned to stock.
///
/// The journal is the mirror of the sale: the returns account is debited against
/// the tenders, and a supplied cost debits inventory against cost of goods sold
/// for the recorded cost of the returned units.
#[allow(clippy::too_many_arguments)]
pub fn refund_journal_with_cost(
    tenant_id: &str,
    refund_id: &str,
    sale_id: &str,
    currency: &str,
    refund_total_minor: i64,
    tenders: &[SaleTender],
    returns_account_id: &str,
    tender_accounts: &BTreeMap<String, String>,
    cost: Option<&JournalCost>,
) -> Result<Journal, LedgerError> {
    let mut tendered_minor = 0_i64;
    let mut credit_lines = Vec::with_capacity(tenders.len());
    for (index, tender) in tenders.iter().enumerate() {
        let method = tender.method.trim().to_ascii_lowercase();
        if method.is_empty() {
            return Err(LedgerError::EmptyTenderMethod { index });
        }
        if tender.amount_minor <= 0 {
            return Err(LedgerError::NonPositiveTender { index });
        }
        tendered_minor = tendered_minor
            .checked_add(tender.amount_minor)
            .ok_or(LedgerError::AmountOverflow { index })?;
        let account_id = tender_accounts
            .get(&method)
            .filter(|account_id| !account_id.trim().is_empty())
            .ok_or(LedgerError::MissingTenderAccount { method })?;
        credit_lines.push(JournalLine {
            account_id: account_id.clone(),
            currency: currency.to_owned(),
            amount_minor: tender.amount_minor,
            direction: EntryDirection::Credit,
        });
    }
    if refund_total_minor <= 0 || tendered_minor != refund_total_minor {
        return Err(LedgerError::SaleTotalMismatch {
            expected: refund_total_minor,
            tendered: tendered_minor,
        });
    }

    let mut lines = Vec::with_capacity(credit_lines.len() + 1);
    lines.push(JournalLine {
        account_id: returns_account_id.to_owned(),
        currency: currency.to_owned(),
        amount_minor: refund_total_minor,
        direction: EntryDirection::Debit,
    });
    lines.extend(credit_lines);
    if let Some(cost) = cost {
        if cost.cost_minor > 0 {
            lines.push(JournalLine {
                account_id: cost.inventory_account_id.clone(),
                currency: currency.to_owned(),
                amount_minor: cost.cost_minor,
                direction: EntryDirection::Debit,
            });
            lines.push(JournalLine {
                account_id: cost.cogs_account_id.clone(),
                currency: currency.to_owned(),
                amount_minor: cost.cost_minor,
                direction: EntryDirection::Credit,
            });
        } else if cost.cost_minor < 0 {
            return Err(LedgerError::NonPositiveAmount { index: lines.len() });
        }
    }
    let journal = Journal {
        id: format!("refund:{refund_id}"),
        tenant_id: tenant_id.to_owned(),
        source_type: "refund".into(),
        source_id: refund_id.to_owned(),
        description: format!("Refund {refund_id} for sale {sale_id}"),
        lines,
    };
    journal.validate()?;
    Ok(journal)
}

/// Build the journal for one receivable (customer debt) settlement.
///
/// The tender account the money arrived in is debited and the receivable
/// control account is credited. Collecting debt is not revenue, so no revenue
/// account is touched here.
pub fn receivable_payment_journal(
    tenant_id: &str,
    payment_id: &str,
    receivable_id: &str,
    currency: &str,
    amount_minor: i64,
    tender_account_id: &str,
    receivable_account_id: &str,
) -> Result<Journal, LedgerError> {
    if amount_minor <= 0 {
        return Err(LedgerError::NonPositiveAmount { index: 0 });
    }
    let journal = Journal {
        id: format!("receivable_payment:{payment_id}"),
        tenant_id: tenant_id.to_owned(),
        source_type: "receivable_payment".into(),
        source_id: payment_id.to_owned(),
        description: format!("Receivable collection {payment_id} for {receivable_id}"),
        lines: vec![
            JournalLine {
                account_id: tender_account_id.to_owned(),
                currency: currency.to_owned(),
                amount_minor,
                direction: EntryDirection::Debit,
            },
            JournalLine {
                account_id: receivable_account_id.to_owned(),
                currency: currency.to_owned(),
                amount_minor,
                direction: EntryDirection::Credit,
            },
        ],
    };
    journal.validate()?;
    Ok(journal)
}

/// Build the journal for one payable (vendor bill) settlement.
///
/// The payable control account is debited and the tender account the money left
/// from is credited. Settling a bill reduces what the store owes; it is not an
/// expense at this point, because the expense belongs to the original purchase.
pub fn payable_payment_journal(
    tenant_id: &str,
    payment_id: &str,
    payable_id: &str,
    currency: &str,
    amount_minor: i64,
    payable_account_id: &str,
    tender_account_id: &str,
) -> Result<Journal, LedgerError> {
    if amount_minor <= 0 {
        return Err(LedgerError::NonPositiveAmount { index: 0 });
    }
    let journal = Journal {
        id: format!("payable_payment:{payment_id}"),
        tenant_id: tenant_id.to_owned(),
        source_type: "payable_payment".into(),
        source_id: payment_id.to_owned(),
        description: format!("Payable settlement {payment_id} for {payable_id}"),
        lines: vec![
            JournalLine {
                account_id: payable_account_id.to_owned(),
                currency: currency.to_owned(),
                amount_minor,
                direction: EntryDirection::Debit,
            },
            JournalLine {
                account_id: tender_account_id.to_owned(),
                currency: currency.to_owned(),
                amount_minor,
                direction: EntryDirection::Credit,
            },
        ],
    };
    journal.validate()?;
    Ok(journal)
}

/// Build the balanced journal for one cash payout (safe drop).
///
/// Cash leaving the drawer debits the configured expense account and credits
/// the configured cash account for the same amount. Both accounts are explicit
/// inputs: no identifier is inferred from the payout reason.
pub fn payout_journal(
    tenant_id: &str,
    payout_id: &str,
    currency: &str,
    amount_minor: i64,
    reason: &str,
    expense_account_id: &str,
    cash_account_id: &str,
) -> Result<Journal, LedgerError> {
    if amount_minor <= 0 {
        return Err(LedgerError::NonPositiveAmount { index: 0 });
    }
    let description = match crate::identity::trimmed_identity_ref(Some(reason)) {
        None => format!("Cash payout {payout_id}"),
        Some(reason) => format!("Cash payout {payout_id}: {reason}"),
    };
    let journal = Journal {
        id: format!("payout:{payout_id}"),
        tenant_id: tenant_id.to_owned(),
        source_type: "cash_payout".into(),
        source_id: payout_id.to_owned(),
        description,
        lines: vec![
            JournalLine {
                account_id: expense_account_id.to_owned(),
                currency: currency.to_owned(),
                amount_minor,
                direction: EntryDirection::Debit,
            },
            JournalLine {
                account_id: cash_account_id.to_owned(),
                currency: currency.to_owned(),
                amount_minor,
                direction: EntryDirection::Credit,
            },
        ],
    };
    journal.validate()?;
    Ok(journal)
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
