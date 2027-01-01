//! Shift domain type — cashier shift with cash reconciliation.
//!
//! Moved here from `kasirmu-core` 2026-12-31 (core-ceiling extraction);
//! core re-exports it as `kasirmu_core::shift` so call sites are unchanged.
//!
//! A [`Shift`] tracks the open/close lifecycle of a cashier session:
//! opening and closing cash balances, expected cash from sales, and
//! aggregated sales breakdowns by payment method.

use crate::identity::classify_identity;
use serde::{Deserialize, Serialize};

/// A cashier shift with opening/closing balance and sales aggregation.
///
/// # Schema mapping
///
/// Maps 1:1 to the `shifts` table (migration `021_shifts.sql`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shift {
    /// Internal row id (UUID v7).
    pub id: String,
    /// FK to `users.id` — the staff member who opened the shift.
    pub user_id: String,
    /// FK to `terminals.id` — which terminal this shift was opened on.
    pub terminal_id: Option<String>,
    /// ISO-8601 timestamp when the shift was opened.
    pub opened_at: String,
    /// ISO-8601 timestamp when the shift was closed (None if still open).
    pub closed_at: Option<String>,
    /// Cash in the drawer at shift open (minor units).
    pub opening_balance_minor: i64,
    /// Cash counted at shift close (minor units). None if shift is still open.
    pub closing_balance_minor: Option<i64>,
    /// Expected cash: opening + cash sales - cash payouts (minor units).
    pub expected_cash_minor: Option<i64>,
    /// Difference: closing - expected (positive = over, negative = short).
    pub cash_difference_minor: Option<i64>,
    /// Total sales amount during the shift (minor units).
    pub total_sales_minor: i64,
    /// Cash sales amount (minor units).
    pub total_cash_minor: i64,
    /// Card sales amount (minor units).
    pub total_card_minor: i64,
    /// Other payment method sales (minor units).
    pub total_other_minor: i64,
    /// Total voided amount during the shift (minor units).
    pub total_voids_minor: i64,
    /// Total refunded amount during the shift (minor units).
    pub total_refunds_minor: i64,
    /// Total amount of cash payouts (safe drops) during the shift.
    pub total_payouts_minor: i64,
    /// Optional manager notes about the shift.
    pub notes: String,
    /// Shift status: `"open"` or `"closed"`.
    pub status: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
}

impl Shift {
    /// Create a new shift with the given user and terminal.
    ///
    /// Generates a fresh UUID for `id`. All monetary fields default to 0.
    /// Status is `"open"`. `opened_at` is auto-generated.
    ///
    /// `user_id` and `terminal_id` are foreign-key identities stored and
    /// matched verbatim, so both take the strict classification
    /// (`crate::identity::classify_identity`): a padded, blank or
    /// garbled spelling is refused, never trimmed into the user or
    /// terminal it almost names.
    ///
    /// # Panics
    ///
    /// Panics if `user_id` (or a present `terminal_id`) is empty or
    /// contains whitespace/control characters, or if
    /// `opening_balance_minor` is negative.
    pub fn new(
        user_id: impl Into<String>,
        terminal_id: Option<impl Into<String>>,
        opening_balance_minor: i64,
    ) -> Self {
        let user_id = user_id.into();
        assert!(
            classify_identity(&user_id).is_ok(),
            "user_id must not be empty or contain whitespace/control characters"
        );
        let terminal_id = terminal_id.map(Into::into);
        if let Some(terminal_id) = &terminal_id {
            assert!(
                classify_identity(terminal_id).is_ok(),
                "terminal_id must not be empty or contain whitespace/control characters"
            );
        }
        assert!(
            opening_balance_minor >= 0,
            "opening_balance_minor must be ≥ 0"
        );

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            user_id,
            terminal_id,
            opened_at: now.clone(),
            closed_at: None,
            opening_balance_minor,
            closing_balance_minor: None,
            expected_cash_minor: None,
            cash_difference_minor: None,
            total_sales_minor: 0,
            total_cash_minor: 0,
            total_card_minor: 0,
            total_other_minor: 0,
            total_voids_minor: 0,
            total_refunds_minor: 0,
            total_payouts_minor: 0,
            notes: String::default(),
            status: "open".to_owned(),
            created_at: now.clone(),
            updated_at: now,
        }
    }

    /// Whether this shift is currently open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.status == "open"
    }

    /// Whether this shift is closed.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.status == "closed"
    }
}

#[cfg(test)]
#[path = "shift_tests.rs"]
mod tests;
