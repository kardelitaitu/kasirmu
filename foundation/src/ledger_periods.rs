//! Accounting-period value type and pure window validation.
//!
//! Lives in `foundation` since 2027-01-01 (core-ceiling extraction): the
//! period row shape, its derived identifier, and the date-range rule are
//! pure domain logic with no database access. The SQLite close/reopen/list
//! and posting-lock functions stay in `kasirmu-core`, which re-exports
//! [`LedgerPeriod`] so `kasirmu_core::ledger_periods::…` paths are unchanged.

use chrono::NaiveDate;

/// One accounting period window for a tenant and currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerPeriod {
    /// Stable identifier derived from tenant, currency, and start date.
    pub id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Period currency.
    pub currency: String,
    /// First day included, `YYYY-MM-DD`.
    pub starts_on: String,
    /// Last day included, `YYYY-MM-DD`.
    pub ends_on: String,
    /// UTC instant the period was closed, if it is closed.
    pub closed_at: Option<String>,
    /// Operator who closed it, when recorded.
    pub closed_by: Option<String>,
}

/// A period window that passed [`normalize_period_range`]: both dates are
/// real calendar days in `YYYY-MM-DD` form, start does not follow end, and
/// `id` is the derived row identifier for the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedLedgerPeriod {
    /// Stable identifier derived from tenant, currency, and start date.
    pub id: String,
    /// First day included, `YYYY-MM-DD`.
    pub starts_on: String,
    /// Last day included, `YYYY-MM-DD`.
    pub ends_on: String,
}

/// Derive the stable period-row identifier for a tenant, currency, and start.
#[must_use]
pub fn period_id(tenant_id: &str, currency: &str, starts_on: &str) -> String {
    format!("period:{tenant_id}:{currency}:{starts_on}")
}

fn parse_day(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()
}

/// Validate and normalise a period window, or `None` when either date is not
/// a real `YYYY-MM-DD` calendar day or the start follows the end. The caller
/// owns the error type, so the persistence layer keeps its exact refusal.
#[must_use]
pub fn normalize_period_range(
    tenant_id: &str,
    currency: &str,
    starts_on: &str,
    ends_on: &str,
) -> Option<NormalizedLedgerPeriod> {
    let (start, end) = (parse_day(starts_on)?, parse_day(ends_on)?);
    if start > end {
        return None;
    }
    let starts_on = start.format("%Y-%m-%d").to_string();
    let ends_on = end.format("%Y-%m-%d").to_string();
    let id = period_id(tenant_id, currency, &starts_on);
    Some(NormalizedLedgerPeriod {
        id,
        starts_on,
        ends_on,
    })
}

#[cfg(test)]
#[path = "ledger_periods_tests.rs"]
mod tests;
