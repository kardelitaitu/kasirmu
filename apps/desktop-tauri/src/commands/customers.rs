//! Customer management commands — list, get, create, update, delete.
//!
//! Wave B / B1: the bodies now live in the headless `kasirmu_bridge::customers`
//! module (backed by `kasirmu_core::db::Store`). Each `#[tauri::command]` below
//! keeps its exact name, parameter list and `Result<_, AppError>` return so
//! the registered IPC surface and the serialized error shape are unchanged; it
//! borrows a `BridgeCtx` from `AppState`, calls the bridge, and maps
//! `BridgeError` back to `AppError` variant-for-variant. The DTOs moved with
//! the bodies and are re-exported; the two module helpers stay here only as
//! `#[cfg(test)]` adapters for the sibling tests.
//!
//! The mixed gate shapes are deliberately unchanged: the session-scoped
//! writes/read/search/history commands gate through `require_customer_permission`
//! on the GLOBAL identity DB, and `get_customer_scoped` alone keeps the
//! scope-aware `require_permission_for_session` (ADR #35 D5) it always had.
//! The five legacy caller-named-`user_id` bridge doors were deleted in the
//! Wave5 IPC residuals; no shell ever registered them.

use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::customers::{
    CreateCustomerScopedArgs, CustomerDto, CustomerHistoryDto, CustomerLoyaltySummaryDto,
    CustomerSaleSummaryDto, CustomerSearchPage, UpdateCustomerScopedArgs,
};

// Test-seam adapters: customers_tests.rs is their only caller, so they live
// in a cfg(test) module instead of the production shell count (a lone
// cfg(test) fn still counts); production doors reach the bridge directly.
#[cfg(test)]
mod test_seams {
    use super::*;

    /// Verify a customer permission against the global identity database,
    /// exercising the gate through `AppState` as the sibling tests assert.
    pub(super) async fn require_customer_permission(
        state: &AppState,
        user_id: &str,
        permission: &str,
    ) -> Result<(), AppError> {
        let ctx = state.bridge_ctx();
        kasirmu_bridge::customers::require_customer_permission(&ctx, user_id, permission)
            .await
            .map_err(AppError::from)
    }

    /// Validate fields shared by customer create and update commands, on the
    /// `AppError` signature the sibling tests assert.
    pub(super) fn validate_customer_fields(
        name: &str,
        email: Option<&str>,
        phone: Option<&str>,
    ) -> Result<(), AppError> {
        kasirmu_bridge::customers::validate_customer_fields(name, email, phone)
            .map_err(AppError::from)
    }
}

#[cfg(test)]
use test_seams::{require_customer_permission, validate_customer_fields};

// ── List customers ──────────────────────────────────────────────────

/// List customers for the store resolved from a session token. ADR #7.
///
/// CRM-02: gated on `customers:view` like every other customer read — the
/// frontend registers the screen as manager-only, but the UI role gate is
/// not a security boundary; the command must enforce the declared
/// permission itself.
#[tauri::command]
#[specta::specta]
pub async fn list_customers_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<CustomerDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::customers::list_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

// ── Get single customer ─────────────────────────────────────────────

// ── Create customer ─────────────────────────────────────────────────

// ── Update customer ─────────────────────────────────────────────────

// ── Delete customer ─────────────────────────────────────────────────

// ── Store-scoped mutations (ADR #7) ─────────────────────────────────

/// Create a customer in the store resolved from a session token.
///
/// The session supplies both the store database and authenticated user;
/// no caller-provided user ID is accepted. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn create_customer_scoped(
    session_token: String,
    args: CreateCustomerScopedArgs,
    state: State<'_, AppState>,
) -> Result<CustomerDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::customers::create_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

/// Update a customer in the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn update_customer_scoped(
    session_token: String,
    args: UpdateCustomerScopedArgs,
    state: State<'_, AppState>,
) -> Result<CustomerDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::customers::update_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

/// Delete a customer from the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn delete_customer_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::customers::delete_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

// ── Search (CUST-06) ──────────────────────────────────────────────

/// Search customers in the store resolved from a session token. ADR #7.
///
/// CUST-06: the query runs server-side (LIKE over name/email/phone) with a
/// bounded page size so the renderer never holds the full customer list.
#[tauri::command]
#[specta::specta]
pub async fn search_customers_scoped(
    session_token: String,
    query: String,
    limit: Option<u64>,
    offset: Option<u64>,
    state: State<'_, AppState>,
) -> Result<CustomerSearchPage, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::customers::search_scoped(&ctx, &session_token, &query, limit, offset)
        .await
        .map_err(Into::into)
}

// ── Customer history (CUST-05) ────────────────────────────────────

/// Get the read-only history for a customer (CUST-05). ADR #7.
///
/// Scoped to the session's store and gated on `customers:view`. Sales are
/// bounded (max 100/page) so a heavy-spending customer cannot bloat the
/// renderer.
#[tauri::command]
#[specta::specta]
pub async fn get_customer_history_scoped(
    session_token: String,
    customer_id: String,
    limit: Option<u64>,
    offset: Option<u64>,
    state: State<'_, AppState>,
) -> Result<CustomerHistoryDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::customers::history_scoped(&ctx, &session_token, &customer_id, limit, offset)
        .await
        .map_err(Into::into)
}

// ── Scoped variants (ADR #7) ────────────────────────────────────

/// Get customer resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn get_customer_scoped(
    id: String,
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Option<CustomerDto>, AppError> {
    // F-017: enforce per-domain permission on this scoped command.
    let ctx = state.bridge_ctx();
    kasirmu_bridge::customers::get_scoped(&ctx, &id, &session_token)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "customers_tests.rs"]
mod tests;
