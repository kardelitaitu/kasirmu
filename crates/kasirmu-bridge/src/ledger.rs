//! General-ledger command bodies for the Tauri shells.
//!
//! Exposes the chart of accounts, ledger account mappings, and the three
//! financial statements over the session's store database. Every command is
//! store-scoped (ADR #7): the store is resolved from the session token, reads
//! are gated on settings:read, and edits on settings:edit.
//!
//! Ledger accounts and mappings live per tenant and currency inside the store
//! database, so the currency reported back is always the store's configured
//! default currency. Posting itself remains opt-in: a tenant with an active
//! revenue mapping posts journals at checkout, and one without it keeps the
//! legacy behaviour exactly.

use chrono::{Duration, NaiveDate, SecondsFormat, TimeZone, Utc};
use kasirmu_core::ledger::Account;
use kasirmu_core::ledger_journals::{JournalDetail, journal_detail, reverse_journal};
use kasirmu_core::ledger_mapping::{
    LedgerAccountMapping, LedgerMappingKey, list_ledger_account_mappings,
    set_ledger_account_mapping_active, upsert_ledger_account_mapping,
};
use kasirmu_core::ledger_periods::{LedgerPeriod, close_period, list_periods, reopen_period};
use kasirmu_core::ledger_reports::{
    BalanceSheet, IncomeStatement, TrialBalanceRow, balance_sheet, income_statement, trial_balance,
};
use kasirmu_core::ledger_seed::seed_chart_of_accounts;
use kasirmu_core::ledger_store::{JournalSummary, PostStatus, list_accounts, list_journals};
use kasirmu_core::{Settings, permissions};
use serde::{Deserialize, Serialize};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

const DEFAULT_TENANT_ID: &str = "default";

/// The store's configured reporting currency, normalised for ledger queries.
fn store_currency(conn: &rusqlite::Connection) -> Result<String, BridgeError> {
    let currency = Settings::get_default_currency(conn)?.unwrap_or_else(|| "IDR".to_string());
    let currency = currency.trim().to_ascii_uppercase();
    if currency.is_empty() {
        return Err(BridgeError::Invalid(
            "the store has no configured currency".into(),
        ));
    }
    Ok(currency)
}

/// Map a ledger domain error into the shell's error type.
fn ledger_error(error: impl std::fmt::Display) -> BridgeError {
    BridgeError::Invalid(error.to_string())
}

/// One chart-of-accounts entry on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerAccountDto {
    /// Stable account identifier.
    pub id: String,
    /// Human-facing account code.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Accounting class as stored (asset, revenue, …).
    pub account_type: String,
    /// Currency of the account.
    pub currency: String,
    /// Optional parent account for hierarchy.
    pub parent_id: Option<String>,
    /// Whether the account may receive postings.
    pub active: bool,
}

impl LedgerAccountDto {
    fn from_account(account: Account) -> Self {
        Self {
            id: account.id,
            code: account.code,
            name: account.name,
            account_type: account.account_type.as_str().to_string(),
            currency: account.currency,
            parent_id: account.parent_id,
            active: account.active,
        }
    }
}

/// One persisted posting mapping on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerMappingDto {
    /// Stable mapping identifier.
    pub id: String,
    /// Currency the mapping applies to.
    pub currency: String,
    /// Stored purpose (revenue, returns, tender).
    pub purpose: String,
    /// Tender method for tender mappings; empty otherwise.
    pub method: String,
    /// Referenced account identifier.
    pub account_id: String,
    /// Whether the mapping may be used for automatic posting.
    pub active: bool,
}

