//! Tax rate configuration commands.
//!
//! These commands provide CRUD access to the `tax_rates` table and
//! category-level tax rate assignments for the TaxConfigurationScreen
//! front-end.

use tauri::{State, command};

use kasirmu_core::db::Store;
use kasirmu_core::db::tax::TaxRateWindow;
use kasirmu_core::tax_rate::RoundingMode;

use crate::commands::authz::{
    require_permission_for_session, require_permission_for_session_resource,
};
use crate::error::AppError;
use crate::state::AppState;

// ── DTOs ──────────────────────────────────────────────────────────────
//
// One wire definition, not two. Every type these commands speak is re-exported
// from `kasirmu_bridge::tax` — which the desktop shell already re-exports — so the
// two shells can no longer disagree about a key name. All eight field sets and
// their serde attributes were diffed item by item before the local copies were
// deleted; every one was identical, so the swap is wire-neutral by
// construction and the tablet test module keeps constructing these DTOs by
// name unchanged.
//
// `TaxRateDependencyCountsDto` is the reason to care about the copies at all:
// the tablet's carried `rename_all = "camelCase"`, which emitted `saleLines`,
// while the renderer reads `sale_lines` (`ui/src/api/tax.ts:114`, consumed by
// the delete guard at
// `ui/src/features/tax/TaxConfigurationScreen.tsx:933`). The guard therefore
// read `undefined`, `undefined > 0` is `false`, and a rate that historical sale
// lines reference was offered for deletion with no warning — the backend
// refused it anyway, so the bug cost the operator the warning, not the rows.
// Sharing the type makes the bridge's corrected wire the only wire.
pub use kasirmu_bridge::tax::{
    CategoryTaxRateRow, CreateTaxRateArgs, SetCategoryTaxRatesArgs, TaxRateDependencyCountsDto,
    TaxRateDto, TaxRateScopeDto, TaxRateWindowDto, UpdateTaxRateArgs,
};

fn scope_dto(s: &kasirmu_core::db::tax::TaxRateScope) -> TaxRateScopeDto {
    use kasirmu_core::db::tax::TaxRateScope;
    match s {
        TaxRateScope::Global => TaxRateScopeDto {
            scope: "global".into(),
            legal_entity_id: None,
            location_id: None,
        },
        TaxRateScope::LegalEntity(id) => TaxRateScopeDto {
            scope: "legal_entity".into(),
            legal_entity_id: Some(id.clone()),
            location_id: None,
        },
        TaxRateScope::Location(id) => TaxRateScopeDto {
            scope: "location".into(),
            legal_entity_id: None,
            location_id: Some(id.clone()),
        },
    }
}

fn window_dto(w: &kasirmu_core::db::tax::TaxRateWindow) -> TaxRateWindowDto {
    TaxRateWindowDto {
        effective_from: w.effective_from.clone(),
        effective_to: w.effective_to.clone(),
    }
}

fn to_dto(r: kasirmu_core::tax_rate::TaxRate) -> TaxRateDto {
    let display_rate = r.display_rate();
    TaxRateDto {
        id: r.id,
        name: r.name,
        rate_bps: r.rate_bps,
        is_default: r.is_default,
        is_inclusive: r.is_inclusive,
        display_rate,
        created_at: r.created_at,
        updated_at: r.updated_at,
        scope: None,
        window: None,
    }
}

// ── Tax Rate CRUD ─────────────────────────────────────────────────────

#[command]
#[specta::specta]
/// List tax rates for the store resolved from a session token. ADR #7.
///
/// TAX-01: session-scoped read with `SETTINGS_READ` on the backend.
pub async fn list_tax_rates_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<TaxRateDto>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::SETTINGS_READ)
        .await?;
    let conn = state.resolve_store(&session_token)?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    run_list_tax_rates(&db)
}

/// Business logic for listing tax rates (extracted for testing).
///
/// Joins `list_tax_rate_scopes()` so each row carries its authoring scope
/// and validity window (Option B side-channel composition — the core
/// `TaxRate` struct is not widened, and the sync snapshot wire is
/// untouched: this join lives entirely in the IPC response).
fn run_list_tax_rates(conn: &rusqlite::Connection) -> Result<Vec<TaxRateDto>, AppError> {
    let store = Store::new(conn);
    let rates = store.list_tax_rates()?;
    let scopes = store.list_tax_rate_scopes()?;
    let by_id: std::collections::HashMap<&str, &kasirmu_core::db::tax::TaxRateScopeInfo> =
        scopes.iter().map(|s| (s.id.as_str(), s)).collect();
    Ok(rates
        .into_iter()
        .map(|r| {
            let mut dto = to_dto(r);
            if let Some(info) = by_id.get(dto.id.as_str()) {
                dto.scope = Some(scope_dto(&info.scope));
                dto.window = Some(window_dto(&info.window));
            }
            dto
        })
        .collect())
}

