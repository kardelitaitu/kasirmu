//! Per-staff analytics aggregates over a date range.
//!
//! Pure report shapes only: the grouped SQL that fills them lives in
//! `kasirmu_core::db::analytics`, which re-exports these types so its
//! public paths are unchanged. All money is integer minor units
//! (`i64`), grouped per currency so unlike denominations are never
//! summed into one figure.

/// Completed-sale totals for one currency.
///
/// `sale_total_minor` is denominated in `currency`'s minor units, so two
/// entries with different currencies are not addable. Grouping sales by
/// currency keeps each figure a real amount instead of a unit error
/// (ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleCurrencyTotal {
    /// ISO-4217 code of the sales folded into this entry.
    pub currency: String,
    /// Completed sales in this currency.
    pub sale_count: i64,
    /// Sum of `sales.total_minor` for those sales, in `currency` minor units.
    pub sale_total_minor: i64,
}

/// Per-staff aggregate over a date range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffAnalyticsSummary {
    /// The staff member (cashier) id.
    pub user_id: String,
    /// Number of shifts opened in the range (open or closed).
    pub shift_count: i64,
    /// Number of those shifts already closed.
    pub closed_shift_count: i64,
    /// Sum of `shifts.total_sales_minor` for the range.
    pub shift_sales_minor: i64,
    /// Number of completed sales in the range attributed to this staff.
    pub sale_count: i64,
    /// Completed-sale totals, one entry per currency, sorted by currency.
    ///
    /// This is a list rather than a scalar because `sales.total_minor` is
    /// minor units of each sale's own currency: summing a USD sale (5000)
    /// with an IDR sale (75000) would report a meaningless 80000. A staff
    /// member with shifts but no sales has an empty list.
    pub sale_totals_by_currency: Vec<SaleCurrencyTotal>,
}

/// Per-day series for one staff member over a date range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffAnalyticsDaily {
    /// `YYYY-MM-DD` (SQLite `DATE()`).
    pub day: String,
    /// Completed sales attributed to the staff member that day.
    pub sale_count: i64,
    /// Completed-sale totals for the day, one entry per currency, sorted by
    /// currency. Same reason as [`StaffAnalyticsSummary`]: amounts in
    /// different currencies must never be added into one figure.
    pub sale_totals_by_currency: Vec<SaleCurrencyTotal>,
    /// Shifts opened that day.
    pub shift_count: i64,
    /// Sum of `shifts.total_sales_minor` for those shifts.
    pub shift_sales_minor: i64,
}

#[cfg(test)]
#[path = "analytics_tests.rs"]
mod tests;
