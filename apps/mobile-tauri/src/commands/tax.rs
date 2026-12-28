//! Tax rate configuration commands.
//!
//! These commands provide CRUD access to the `tax_rates` table and
//! category-level tax rate assignments for the TaxConfigurationScreen
//! front-end.
//!
//! ADR #49: the bodies live in the headless `kasirmu_bridge::tax` module,
//! which the desktop shell already delegates to. Each `#[command]` below
//! keeps its exact name, parameter list and `Result<_, AppError>` return so
//! the registered IPC surface and the serialized error shape are unchanged;
//! it borrows a `BridgeCtx` from `AppState`, calls the bridge, and maps
//! `BridgeError` back to `AppError` variant-for-variant. The DTOs are
//! re-exported from the bridge so the two shells speak one wire definition,
//! and the `run_*` helpers stay here as thin `AppError`-returning adapters
//! because the sibling test module calls them directly and matches on
//! `AppError::Core`.
//!
//! Gate order is the order the tablet bodies ran: resolve the session,
//! authorize scope-aware against the GLOBAL identity DB
//! (`BridgeCtx::require_session_permission`, the bridge twin of
//! `require_permission_for_session` — ADR #35 D5 / spec 0048, so a scoped
//! member whose session context is out of scope is denied fail-closed),
//! then open the store-scoped connection. Create/update additionally
//! resource-gate the caller-supplied scope arm (and, on update, the arm
//! the rate is stored under) inside the bridge, exactly as the deleted
//! local `authorize_*` helpers did.

// Retained for the sibling test module, which reaches this through
// `use super::*`; the command bodies themselves no longer name it.
#[allow(unused_imports)]
use kasirmu_core::db::Store;
use tauri::{State, command};

use kasirmu_core::tax_rate::RoundingMode;

use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::tax::{
    CategoryTaxRateRow, CreateTaxRateArgs, SetCategoryTaxRatesArgs, TaxRateDependencyCountsDto,
    TaxRateDto, TaxRateScopeDto, TaxRateWindowDto, UpdateTaxRateArgs,
};
// The scope/window/rate DTO mappers are the bridge's, not a tablet copy:
// they were byte-identical duplicates, deleted 2026-12-27 (PR #160 ceiling
// repair) so the wire projection has one definition. The command bodies
// below delegate to the bridge, so the mappers are not imported here.

// ── Tax Rate CRUD ─────────────────────────────────────────────────────

/// List tax rates for the store resolved from a session token. ADR #7.
///
/// TAX-01: session-scoped read with `SETTINGS_READ` on the backend.
#[command]
#[specta::specta]
pub async fn list_tax_rates_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<TaxRateDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tax::list_rates_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Business logic for listing tax rates (extracted for testing).
///
/// Thin adapter over `kasirmu_bridge::tax::run_list_tax_rates` — unchanged
/// name, parameter list and `Result<_, AppError>` type so the sibling test
/// module keeps matching on `AppError::Core`. The bridge joins
/// `list_tax_rate_scopes()` so each row carries its authoring scope and
/// validity window (Option B side-channel composition: the core `TaxRate`
/// struct is not widened and the sync snapshot wire is untouched).
#[allow(dead_code)] // retained for the sibling test module
fn run_list_tax_rates(conn: &rusqlite::Connection) -> Result<Vec<TaxRateDto>, AppError> {
    kasirmu_bridge::tax::run_list_tax_rates(conn).map_err(AppError::from)
}

/// Create a tax rate in the store resolved from a session token. ADR #7.
///
/// TAX-01: resolves the store from the session and enforces
/// `SETTINGS_EDIT` on the backend.
#[command]
#[specta::specta]
pub async fn create_tax_rate_scoped(
    session_token: String,
    args: CreateTaxRateArgs,
    state: State<'_, AppState>,
) -> Result<TaxRateDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tax::create_rate_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

/// Business logic for creating a tax rate (extracted for testing).
///
/// Thin adapter over `kasirmu_bridge::tax::run_create_tax_rate`, which
/// routes on the optional scope/window args: any of them present sends the
/// write to the tier-scoped core fn; all absent keeps the legacy
/// global-arm write so existing callers behave byte-identically. Both-set
/// entity+location is refused there, before the core could see it.
#[allow(dead_code)] // retained for the sibling test module
fn run_create_tax_rate(
    conn: &rusqlite::Connection,
    args: &CreateTaxRateArgs,
) -> Result<TaxRateDto, AppError> {
    kasirmu_bridge::tax::run_create_tax_rate(conn, args).map_err(AppError::from)
}

/// Update a tax rate in the store resolved from a session token. ADR #7.
///
/// TAX-01: resolves the store from the session and enforces
/// `SETTINGS_EDIT` on the backend.
#[command]
#[specta::specta]
pub async fn update_tax_rate_scoped(
    session_token: String,
    args: UpdateTaxRateArgs,
    state: State<'_, AppState>,
) -> Result<TaxRateDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tax::update_rate_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