/// Resource-gate a caller-supplied tax scope arm, mirroring the bridge
/// twin: entity arm needs entity/organization coverage, location arm
/// that location (or its entity / organization), and the tenant-global
/// arm is org-wide. Both-set keeps permission-then-refusal order.
async fn authorize_tax_scope(
    state: &AppState,
    session: &kasirmu_core::session::SessionContext,
    legal_entity_id: Option<&str>,
    location_id: Option<&str>,
) -> Result<(), AppError> {
    use kasirmu_core::db::assignments::ScopeType;
    let (scope_type, scope_id) = match (legal_entity_id, location_id) {
        (Some(entity), None) => (ScopeType::LegalEntity, entity),
        (None, Some(location)) => (ScopeType::Location, location),
        (None, None) => (ScopeType::Organization, ""),
        (Some(_), Some(_)) => {
            require_permission_for_session(
                state,
                session,
                kasirmu_core::permissions::SETTINGS_EDIT,
            )
            .await?;
            scoped_scope(legal_entity_id, location_id)?;
            return Ok(());
        }
    };
    require_permission_for_session_resource(
        state,
        session,
        kasirmu_core::permissions::SETTINGS_EDIT,
        scope_type,
        scope_id,
    )
    .await
}

/// Resource-gate the arm a rate is STORED under (see the bridge twin):
/// moving another scope's rate into the caller's arm must not launder
/// the write. No scope row gates as the global arm, fail-closed.
async fn authorize_stored_tax_scope(
    state: &AppState,
    session: &kasirmu_core::session::SessionContext,
    conn: &std::sync::Mutex<rusqlite::Connection>,
    rate_id: &str,
) -> Result<(), AppError> {
    let stored = {
        let db = conn
            .lock()
            .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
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
    authorize_tax_scope(state, session, legal_entity_id, location_id).await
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
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    authorize_tax_scope(
        &state,
        &session,
        args.legal_entity_id.as_deref(),
        args.location_id.as_deref(),
    )
    .await?;
    let conn = state.resolve_store(&session_token)?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    run_create_tax_rate(&db, &args)
}

/// Business logic for creating a tax rate (extracted for testing).
///
/// Routes on the optional scope/window args: any of them present sends the
/// write to the tier-scoped core fn (`create_tax_rate_scoped`, which
/// validates the window and the scope target and clears only its own
/// tier's default); all absent keeps the legacy global-arm write so
/// existing callers behave byte-identically. Both-set entity+location is
/// refused here, before the core could see it.
fn run_create_tax_rate(
    conn: &rusqlite::Connection,
    args: &CreateTaxRateArgs,
) -> Result<TaxRateDto, AppError> {
    let store = Store::new(conn);
    let wants_scope = args.legal_entity_id.is_some()
        || args.location_id.is_some()
        || args.effective_from.is_some()
        || args.effective_to.is_some();
    let dto = if wants_scope {
        let scope = scoped_scope(args.legal_entity_id.as_deref(), args.location_id.as_deref())?;
        let window = TaxRateWindow {
            effective_from: args.effective_from.clone(),
            effective_to: args.effective_to.clone(),
        };
        let rate = store.create_tax_rate_scoped(
            &args.name,
            args.rate_bps,
            args.is_default,
            args.is_inclusive,
            &scope,
            &window,
        )?;
        let mut dto = to_dto(rate);
        dto.scope = Some(scope_dto(&scope));
        dto.window = Some(window_dto(&window));
        dto
    } else {
        let rate = store.create_tax_rate(
            &args.name,
            args.rate_bps,
            args.is_default,
            args.is_inclusive,
        )?;
        let mut dto = to_dto(rate);
        dto.scope = Some(scope_dto(&kasirmu_core::db::tax::TaxRateScope::Global));
        dto.window = Some(window_dto(&TaxRateWindow {
            effective_from: None,
            effective_to: None,
        }));
        dto
    };
    Ok(dto)
}

/// Resolve the optional scope args to a core scope, refusing the both-set
/// combination the core CHECK would reject anyway — at the boundary, with
/// a message that names the mistake rather than a SQLite error.
fn scoped_scope(
    legal_entity_id: Option<&str>,
    location_id: Option<&str>,
) -> Result<kasirmu_core::db::tax::TaxRateScope, AppError> {
    kasirmu_core::db::tax::TaxRateScope::classify(legal_entity_id, location_id).ok_or_else(|| {
        AppError::from(kasirmu_core::CoreError::Validation {
            field: "legal_entity_id",
            message: "legal_entity_id and location_id are mutually exclusive: a tax rate                       is entity-scoped OR location-scoped OR tenant-global"
                .into(),
        })
    })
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
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    authorize_tax_scope(
        &state,
        &session,
        args.legal_entity_id.as_deref(),
        args.location_id.as_deref(),
    )
    .await?;
    let conn = state.resolve_store(&session_token)?;
    authorize_stored_tax_scope(&state, &session, &conn, &args.id).await?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    run_update_tax_rate(&db, &args)
}

/// Business logic for updating a tax rate (extracted for testing).
///
/// Same routing rule as [`run_create_tax_rate`]: scope/window args present
/// route to the tier-scoped core fn, all absent keep the legacy global-arm
/// write. F1 SURFACING DEBT: a tier change (new legal_entity_id or
/// location_id) silently empties the vacated tier's default — the UI must
/// warn before saving, because nothing re-fills that tier.
fn run_update_tax_rate(
    conn: &rusqlite::Connection,
    args: &UpdateTaxRateArgs,
) -> Result<TaxRateDto, AppError> {
    let store = Store::new(conn);
    let wants_scope = args.legal_entity_id.is_some()
        || args.location_id.is_some()
        || args.effective_from.is_some()
        || args.effective_to.is_some();
    let dto = if wants_scope {
        let scope = scoped_scope(args.legal_entity_id.as_deref(), args.location_id.as_deref())?;
        let window = TaxRateWindow {
            effective_from: args.effective_from.clone(),
            effective_to: args.effective_to.clone(),
        };
        let rate = store.update_tax_rate_scoped(
            &args.id,
            &args.name,
            args.rate_bps,
            args.is_default,
            args.is_inclusive,
            &scope,
            &window,
        )?;
        let mut dto = to_dto(rate);
        dto.scope = Some(scope_dto(&scope));
        dto.window = Some(window_dto(&window));
        dto
    } else {
        let rate = store.update_tax_rate(
            &args.id,
            &args.name,
            args.rate_bps,
            args.is_default,
            args.is_inclusive,
        )?;
        let mut dto = to_dto(rate);
        dto.scope = Some(scope_dto(&kasirmu_core::db::tax::TaxRateScope::Global));
        dto.window = Some(window_dto(&TaxRateWindow {
            effective_from: None,
            effective_to: None,
        }));
        dto
    };
    Ok(dto)
}

/// Delete (archive) a tax rate in the store resolved from a session token.
/// ADR #7.
///
/// TAX-01: resolves the store from the session and enforces
/// `SETTINGS_EDIT` on the backend.
///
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
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    let conn = state.resolve_store(&session_token)?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);

    store.delete_tax_rate(&id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(())
}

