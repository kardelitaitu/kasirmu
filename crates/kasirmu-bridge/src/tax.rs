//! Tax-rate command doors (Wave A / S5) — the tauri-free half of both
//! shells' `commands/tax.rs` (desktop first, tablet by delegation).
//!
//! The DTOs and pure `&Connection` bodies live in
//! `modules_tax::commands` (bridge ceiling bank, 2026-12-28) and are
//! re-exported / delegated to below, so shell imports, Specta
//! registration and wire shapes are unchanged. What stays here is the
//! door wiring: the eight session-scoped operations, each consuming a
//! [`BridgeCtx`](crate::ctx::BridgeCtx), plus `require_tax_permission`.
//!
//! Gate order, store construction (`Store::new`, cache-free — as the shell
//! used) and error paths are verbatim ports of the command bodies: a shim
//! builds the context, calls one function here, and maps [`BridgeError`](crate::error::BridgeError)
//! back to `AppError` so the wire shape never moves. The module bodies
//! return `CoreError`, mapped through `From<CoreError>` onto the exact
//! `BridgeError::Core` variant they produced before the move.

use std::collections::HashMap;

use kasirmu_core::db::Store;
use kasirmu_core::tax_rate::RoundingMode;
use rusqlite::Connection;

use crate::ctx::{BridgeCtx, map_gate_error};
use crate::error::BridgeError;

// The rate/scope/window DTOs live in `modules_tax::commands`;
// re-exported here so shell imports and wire shapes are unchanged.
pub use modules_tax::commands::{
    CategoryTaxRateRow, CreateTaxRateArgs, SetCategoryTaxRatesArgs, TaxRateDependencyCountsDto,
    TaxRateDto, TaxRateScopeDto, TaxRateWindowDto, UpdateTaxRateArgs,
};

/// Verify a tax permission against the global identity database.
///
/// Users and roles are global authentication records (ADR #4 / ADR #7); tax
/// business data is read from the store-scoped connection after this check
/// succeeds. Verbatim port of `require_tax_permission` in the desktop command
/// module: same global-DB `Store::new`, same non-scope-aware
/// `require_permission`, so a legacy user without an assignment row keeps
/// behaving exactly as before.
///
/// Retained for the desktop shell adapter and its tests. The eight scoped
/// doors below gate through `BridgeCtx::require_session_permission`
/// instead — the scope-aware session gate (ADR #35 D5 / spec 0048) the
/// tablet bodies ran — so delegating the tablet shell here does not
/// weaken its authorization, and the desktop doors gain the same
/// fail-closed scope check create/update already had.
///
/// # Errors
///
/// Returns [`BridgeError::PermissionDenied`] when the user is missing,
/// inactive, or the role does not grant `permission`; [`BridgeError::Core`]
/// on DB errors.
pub async fn require_tax_permission(
    ctx: &BridgeCtx<'_>,
    user_id: &str,
    permission: &str,
) -> Result<(), BridgeError> {
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    store
        .require_permission(user_id, permission)
        .map_err(map_gate_error)
}

// ── Pure bodies (delegated) ──────────────────────────────────────────
//
// The DTOs and `run_*` bodies live in `modules_tax::commands` (bridge
// ceiling bank, 2026-12-28); these wrappers keep the bridge paths the
// shells call and map the module's `CoreError` onto the exact
// `BridgeError::Core` variant (discriminator and message) the bodies
// produced before the move, via `From<CoreError>`.

/// Business logic for listing tax rates over a locked store connection.
/// Delegates to [`modules_tax::commands::run_list_tax_rates`].
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when either tax query fails.
pub fn run_list_tax_rates(conn: &Connection) -> Result<Vec<TaxRateDto>, BridgeError> {
    Ok(modules_tax::commands::run_list_tax_rates(conn)?)
}

/// Business logic for creating a tax rate. Delegates to
/// [`modules_tax::commands::run_create_tax_rate`].
///
/// # Errors
///
/// Returns [`BridgeError::Core`] for the mutual-exclusion refusal (a typed
/// `Validation` error) and for any core write failure.
pub fn run_create_tax_rate(
    conn: &Connection,
    args: &CreateTaxRateArgs,
) -> Result<TaxRateDto, BridgeError> {
    Ok(modules_tax::commands::run_create_tax_rate(conn, args)?)
}