/// The stored purpose and tender method for one typed mapping key.
fn key_parts(key: &LedgerMappingKey) -> (String, String) {
    match key {
        LedgerMappingKey::Revenue => ("revenue".to_string(), String::default()),
        LedgerMappingKey::Returns => ("returns".to_string(), String::default()),
        LedgerMappingKey::Tender(method) => ("tender".to_string(), method.clone()),
        LedgerMappingKey::PayoutExpense => ("expense".to_string(), String::default()),
        LedgerMappingKey::PayoutCash => ("cash".to_string(), String::default()),
        LedgerMappingKey::ReceivableAccount => ("receivable".to_string(), String::default()),
        LedgerMappingKey::PayableAccount => ("payable".to_string(), String::default()),
        LedgerMappingKey::Cogs => ("cogs".to_string(), String::default()),
        LedgerMappingKey::Inventory => ("inventory".to_string(), String::default()),
        LedgerMappingKey::TaxPayable => ("tax".to_string(), String::default()),
    }
}

impl LedgerMappingDto {
    fn from_mapping(mapping: LedgerAccountMapping) -> Self {
        let (purpose, method) = key_parts(&mapping.key);
        Self {
            id: mapping.id,
            currency: mapping.currency,
            purpose,
            method,
            account_id: mapping.account_id,
            active: mapping.active,
        }
    }
}

/// Arguments for creating or replacing one mapping.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpsertLedgerMappingArgs {
    /// Journal purpose: revenue, returns, or tender.
    pub purpose: String,
    /// Tender method; required for tender and refused otherwise.
    #[serde(default)]
    pub method: Option<String>,
    /// Ledger account the purpose posts to.
    pub account_id: String,
}

/// Arguments for enabling or disabling one mapping.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SetLedgerMappingActiveArgs {
    /// Journal purpose: revenue, returns, or tender.
    pub purpose: String,
    /// Tender method; required for tender and refused otherwise.
    #[serde(default)]
    pub method: Option<String>,
    /// Desired active flag.
    pub active: bool,
}

/// Parse the wire purpose and method into a typed mapping key.
fn mapping_key(purpose: &str, method: Option<&str>) -> Result<LedgerMappingKey, BridgeError> {
    let method = method.unwrap_or_default().trim().to_string();
    match purpose.trim().to_ascii_lowercase().as_str() {
        "revenue" if method.is_empty() => Ok(LedgerMappingKey::Revenue),
        "returns" if method.is_empty() => Ok(LedgerMappingKey::Returns),
        "expense" if method.is_empty() => Ok(LedgerMappingKey::PayoutExpense),
        "cash" if method.is_empty() => Ok(LedgerMappingKey::PayoutCash),
        "receivable" if method.is_empty() => Ok(LedgerMappingKey::ReceivableAccount),
        "payable" if method.is_empty() => Ok(LedgerMappingKey::PayableAccount),
        "cogs" if method.is_empty() => Ok(LedgerMappingKey::Cogs),
        "inventory" if method.is_empty() => Ok(LedgerMappingKey::Inventory),
        "tax" if method.is_empty() => Ok(LedgerMappingKey::TaxPayable),
        "tender" if !method.is_empty() => Ok(LedgerMappingKey::Tender(method)),
        "revenue" | "returns" | "expense" | "cash" | "receivable" | "payable" | "cogs"
        | "inventory" | "tax" => Err(BridgeError::Invalid(
            "this purpose does not take a tender method".into(),
        )),
        "tender" => Err(BridgeError::Invalid(
            "a tender mapping requires a payment method".into(),
        )),
        other => Err(BridgeError::Invalid(format!(
            "unknown ledger mapping purpose {other:?}: expected revenue, returns, tender, expense, cash, receivable, payable, cogs, inventory, or tax"
        ))),
    }
}

/// One trial-balance row on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TrialBalanceDto {
    /// Account identifier.
    pub account_id: String,
    /// Human-facing account code.
    pub account_code: String,
    /// Display name.
    pub account_name: String,
    /// Currency of the totals.
    pub currency: String,
    /// Total debits in minor units.
    pub debit_minor: i64,
    /// Total credits in minor units.
    pub credit_minor: i64,
}

