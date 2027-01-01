//! Shift report aggregates: payment-method and hourly breakdowns, and
//! the drawer-expectation terms a shift close reconciles against.
//!
//! Pure report shapes only: the SQL that fills them (and `ShiftReport`,
//! which embeds core domain types) lives in `kasirmu_core::db::shifts`,
//! which re-exports these types so its public paths are unchanged. All
//! money is integer minor units (`i64`).

/// Payment method totals within a shift's time window.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ShiftPaymentBreakdown {
    /// Payment method name (e.g. "cash", "card").
    pub method: String,
    /// Number of payments using this method.
    pub count: i64,
    /// Total amount in minor units.
    pub total_minor: i64,
}

/// Hourly sales aggregate within a shift's time window.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ShiftSalesByHour {
    /// Hour of day (0–23).
    pub hour: i64,
    /// Total value in minor units.
    pub total_minor: i64,
    /// Number of sales in this hour.
    pub sale_count: i64,
}

/// The five terms `close_shift_with_actor` derives the drawer expectation from,
/// plus the expectation those terms produce.
///
/// Read by the core store's expected-cash preview so a screen can show
/// the operator
/// the figure a close is about to record, rather than re-deriving it from a
/// narrower set of terms (register: `SHIFT-EXPECTED-CASH-MISSING-TERMS-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShiftExpectedCash {
    /// The float the shift opened with.
    pub opening_balance_minor: i64,
    /// Cash tenders rung up during the shift window (one `payments` row per
    /// split leg, `sales.payment_method` for every other sale).
    pub total_cash_minor: i64,
    /// Cash collected against customer receivables (piutang / kasbon) during
    /// the shift window — money that entered the drawer without a sale.
    pub receivable_cash_minor: i64,
    /// Refunds whose ORIGINAL sale was a cash sale, processed by this user.
    pub cash_refunds_minor: i64,
    /// Cash payouts (safe drops) recorded against this shift.
    pub total_payouts_minor: i64,
    /// opening + cash tenders + receivable cash − cash refunds − payouts.
    pub expected_cash_minor: i64,
}

#[cfg(test)]
#[path = "shift_report_tests.rs"]
mod tests;