/// Business logic for updating a tax rate (extracted for testing).
///
/// Thin adapter over `kasirmu_bridge::tax::run_update_tax_rate` — same
/// routing rule as [`run_create_tax_rate`]. F1 SURFACING DEBT: a tier
/// change (new legal_entity_id or location_id) silently empties the
/// vacated tier's default — the UI must warn before saving, because
/// nothing re-fills that tier.
#[allow(dead_code)] // retained for the sibling test module
fn run_update_tax_rate(
    conn: &rusqlite::Connection,
    args: &UpdateTaxRateArgs,
) -> Result<TaxRateDto, AppError> {
    kasirmu_bridge::tax::run_update_tax_rate(conn, args).map_err(AppError::from)
}

/// Delete (archive) a tax rate in the store resolved from a session token.
/// ADR #7.
///
/// TAX-01: resolves the store from the session, enforces
/// `SETTINGS_EDIT`, and resource-gates the stored scope arm (as
/// update does): a scoped editor cannot archive another arm's rate.
/// A3 coverage guard: the core refuses with a typed `Validation` error
/// naming the location/entity when this delete would strip that tier's
/// LAST covering rate (the tenant-global tier is deliberately unguarded —
/// `Ok(None)` from the resolver is the legitimate "no tax" answer). The
/// error surfaces to the wire as `AppError::Core` with the full message.
/// F1 SURFACING DEBT: the refusal needs an author-replacement path in the
/// configuration UI — the operator must create the replacement rate BEFORE
/// the delete can succeed, not just see the refusal.
#[command]
#[specta::specta]
pub async fn delete_tax_rate_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tax::delete_rate_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

// ── Dependency Counts (TAX-03) ───────────────────────────────────────

/// Get dependency (reference) counts for a tax rate in the store resolved
/// from a session token. ADR #7.
///
/// TAX-01: session-scoped read with `SETTINGS_READ` on the backend.
/// TAX-03: the delete-confirmation UI fetches these counts before showing
/// the confirm dialog, so the operator can see exactly what archiving the
/// rate will detach (product/category assignments) and what blocks it
/// (historical sale lines).
#[command]
#[specta::specta]
pub async fn get_tax_rate_dependency_counts_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<TaxRateDependencyCountsDto, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tax::dependency_counts_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

// ── Category Tax Rates ───────────────────────────────────────────────

/// List category-to-tax-rate assignments for the store resolved from a
/// session token. ADR #7. TAX-01: session-scoped with `SETTINGS_READ`.
#[command]
#[specta::specta]
pub async fn list_category_tax_rates_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<CategoryTaxRateRow>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tax::list_category_rates_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Set (replace) the tax rates assigned to a category in the store resolved
/// from a session token. ADR #7. TAX-01: session-scoped with `SETTINGS_EDIT`.
#[command]
#[specta::specta]
pub async fn set_category_tax_rates_scoped(
    session_token: String,
    args: SetCategoryTaxRatesArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tax::set_category_rates_scoped(&ctx, &session_token, &args)
        .await
        .map_err(Into::into)
}

// ── E1-5: statutory rounding-mode read surface ────────────────────────

/// The statutory rounding directive of each named rate row, in one batch
/// read (E1-5 read surface over the E1-2 core door). Mirrors the
/// list_tax_rate_scopes side-channel precedent: a session-scoped read,
/// gated `SETTINGS_READ`, resolving the store from the session token.
///
/// Wire: a map keyed by the requested rate ids — `"half_up"` /
/// `"truncate"` verbatim from the core RoundingMode serde spellings,
/// `null` when the row's column is `''` or the id does not match a live
/// row (both mean the store preference applies; unknown and absent read
/// identically so the lookup is never a second failure mode). The core
/// fn chunks ids below SQLite's bind limit and refuses out-of-alphabet
/// values loudly (the CHECK makes them hand-edited data).
#[command]
#[specta::specta]
pub async fn list_tax_rate_rounding_modes_scoped(
    session_token: String,
    rate_ids: Vec<String>,
    state: State<'_, AppState>,
) -> Result<std::collections::HashMap<String, Option<RoundingMode>>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tax::rounding_modes_scoped(&ctx, &session_token, &rate_ids)
        .await
        .map_err(Into::into)
}

/// Business logic for the batch rounding-mode read (extracted for
/// testing, mirroring `run_list_tax_rates`).
#[cfg(test)]
fn run_list_tax_rate_rounding_modes(
    conn: &rusqlite::Connection,
    rate_ids: &[&str],
) -> Result<std::collections::HashMap<String, Option<RoundingMode>>, AppError> {
    kasirmu_bridge::tax::run_list_tax_rate_rounding_modes(conn, rate_ids).map_err(AppError::from)
}

// ── Tests ──────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "tax_tests.rs"]
mod tests;