impl TrialBalanceDto {
    fn from_row(row: TrialBalanceRow) -> Self {
        Self {
            account_id: row.account_id,
            account_code: row.account_code,
            account_name: row.account_name,
            currency: row.currency,
            debit_minor: row.debit_minor,
            credit_minor: row.credit_minor,
        }
    }
}

/// One income-statement row on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerIncomeStatementRowDto {
    /// Account identifier.
    pub account_id: String,
    /// Human-facing account code.
    pub account_code: String,
    /// Display name.
    pub account_name: String,
    /// Revenue, cost of goods sold, or expense.
    pub account_type: String,
    /// Currency of the total.
    pub currency: String,
    /// Balance in the account's normal direction, in minor units.
    pub balance_minor: i64,
}

/// Income statement totals on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerIncomeStatementDto {
    /// Per-account rows.
    pub rows: Vec<LedgerIncomeStatementRowDto>,
    /// Total revenue in minor units.
    pub total_revenue_minor: i64,
    /// Total cost of goods sold in minor units.
    pub total_cost_of_goods_sold_minor: i64,
    /// Total operating expenses in minor units.
    pub total_expense_minor: i64,
    /// Revenue less COGS and expenses in minor units.
    pub net_income_minor: i64,
    /// Reporting currency.
    pub currency: String,
}

impl LedgerIncomeStatementDto {
    fn from_statement(statement: IncomeStatement, currency: String) -> Self {
        Self {
            rows: statement
                .rows
                .into_iter()
                .map(|row| LedgerIncomeStatementRowDto {
                    account_id: row.account_id,
                    account_code: row.account_code,
                    account_name: row.account_name,
                    account_type: row.account_type.as_str().to_string(),
                    currency: row.currency,
                    balance_minor: row.balance_minor,
                })
                .collect(),
            total_revenue_minor: statement.total_revenue_minor,
            total_cost_of_goods_sold_minor: statement.total_cost_of_goods_sold_minor,
            total_expense_minor: statement.total_expense_minor,
            net_income_minor: statement.net_income_minor,
            currency,
        }
    }
}

/// One balance-sheet row on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerBalanceSheetRowDto {
    /// Account identifier.
    pub account_id: String,
    /// Human-facing account code.
    pub account_code: String,
    /// Display name.
    pub account_name: String,
    /// Asset, liability, or equity.
    pub account_type: String,
    /// Currency of the total.
    pub currency: String,
    /// Balance in the account's normal direction, in minor units.
    pub balance_minor: i64,
}

/// Balance-sheet totals on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerBalanceSheetDto {
    /// Per-account rows.
    pub rows: Vec<LedgerBalanceSheetRowDto>,
    /// Total assets in minor units.
    pub total_assets_minor: i64,
    /// Total liabilities in minor units.
    pub total_liabilities_minor: i64,
    /// Total posted equity in minor units.
    pub total_equity_minor: i64,
    /// Net income earned in the period, in minor units.
    pub current_net_income_minor: i64,
    /// Liabilities plus equity plus net income, in minor units.
    pub total_liabilities_and_equity_minor: i64,
    /// Reporting currency.
    pub currency: String,
}

impl LedgerBalanceSheetDto {
    fn from_sheet(sheet: BalanceSheet, currency: String) -> Self {
        Self {
            rows: sheet
                .rows
                .into_iter()
                .map(|row| LedgerBalanceSheetRowDto {
                    account_id: row.account_id,
                    account_code: row.account_code,
                    account_name: row.account_name,
                    account_type: row.account_type.as_str().to_string(),
                    currency: row.currency,
                    balance_minor: row.balance_minor,
                })
                .collect(),
            total_assets_minor: sheet.total_assets_minor,
            total_liabilities_minor: sheet.total_liabilities_minor,
            total_equity_minor: sheet.total_equity_minor,
            current_net_income_minor: sheet.current_net_income_minor,
            total_liabilities_and_equity_minor: sheet.total_liabilities_and_equity_minor,
            currency,
        }
    }
}

