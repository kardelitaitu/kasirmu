//! Accounts-receivable command bodies (Phase 3 of `docs/plans/_done/done-payment-methods-plan.md`).
//!
//! Provides the session-scoped [`list_receivables_scoped`](crate::receivables::list_receivables_scoped),
//! [`list_customer_receivables_scoped`](crate::receivables::list_customer_receivables_scoped),
//! [`get_receivable_scoped`](crate::receivables::get_receivable_scoped),
//! [`get_customer_receivables_summary_scoped`](crate::receivables::get_customer_receivables_summary_scoped),
//! [`create_receivable_scoped`](crate::receivables::create_receivable_scoped),
//! [`record_receivable_payment_scoped`](crate::receivables::record_receivable_payment_scoped), and
//! [`write_off_receivable_scoped`](crate::receivables::write_off_receivable_scoped) operations.
//!
//! Gate order, global-DB access, and validation rules mirror the payables
//! command suite while adhering to the receivables permission family.

use chrono::Utc;
use kasirmu_core::receivable::{NewReceivable, Receivable, ReceivableStatus};
use kasirmu_core::{Currency, Money, Store, permissions};
use serde::{Deserialize, Serialize};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

const DEFAULT_TENANT_ID: &str = "default";

pub use crate::money::MoneyDto;

/// JSON representation of a receivable returned to the front-end.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReceivableDto {
    /// Stable receivable identifier.
    pub id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Customer who owes the debt.
    pub customer_id: String,
    /// Optional originating POS sale.
    pub sale_id: Option<String>,
    /// Free-text origin ("pos", "manual", …).
    pub source: String,
    /// Invoice / receipt reference.
    pub reference: String,
    /// Original debt amount.
    pub amount: MoneyDto,
    /// Cumulative paid amount.
    pub paid: MoneyDto,
    /// Remaining balance (amount − paid).
    pub balance: MoneyDto,
    /// ISO `YYYY-MM-DD` due date, if any.
    pub due_date: Option<String>,
    /// Lifecycle status (`open`/`partial`/`paid`/`written_off`).
    pub status: String,
    /// Whether the receivable is past due and still owed.
    pub is_overdue: bool,
    /// Free-text note.
    pub note: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
    /// ISO-8601 settlement instant, if fully paid.
    pub settled_at: Option<String>,
    /// ISO-8601 write-off instant, if forgiven.
    pub written_off_at: Option<String>,
}

impl ReceivableDto {
    /// Builds the wire view of a domain receivable.
    pub fn from_receivable(r: Receivable) -> Self {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let balance = r.balance_minor();
        let is_overdue = r.is_overdue(&today);
        let currency = r.amount.currency.to_string();
        Self {
            id: r.id,
            tenant_id: r.tenant_id,
            customer_id: r.customer_id,
            sale_id: r.sale_id,
            source: r.source,
            reference: r.reference,
            amount: MoneyDto::from(r.amount),
            paid: MoneyDto::from(r.paid),
            balance: MoneyDto {
                minor_units: balance,
                currency,
            },
            due_date: r.due_date,
            status: r.status.as_str().to_string(),
            is_overdue,
            note: r.note,
            created_at: r.created_at,
            updated_at: r.updated_at,
            settled_at: r.settled_at,
            written_off_at: r.written_off_at,
        }
    }
}

/// The debt amount on the wire.
///
/// `currency` is OPTIONAL on purpose (M9): the row's denomination is derived by
/// core from authoritative state — the referenced sale's currency, else the
/// store's configured one — and a value supplied here is only a cross-check that
/// core refuses on mismatch. Omitting it asks core to derive, which is what a
/// caller that does not know the store's money context should do; sending one
/// anyway is still safe because core never trusts it.
#[derive(Debug, Deserialize, specta::Type)]
pub struct ReceivableAmountDto {
    /// Amount in minor units.
    #[serde(alias = "minorUnits")]
    pub minor_units: i64,
    /// Declared ISO-4217 code. Cross-checked against the derived currency,
    /// never the authority.
    #[serde(default)]
    pub currency: Option<String>,
}

