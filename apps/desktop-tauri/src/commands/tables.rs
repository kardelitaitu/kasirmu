//! Table management Tauri commands.
//!
//! CRUD for restaurant floor-plan tables plus section listing.
//!
//! All commands have scoped variants (ADR #7) that use the session token
//! pattern. Old commands are preserved with deprecation notices.

// Wave F: the bodies moved to kasirmu_bridge::tables. The three read commands
// gate on sales:process|sales:view in the bridge; the six write commands keep
// their TABLES_* gates in the bridge fn. The cross-terminal lease doors and
// the LAN table-sync publish seam moved to the bridge too (the shell passes
// its lease tracker in), leaving this file as the tauri shim layer only.

use kasirmu_core::Table;
#[allow(unused_imports)] // sibling tables_tests.rs depends on it
use kasirmu_core::db::Store;
use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

// ── Read Commands ────────────────────────────────────────────────────

/// List tables for the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn list_tables_scoped(
    session_token: String,
    section: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<Table>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tables::list_tables_scoped(&ctx, &session_token, section)
        .await
        .map_err(Into::into)
}

/// Get a table from the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn get_table_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<Table>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tables::get_table_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

/// List sections for the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn list_sections_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<String>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tables::list_sections_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

// ── Write Commands ───────────────────────────────────────────────────

/// Create a table in the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn create_table_scoped(
    session_token: String,
    table: Table,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let ctx = state.bridge_ctx();
    let res = kasirmu_bridge::tables::create_table_scoped(&ctx, &session_token, table)
        .await
        .map_err(AppError::from)?;
    kasirmu_bridge::tables::publish_table_sync(&ctx, &res).await;
    Ok(res)
}

/// Update a table in the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn update_table_scoped(
    session_token: String,
    table: Table,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let ctx = state.bridge_ctx();
    let res = kasirmu_bridge::tables::update_table_scoped(&ctx, &session_token, table)
        .await
        .map_err(AppError::from)?;
    kasirmu_bridge::tables::publish_table_sync(&ctx, &res).await;
    Ok(res)
}

/// Delete a table in the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn delete_table_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tables::delete_table_scoped(&ctx, &session_token, &id)
        .await
        .map_err(Into::into)
}

/// Update a table's status in the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn update_table_status_scoped(
    session_token: String,
    id: String,
    status: String,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let ctx = state.bridge_ctx();
    let res =
        kasirmu_bridge::tables::update_table_status_scoped(&ctx, &session_token, &id, &status)
            .await
            .map_err(AppError::from)?;
    kasirmu_bridge::tables::publish_table_sync(&ctx, &res).await;
    Ok(res)
}

/// Assign an order to a table in the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn assign_table_order_scoped(
    session_token: String,
    table_id: String,
    sale_id: String,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let ctx = state.bridge_ctx();
    let res = kasirmu_bridge::tables::assign_table_order_scoped(
        &ctx,
        &session_token,
        &table_id,
        &sale_id,
    )
    .await
    .map_err(AppError::from)?;
    kasirmu_bridge::tables::publish_table_sync(&ctx, &res).await;
    Ok(res)
}

/// Release a table in the store resolved from a session token. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn release_table_scoped(
    session_token: String,
    table_id: String,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let ctx = state.bridge_ctx();
    let res = kasirmu_bridge::tables::release_table_scoped(&ctx, &session_token, &table_id)
        .await
        .map_err(AppError::from)?;
    kasirmu_bridge::tables::publish_table_sync(&ctx, &res).await;
    Ok(res)
}

// ── Cross-terminal edit leases ───────────────────────────────────────

/// Claim the cross-terminal edit lease for an open bill / tab. ADR #7.
///
/// The LAN bridge forwards the `LockAcquired` event to every peer terminal,
/// which raises its tab-conflict warning before it can overwrite the same tab.
/// A lease already held by another terminal and still valid is a conflict and
/// the claim is refused without publishing a competing lease.
#[tauri::command]
#[specta::specta]
pub async fn claim_table_lease_scoped(
    session_token: String,
    tab_id: String,
    table_number: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tables::claim_table_lease_scoped(
        &ctx,
        &state.table_lease_tracker,
        &session_token,
        tab_id,
        table_number,
    )
    .await
    .map_err(Into::into)
}

/// Release the cross-terminal edit lease for an open bill / tab. ADR #7.
#[tauri::command]
#[specta::specta]
pub async fn release_table_lease_scoped(
    session_token: String,
    tab_id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tables::release_table_lease_scoped(
        &ctx,
        &state.table_lease_tracker,
        &session_token,
        tab_id,
    )
    .await
    .map_err(Into::into)
}

#[cfg(test)]
#[path = "tables_tests.rs"]
mod tests;