/// Parse a YYYY-MM-DD reporting date into the start of that UTC day.
fn day_start(date: &str) -> Result<chrono::DateTime<Utc>, BridgeError> {
    let parsed = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d")
        .map_err(|_| BridgeError::Invalid(format!("invalid date {date:?}: expected YYYY-MM-DD")))?;
    // INVARIANT: 00:00:00 is a valid time on every NaiveDate, so
    // and_hms_opt(0, 0, 0) cannot return None for a parsed date.
    Ok(Utc.from_utc_datetime(&parsed.and_hms_opt(0, 0, 0).expect("midnight is valid")))
}

/// RFC-3339 text the ledger stores for posting timestamps.
fn instant_text(instant: chrono::DateTime<Utc>) -> String {
    instant.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// List the store tenant's chart of accounts for the store currency.
pub async fn list_ledger_accounts_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<LedgerAccountDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let accounts = list_accounts(&db, DEFAULT_TENANT_ID, &currency).map_err(ledger_error)?;
    Ok(accounts
        .into_iter()
        .map(LedgerAccountDto::from_account)
        .collect())
}

/// Seed the standard chart of accounts for the store currency.
///
/// Idempotent: existing accounts are preserved and the return value counts only
/// rows created by this call.
pub async fn seed_ledger_chart_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<u32, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let created =
        seed_chart_of_accounts(&db, DEFAULT_TENANT_ID, &currency).map_err(ledger_error)?;
    Ok(u32::try_from(created).unwrap_or(u32::MAX))
}

/// List every mapping for the store currency, including inactive ones.
pub async fn list_ledger_mappings_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<LedgerMappingDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let mappings =
        list_ledger_account_mappings(&db, DEFAULT_TENANT_ID, &currency).map_err(ledger_error)?;
    Ok(mappings
        .into_iter()
        .map(LedgerMappingDto::from_mapping)
        .collect())
}

/// Create or replace one account mapping.
pub async fn upsert_ledger_mapping_scoped(
    ctx: &BridgeCtx<'_>,
    args: UpsertLedgerMappingArgs,
    session_token: &str,
) -> Result<LedgerMappingDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    let key = mapping_key(&args.purpose, args.method.as_deref())?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let (purpose, method) = key_parts(&key);
    let mapping = LedgerAccountMapping {
        id: format!("map:{DEFAULT_TENANT_ID}:{currency}:{purpose}:{method}"),
        tenant_id: DEFAULT_TENANT_ID.to_string(),
        currency: currency.clone(),
        key,
        account_id: args.account_id,
        active: true,
    };
    upsert_ledger_account_mapping(&db, &mapping).map_err(ledger_error)?;
    Ok(LedgerMappingDto::from_mapping(mapping))
}

/// Enable or disable one account mapping.
pub async fn set_ledger_mapping_active_scoped(
    ctx: &BridgeCtx<'_>,
    args: SetLedgerMappingActiveArgs,
    session_token: &str,
) -> Result<bool, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    let key = mapping_key(&args.purpose, args.method.as_deref())?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    set_ledger_account_mapping_active(&db, DEFAULT_TENANT_ID, &currency, &key, args.active)
        .map_err(ledger_error)
}

/// Per-account debit and credit totals for the store currency.
pub async fn get_ledger_trial_balance_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<TrialBalanceDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let rows = trial_balance(&db, DEFAULT_TENANT_ID, &currency).map_err(ledger_error)?;
    Ok(rows.into_iter().map(TrialBalanceDto::from_row).collect())
}