/// Arguments for creating a receivable.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CreateReceivableArgs {
    /// Customer who owes the debt (must exist).
    pub customer_id: String,
    /// Optional originating POS sale.
    #[serde(default)]
    pub sale_id: Option<String>,
    /// Origin label; defaults to "pos" when blank/omitted.
    #[serde(default)]
    pub source: Option<String>,
    /// Receipt / invoice reference.
    #[serde(default)]
    pub reference: Option<String>,
    /// Debt amount (minor units, plus an optional currency cross-check).
    pub amount: ReceivableAmountDto,
    /// ISO `YYYY-MM-DD` due date.
    #[serde(default)]
    pub due_date: Option<String>,
    /// Free-text note.
    #[serde(default)]
    pub note: Option<String>,
}

/// Arguments for recording a payment against a receivable.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RecordReceivablePaymentArgs {
    /// The receivable being settled.
    pub receivable_id: String,
    /// Payment amount (minor units + currency; must match the receivable).
    pub amount: MoneyDto,
    /// Tender actually used ("cash", "bank_transfer", "qris", …).
    pub method: String,
    /// Free-text note.
    #[serde(default)]
    pub note: Option<String>,
}

/// Summary of a customer's total kasbon / receivable balance.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CustomerReceivablesSummaryDto {
    /// Customer id.
    pub customer_id: String,
    /// Total outstanding debt in minor units.
    pub outstanding_total: MoneyDto,
    /// Number of open/partial receivables.
    pub open_count: usize,
    /// Whether any receivable is past its due date.
    pub has_overdue: bool,
}

/// Parse the optional status filter for `list_receivables_scoped`.
pub fn parse_status_filter(raw: Option<&str>) -> Result<Option<ReceivableStatus>, BridgeError> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let status = match s {
        "open" => ReceivableStatus::Open,
        "partial" => ReceivableStatus::Partial,
        "paid" => ReceivableStatus::Paid,
        "written_off" => ReceivableStatus::WrittenOff,
        other => {
            return Err(BridgeError::Invalid(format!(
                "unknown receivable status '{other}'"
            )));
        }
    };
    Ok(Some(status))
}

/// List receivables, newest first. `status` optionally filters to one lifecycle state.
/// Requires `receivables:view`.
pub async fn list_receivables_scoped(
    ctx: &BridgeCtx<'_>,
    status: Option<String>,
    session_token: &str,
) -> Result<Vec<ReceivableDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::RECEIVABLES_VIEW)
        .await?;
    let filter = parse_status_filter(status.as_deref())?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(store
        .list_receivables(DEFAULT_TENANT_ID, filter)?
        .into_iter()
        .map(ReceivableDto::from_receivable)
        .collect())
}

/// List receivables for a specific customer. Requires `receivables:view`.
pub async fn list_customer_receivables_scoped(
    ctx: &BridgeCtx<'_>,
    customer_id: &str,
    status: Option<String>,
    session_token: &str,
) -> Result<Vec<ReceivableDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::RECEIVABLES_VIEW)
        .await?;
    let filter = parse_status_filter(status.as_deref())?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(store
        .list_receivables_by_customer(DEFAULT_TENANT_ID, customer_id, filter)?
        .into_iter()
        .map(ReceivableDto::from_receivable)
        .collect())
}

/// Fetch one receivable by ID. Requires `receivables:view`.
pub async fn get_receivable_scoped(
    ctx: &BridgeCtx<'_>,
    receivable_id: &str,
    session_token: &str,
) -> Result<Option<ReceivableDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::RECEIVABLES_VIEW)
        .await?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(store
        .get_receivable(DEFAULT_TENANT_ID, receivable_id)?
        .map(ReceivableDto::from_receivable))
}