// ── Dependency Counts (TAX-03) ───────────────────────────────────────
//
// The DTO itself is re-exported above; this section holds only its commands.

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
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::SETTINGS_READ)
        .await?;
    let conn = state.resolve_store(&session_token)?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let counts = store.tax_rate_dependency_counts(&id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(TaxRateDependencyCountsDto {
        products: counts.products,
        categories: counts.categories,
        sale_lines: counts.sale_lines,
    })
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
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::SETTINGS_READ)
        .await?;
    let conn = state.resolve_store(&session_token)?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let rows = run_list_category_tax_rates(&db);
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    rows
}

/// Business logic for listing category tax rates (extracted for testing).
fn run_list_category_tax_rates(
    db: &rusqlite::Connection,
) -> Result<Vec<CategoryTaxRateRow>, AppError> {
    let store = Store::new(db);
    let categories = store.list_categories()?;

    let mut rows = Vec::new();
    for cat in &categories {
        let ids = store.get_category_tax_rates(&cat.id)?;
        if !ids.is_empty() {
            rows.push(CategoryTaxRateRow {
                category_id: cat.id.clone(),
                tax_rate_ids: ids,
            });
        }
    }
    Ok(rows)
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
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    let conn = state.resolve_store(&session_token)?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);

    store.set_category_tax_rates(&args.category_id, &args.tax_rate_ids)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(())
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
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::SETTINGS_READ)
        .await?;
    let conn = state.resolve_store(&session_token)?;
    let db = conn
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let refs: Vec<&str> = rate_ids.iter().map(String::as_str).collect();
    let out = Store::new(&db).list_tax_rate_rounding_modes(&refs)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(out)
}

/// Business logic for the batch rounding-mode read (extracted for
/// testing, mirroring `run_list_tax_rates`).
#[cfg(test)]
fn run_list_tax_rate_rounding_modes(
    conn: &rusqlite::Connection,
    rate_ids: &[&str],
) -> Result<std::collections::HashMap<String, Option<RoundingMode>>, AppError> {
    let store = Store::new(conn);
    Ok(store.list_tax_rate_rounding_modes(rate_ids)?)
}

// ── Tests ──────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "tax_tests.rs"]
mod tests;