/// Income statement for the half-open period [start_date, end_date + 1 day).
pub async fn get_ledger_income_statement_scoped(
    ctx: &BridgeCtx<'_>,
    start_date: String,
    end_date: String,
    session_token: &str,
) -> Result<LedgerIncomeStatementDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let from = instant_text(day_start(&start_date)?);
    let to = instant_text(day_start(&end_date)? + Duration::days(1));
    if to <= from {
        return Err(BridgeError::Invalid(
            "the income statement period must end on or after its start".into(),
        ));
    }
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let statement =
        income_statement(&db, DEFAULT_TENANT_ID, &currency, &from, &to).map_err(ledger_error)?;
    Ok(LedgerIncomeStatementDto::from_statement(
        statement, currency,
    ))
}

/// Balance sheet as of the end of as_of_date.
pub async fn get_ledger_balance_sheet_scoped(
    ctx: &BridgeCtx<'_>,
    as_of_date: String,
    session_token: &str,
) -> Result<LedgerBalanceSheetDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let as_of = instant_text(day_start(&as_of_date)? + Duration::days(1));
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let sheet = balance_sheet(&db, DEFAULT_TENANT_ID, &currency, &as_of).map_err(ledger_error)?;
    Ok(LedgerBalanceSheetDto::from_sheet(sheet, currency))
}

/// One journal line on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerJournalLineDto {
    /// Chart-of-accounts identifier.
    pub account_id: String,
    /// Human-facing account code.
    pub account_code: String,
    /// Account display name.
    pub account_name: String,
    /// `debit` or `credit`.
    pub direction: String,
    /// Positive minor-unit amount.
    pub amount_minor: i64,
    /// Line currency.
    pub currency: String,
}

/// One committed journal header on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerJournalDto {
    /// Journal identifier.
    pub id: String,
    /// Source event kind.
    pub source_type: String,
    /// Source event identifier.
    pub source_id: String,
    /// Posting description.
    pub description: String,
    /// Journal currency.
    pub currency: String,
    /// UTC posting timestamp.
    pub posted_at: String,
}

impl LedgerJournalDto {
    fn from_summary(summary: JournalSummary) -> Self {
        Self {
            id: summary.id,
            source_type: summary.source_type,
            source_id: summary.source_id,
            description: summary.description,
            currency: summary.currency,
            posted_at: summary.posted_at,
        }
    }
}

/// One committed journal with its account-resolved lines.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerJournalDetailDto {
    /// Journal identifier.
    pub id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Source event kind.
    pub source_type: String,
    /// Source event identifier.
    pub source_id: String,
    /// Posting description.
    pub description: String,
    /// Journal currency.
    pub currency: String,
    /// UTC posting timestamp.
    pub posted_at: String,
    /// Journal lines in posting order.
    pub lines: Vec<LedgerJournalLineDto>,
}

impl LedgerJournalDetailDto {
    fn from_detail(detail: JournalDetail) -> Self {
        Self {
            id: detail.id,
            tenant_id: detail.tenant_id,
            source_type: detail.source_type,
            source_id: detail.source_id,
            description: detail.description,
            currency: detail.currency,
            posted_at: detail.posted_at,
            lines: detail
                .lines
                .into_iter()
                .map(|line| LedgerJournalLineDto {
                    account_id: line.account_id,
                    account_code: line.account_code,
                    account_name: line.account_name,
                    direction: match line.direction {
                        kasirmu_core::ledger::EntryDirection::Debit => "debit".to_string(),
                        kasirmu_core::ledger::EntryDirection::Credit => "credit".to_string(),
                    },
                    amount_minor: line.amount_minor,
                    currency: line.currency,
                })
                .collect(),
        }
    }
}

/// Pagination for the recent-journal list.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ListLedgerJournalsArgs {
    /// Page size, capped at 200.
    pub limit: Option<u32>,
    /// Rows to skip.
    pub offset: Option<u32>,
}

/// The journal to reverse and the operator's reason.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReverseLedgerJournalArgs {
    /// Journal being reversed.
    pub journal_id: String,
    /// Optional operator note appended to the reversal description.
    pub reason: Option<String>,
}