/// Business logic for updating a tax rate. Delegates to
/// [`modules_tax::commands::run_update_tax_rate`].
///
/// # Errors
///
/// Returns [`BridgeError::Core`] for the mutual-exclusion refusal and for
/// any core write failure (validation / not-found on the rate row).
pub fn run_update_tax_rate(
    conn: &Connection,
    args: &UpdateTaxRateArgs,
) -> Result<TaxRateDto, BridgeError> {
    Ok(modules_tax::commands::run_update_tax_rate(conn, args)?)
}

/// Business logic for listing category tax rates over a locked connection.
/// Delegates to [`modules_tax::commands::run_list_category_tax_rates`].
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when the category list or an assignment
/// lookup fails.
pub fn run_list_category_tax_rates(
    db: &Connection,
) -> Result<Vec<CategoryTaxRateRow>, BridgeError> {
    Ok(modules_tax::commands::run_list_category_tax_rates(db)?)
}

/// Business logic for the batch rounding-mode read. Delegates to
/// [`modules_tax::commands::run_list_tax_rate_rounding_modes`].
///
/// # Errors
///
/// Returns [`BridgeError::Core`] when the batch read fails — including the
/// core's loud refusal on an out-of-alphabet stored value.
pub fn run_list_tax_rate_rounding_modes(
    conn: &Connection,
    rate_ids: &[&str],
) -> Result<HashMap<String, Option<RoundingMode>>, BridgeError> {
    Ok(modules_tax::commands::run_list_tax_rate_rounding_modes(
        conn, rate_ids,
    )?)
}

// ── Session-scoped operations ────────────────────────────────────────

/// Lock the session store connection, naming a poisoned lock as
/// Internal. One shared door for every scoped tax operation: the
/// update door locks twice (stored-scope gate, then the write), and
/// a per-site copy of this arm could never be exercised on the
/// second lock — the first lock's refusal returns first.
fn lock_store(
    conn: &std::sync::Mutex<Connection>,
) -> Result<std::sync::MutexGuard<'_, Connection>, BridgeError> {
    conn.lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))
}

/// List tax rates for the store resolved from a session token. ADR #7.
///
/// TAX-01: session-scoped read with `SETTINGS_READ` on the backend.
///
/// Gate order mirrors the command body: resolve the session, authorize the
/// user scope-aware against the GLOBAL identity DB, then open the store
/// connection and read.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `SETTINGS_READ`,
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] from the read.
pub async fn list_rates_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<TaxRateDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_READ)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = lock_store(&conn)?;
    let rows = run_list_tax_rates(&db);
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    rows
}

/// Resource-gate a caller-supplied tax scope arm (argument-trust
/// residual): the arm names whose rates the write will govern, so the
/// caller's assignment must COVER it — a legal-entity arm needs entity
/// (or organization) coverage, a location arm that location (or its
/// entity / organization), and the tenant-global arm is org-wide, so
/// only organization coverage may author it. Legacy users without an
/// assignment row stay unrestricted (the resource gate's documented
/// carve-out). Both-set keeps the existing order: permission first,
/// then the mutual-exclusion refusal.
async fn authorize_tax_scope(
    ctx: &BridgeCtx<'_>,
    session: &kasirmu_core::session::SessionContext,
    legal_entity_id: Option<&str>,
    location_id: Option<&str>,
) -> Result<(), BridgeError> {
    use kasirmu_core::db::assignments::ScopeType;
    let (scope_type, scope_id) = match (legal_entity_id, location_id) {
        (Some(entity), None) => (ScopeType::LegalEntity, entity),
        (None, Some(location)) => (ScopeType::Location, location),
        (None, None) => (ScopeType::Organization, ""),
        (Some(_), Some(_)) => {
            ctx.require_session_permission(session, kasirmu_core::permissions::SETTINGS_EDIT)
                .await?;
            // Both-set is refused by `scoped_scope` itself; mapping its
            // (unreachable) success to `Ok` keeps one refusal shape.
            return modules_tax::commands::scoped_scope(legal_entity_id, location_id)
                .map(|_| ())
                .map_err(BridgeError::from);
        }
    };
    ctx.require_permission_for_session_resource(
        session,
        kasirmu_core::permissions::SETTINGS_EDIT,
        scope_type,
        scope_id,
    )
    .await
}