/// Get a customer's outstanding kasbon summary. Requires `receivables:view`.
pub async fn get_customer_receivables_summary_scoped(
    ctx: &BridgeCtx<'_>,
    customer_id: &str,
    session_token: &str,
) -> Result<CustomerReceivablesSummaryDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::RECEIVABLES_VIEW)
        .await?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);

    // RECEIVABLES-SUMMARY-HARDCODES-IDR-01: the old single-total helper was a SUM
    // with no currency predicate, and this DTO hardcoded "IDR" over it — minor units
    // of different currencies added together and mislabelled. That helper has been
    // removed from core; the only total left is this per-currency map. Report the
    // store's own currency bucket (the ceiling this summary feeds is defined in it),
    // falling back to the largest bucket so a single-foreign-currency customer is
    // still shown, labelled with the currency actually owed.
    let totals = store.customer_outstanding_totals_by_currency(DEFAULT_TENANT_ID, customer_id)?;
    let default_currency =
        kasirmu_core::Settings::get_default_currency(&conn)?.unwrap_or_else(|| "IDR".to_string());
    let (summary_currency, total_minor) = match totals.get(&default_currency) {
        Some(total) => (default_currency.clone(), *total),
        None => totals
            .iter()
            .max_by_key(|(_, total)| **total)
            .map_or((default_currency.clone(), 0), |(currency, total)| {
                (currency.clone(), *total)
            }),
    };
    let active = store.list_receivables_by_customer(DEFAULT_TENANT_ID, customer_id, None)?;
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let has_overdue = active.iter().any(|r| r.is_overdue(&today));
    let open_count = active.iter().filter(|r| r.is_owed()).count();

    Ok(CustomerReceivablesSummaryDto {
        customer_id: customer_id.to_string(),
        outstanding_total: MoneyDto {
            minor_units: total_minor,
            currency: summary_currency,
        },
        open_count,
        has_overdue,
    })
}

/// Raise a receivable (a customer debt). Requires `receivables:create`.
pub async fn create_receivable_scoped(
    ctx: &BridgeCtx<'_>,
    args: CreateReceivableArgs,
    session_token: &str,
) -> Result<ReceivableDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::RECEIVABLES_CREATE)
        .await?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    // M9 / RECEIVABLE-CURRENCY-FROM-CALLER-01: the sale row, else the store's
    // configured currency, names the denomination. A code in the request is
    // parsed here only so a malformed one stays the typed `Invalid` the front
    // end already handles; an omitted one is filled from core's derivation. The
    // gate itself is core's: it re-derives and cross-checks before writing, so a
    // bridge that trusted its own input could not weaken it.
    let declared: Currency = match args
        .amount
        .currency
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty())
    {
        Some(code) => code
            .parse()
            .map_err(|_| BridgeError::Invalid(format!("invalid currency code '{code}'")))?,
        None => store.receivable_currency(args.sale_id.as_deref())?,
    };
    let input = NewReceivable {
        tenant_id: DEFAULT_TENANT_ID.into(),
        customer_id: args.customer_id,
        sale_id: args.sale_id,
        source: args.source.unwrap_or_else(|| "pos".into()),
        reference: args.reference.unwrap_or_default(),
        amount: Money {
            minor_units: args.amount.minor_units,
            currency: declared,
        },
        due_date: args.due_date,
        note: args.note.unwrap_or_default(),
    };
    Ok(ReceivableDto::from_receivable(
        store.create_receivable(&input)?,
    ))
}

/// Record a payment collected toward a receivable. Requires `receivables:collect`.
pub async fn record_receivable_payment_scoped(
    ctx: &BridgeCtx<'_>,
    args: RecordReceivablePaymentArgs,
    session_token: &str,
) -> Result<ReceivableDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::RECEIVABLES_COLLECT)
        .await?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    let (updated, _payment) = store.record_receivable_payment(
        DEFAULT_TENANT_ID,
        &args.receivable_id,
        args.amount.to_money()?,
        &args.method,
        Some(&session.user_id),
        args.note.as_deref().unwrap_or(""),
    )?;
    Ok(ReceivableDto::from_receivable(updated))
}

/// Write off a receivable (forgive the remaining balance). Requires
/// `receivables:writeoff` — a money-destruction action, terminal and audited.
pub async fn write_off_receivable_scoped(
    ctx: &BridgeCtx<'_>,
    receivable_id: &str,
    session_token: &str,
) -> Result<ReceivableDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::RECEIVABLES_WRITEOFF)
        .await?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(ReceivableDto::from_receivable(
        store.write_off_receivable_audited(
            DEFAULT_TENANT_ID,
            receivable_id,
            &session.user_id,
            "",
        )?,
    ))
}

/// Generate the accounts receivable aging report. Requires `receivables:view`.
pub async fn get_ar_aging_report_scoped(
    ctx: &BridgeCtx<'_>,
    as_of_date: Option<String>,
    session_token: &str,
) -> Result<kasirmu_core::receivable::ReceivableAgingReport, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::RECEIVABLES_VIEW)
        .await?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(store.get_ar_aging_report(DEFAULT_TENANT_ID, as_of_date.as_deref())?)
}

#[cfg(test)]
#[path = "receivables_tests.rs"]
mod tests;