/// List committed journals for the store currency, oldest first page window.
pub async fn list_ledger_journals_scoped(
    ctx: &BridgeCtx<'_>,
    args: ListLedgerJournalsArgs,
    session_token: &str,
) -> Result<Vec<LedgerJournalDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let limit = args.limit.unwrap_or(50).clamp(1, 200);
    let offset = args.offset.unwrap_or(0);
    let journals =
        list_journals(&db, DEFAULT_TENANT_ID, &currency, limit, offset).map_err(ledger_error)?;
    Ok(journals
        .into_iter()
        .map(LedgerJournalDto::from_summary)
        .collect())
}

/// Load one committed journal with its account codes for display.
pub async fn get_ledger_journal_scoped(
    ctx: &BridgeCtx<'_>,
    journal_id: String,
    session_token: &str,
) -> Result<Option<LedgerJournalDetailDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let detail = journal_detail(&db, &journal_id).map_err(ledger_error)?;
    Ok(detail.map(LedgerJournalDetailDto::from_detail))
}

/// Post the reversal journal for one committed journal.
///
/// Returns `false` when the reversal was already posted, so a retried click is
/// idempotent rather than an error.
pub async fn reverse_ledger_journal_scoped(
    ctx: &BridgeCtx<'_>,
    args: ReverseLedgerJournalArgs,
    session_token: &str,
) -> Result<bool, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let status =
        reverse_journal(&db, &args.journal_id, args.reason.as_deref()).map_err(ledger_error)?;
    Ok(matches!(status, PostStatus::Posted))
}

/// One accounting-period window on the wire.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LedgerPeriodDto {
    /// Stable period identifier.
    pub id: String,
    /// First day included, `YYYY-MM-DD`.
    pub starts_on: String,
    /// Last day included, `YYYY-MM-DD`.
    pub ends_on: String,
    /// UTC instant the period was closed, or null while open.
    pub closed_at: Option<String>,
    /// Operator who closed it, when recorded.
    pub closed_by: Option<String>,
}

/// The inclusive window to close.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CloseLedgerPeriodArgs {
    /// First day included, `YYYY-MM-DD`.
    pub starts_on: String,
    /// Last day included, `YYYY-MM-DD`.
    pub ends_on: String,
}

/// The period window to reopen.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReopenLedgerPeriodArgs {
    /// Start date identifying the window, `YYYY-MM-DD`.
    pub starts_on: String,
}

impl LedgerPeriodDto {
    fn from_period(period: LedgerPeriod) -> Self {
        Self {
            id: period.id,
            starts_on: period.starts_on,
            ends_on: period.ends_on,
            closed_at: period.closed_at,
            closed_by: period.closed_by,
        }
    }
}

/// List accounting-period windows for the store currency.
pub async fn list_ledger_periods_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<LedgerPeriodDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let periods = list_periods(&db, DEFAULT_TENANT_ID, &currency).map_err(ledger_error)?;
    Ok(periods
        .into_iter()
        .map(LedgerPeriodDto::from_period)
        .collect())
}

/// Close an inclusive accounting period so new postings into it are refused.
pub async fn close_ledger_period_scoped(
    ctx: &BridgeCtx<'_>,
    args: CloseLedgerPeriodArgs,
    session_token: &str,
) -> Result<LedgerPeriodDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    let period = close_period(
        &db,
        DEFAULT_TENANT_ID,
        &currency,
        &args.starts_on,
        &args.ends_on,
        Some(&session.user_id),
    )
    .map_err(ledger_error)?;
    Ok(LedgerPeriodDto::from_period(period))
}

/// Reopen a closed accounting period; false when it was already open.
pub async fn reopen_ledger_period_scoped(
    ctx: &BridgeCtx<'_>,
    args: ReopenLedgerPeriodArgs,
    session_token: &str,
) -> Result<bool, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let currency = store_currency(&db)?;
    reopen_period(&db, DEFAULT_TENANT_ID, &currency, &args.starts_on).map_err(ledger_error)
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod ledger_tests;