/// Resource-gate the arm a rate is STORED under, so moving another
/// scope's rate into the caller's own arm cannot launder the write.
/// A rate with no scope row (or no rate at all) gates as the global
/// arm — fail-closed for scoped callers, and the core still produces
/// its not-found refusal for organization/legacy callers.
async fn authorize_stored_tax_scope(
    ctx: &BridgeCtx<'_>,
    session: &kasirmu_core::session::SessionContext,
    conn: &std::sync::Mutex<Connection>,
    rate_id: &str,
) -> Result<(), BridgeError> {
    let stored = {
        let db = lock_store(conn)?;
        Store::new(&db)
            .list_tax_rate_scopes()?
            .into_iter()
            .find(|info| info.id == rate_id)
            .map(|info| info.scope)
    };
    let (legal_entity_id, location_id) = match &stored {
        Some(scope) => scope.scope_columns(),
        None => (None, None),
    };
    authorize_tax_scope(ctx, session, legal_entity_id, location_id).await
}

/// Create a tax rate in the store resolved from a session token. ADR #7.
///
/// TAX-01: resolves the store from the session, enforces `SETTINGS_EDIT`
/// on the backend, and rejects rates outside the bounded range (TAX-04).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] (mutual exclusion / validation / range).
pub async fn create_rate_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &CreateTaxRateArgs,
) -> Result<TaxRateDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    authorize_tax_scope(
        ctx,
        &session,
        args.legal_entity_id.as_deref(),
        args.location_id.as_deref(),
    )
    .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = lock_store(&conn)?;
    run_create_tax_rate(&db, args)
}

/// Update a tax rate in the store resolved from a session token. ADR #7.
///
/// TAX-01: resolves the store from the session and enforces
/// `SETTINGS_EDIT` on the backend.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] (mutual exclusion / validation / not-found).
pub async fn update_rate_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &UpdateTaxRateArgs,
) -> Result<TaxRateDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    authorize_tax_scope(
        ctx,
        &session,
        args.legal_entity_id.as_deref(),
        args.location_id.as_deref(),
    )
    .await?;
    let conn = ctx.resolve_store(session_token)?;
    authorize_stored_tax_scope(ctx, &session, &conn, &args.id).await?;
    let db = lock_store(&conn)?;
    run_update_tax_rate(&db, args)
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
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] (the coverage-guard refusal / not-found).
pub async fn delete_rate_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    authorize_stored_tax_scope(ctx, &session, &conn, id).await?;
    let db = lock_store(&conn)?;
    modules_tax::commands::run_delete_tax_rate(&db, id).map_err(BridgeError::from)
}

/// Get dependency (reference) counts for a tax rate in the store resolved
/// from a session token. ADR #7.
///
/// TAX-01: session-scoped read with `SETTINGS_READ` on the backend.
/// TAX-03: the delete-confirmation UI fetches these counts before showing
/// the confirm dialog, so the operator can see exactly what archiving the
/// rate will detach (product/category assignments) and what blocks it
/// (historical sale lines).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] when a count query fails (an unknown id
/// reads as all-zero counts, not a not-found refusal).
pub async fn dependency_counts_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<TaxRateDependencyCountsDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_READ)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = lock_store(&conn)?;
    let counts = modules_tax::commands::run_tax_rate_dependency_counts(&db, id);
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(counts?)
}

/// List category-to-tax-rate assignments for the store resolved from a
/// session token. ADR #7. TAX-01: session-scoped with `SETTINGS_READ`.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`],
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] from the reads.
pub async fn list_category_rates_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<CategoryTaxRateRow>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_READ)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = lock_store(&conn)?;
    let rows = run_list_category_tax_rates(&db);
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    rows
}

/// Set (replace) the tax rates assigned to a category in the store resolved
/// from a session token. ADR #7. TAX-01: session-scoped with `SETTINGS_EDIT`.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] (unknown rate id / category id).
pub async fn set_category_rates_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &SetCategoryTaxRatesArgs,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = lock_store(&conn)?;
    modules_tax::commands::run_set_category_tax_rates(&db, args)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(())
}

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
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] from the batch read.
pub async fn rounding_modes_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    rate_ids: &[String],
) -> Result<HashMap<String, Option<RoundingMode>>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_READ)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = lock_store(&conn)?;
    let refs: Vec<&str> = rate_ids.iter().map(String::as_str).collect();
    let out = run_list_tax_rate_rounding_modes(&db, &refs);
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    out
}

#[cfg(test)]
#[path = "tax_tests.rs"]
mod tests;
