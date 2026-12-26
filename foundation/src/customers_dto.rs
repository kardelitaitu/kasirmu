//! Customer IPC wire types: the customer DTO, create/update/delete
//! argument sets, the bounded search page and the history aggregate.
//!
//! Pure wire types only — command bodies stay in
//! `kasirmu_bridge::customers`, which re-exports this surface.

use serde::{Deserialize, Serialize};

use crate::customer::Customer;

// ── DTO for the front-end ────────────────────────────────────────────

/// Customer as seen by the front-end.
#[derive(Debug, Serialize, specta::Type)]
pub struct CustomerDto {
    /// Unique identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Email address.
    pub email: Option<String>,
    /// Phone number.
    pub phone: Option<String>,
    /// Notes.
    pub notes: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
}

impl From<Customer> for CustomerDto {
    fn from(c: Customer) -> Self {
        Self {
            id: c.id,
            name: c.name,
            email: c.email.map(|e| e.to_string()),
            phone: c.phone.map(|p| p.to_string()),
            notes: c.notes,
            created_at: c.created_at,
            updated_at: c.updated_at,
        }
    }
}

/// Arguments for creating a customer in the session's store.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CreateCustomerScopedArgs {
    /// Display name.
    pub name: String,
    /// Email address.
    pub email: Option<String>,
    /// Phone number.
    pub phone: Option<String>,
    /// Notes.
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
/// Createcustomerargs.
pub struct CreateCustomerArgs {
    /// ID of the associated user.
    pub user_id: String,
    /// Display name.
    pub name: String,
    /// Email address.
    pub email: Option<String>,
    /// Phone number.
    pub phone: Option<String>,
    /// Notes.
    pub notes: Option<String>,
}

/// Arguments for updating a customer in the session's store.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCustomerScopedArgs {
    /// Unique identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Email address.
    pub email: Option<String>,
    /// Phone number.
    pub phone: Option<String>,
    /// Notes.
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
/// Updatecustomerargs.
pub struct UpdateCustomerArgs {
    /// ID of the associated user.
    pub user_id: String,
    /// Unique identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Email address.
    pub email: Option<String>,
    /// Phone number.
    pub phone: Option<String>,
    /// Notes.
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
/// Deletecustomerargs.
pub struct DeleteCustomerArgs {
    /// ID of the associated user.
    pub user_id: String,
    /// Unique identifier.
    pub id: String,
}

/// Bounded page of search results (CUST-06) — server-side query with an
/// explicit sort order and total count for pagination.
#[derive(Debug, Serialize, specta::Type)]
pub struct CustomerSearchPage {
    /// Matching customers on this page.
    pub items: Vec<CustomerDto>,
    /// Total number of matches across all pages.
    pub total: u64,
}

/// Summary of a single sale for the history view.
#[derive(Debug, Serialize, specta::Type)]
pub struct CustomerSaleSummaryDto {
    /// Sale id.
    pub id: String,
    /// Total in minor units.
    pub total_minor: i64,
    /// Currency code (e.g. "USD") for the total.
    pub currency: String,
    /// Status string (e.g. "Completed").
    pub status: String,
    /// Number of line items.
    pub line_count: i64,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
}

/// Loyalty summary for the history view (CUST-05).
#[derive(Debug, Serialize, specta::Type)]
pub struct CustomerLoyaltySummaryDto {
    /// Current redeemable points.
    pub points: i64,
    /// Lifetime points earned.
    pub lifetime_points: i64,
    /// Current tier name (None when unassigned).
    pub tier_name: Option<String>,
}

/// Read-only customer history: profile, loyalty summary, recent sales.
#[derive(Debug, Serialize, specta::Type)]
pub struct CustomerHistoryDto {
    /// The customer profile.
    pub customer: CustomerDto,
    /// Loyalty account summary, if any.
    pub loyalty: Option<CustomerLoyaltySummaryDto>,
    /// Recent sales for this customer (most recent first).
    pub sales: Vec<CustomerSaleSummaryDto>,
    /// Total number of sales across all pages.
    pub sales_total: u64,
}
