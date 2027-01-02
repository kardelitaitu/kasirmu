//! Table management Tauri commands.
//!
//! CRUD for restaurant floor-plan tables plus section listing.
//!
//! All commands have scoped variants (ADR #7) that use the session token
//! pattern. Old commands are preserved with deprecation notices.

// Wave F: the bodies moved to kasirmu_bridge::tables. The three read commands
// gate on sales:process|sales:view in the bridge; the six write commands keep
// their TABLES_* gates in the bridge fn. The lease claim door and the LAN
// table-sync publish seam moved to the bridge too (the shell passes its lease
// tracker in); the publish identity gate stays in the shell (below) because
// the bridge publish carries the table verbatim. The lease RELEASE door stays in the shell for now: its
// exactly-one-own-lease refusal (below) is stricter than the bridge copy's
// first-match-any-holder resolution, and a shim-side pre-check could not
// stop the bridge from resolving a foreign lease first, so the strict body
// is kept whole here until it is ported into the bridge.

use foundation::{identity::trimmed_identity, validate_identity};
use kasirmu_core::Table;
use tauri::State;

use crate::commands::authz::require_permission_for_session;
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

/// The sync event for one committed table change, if it may publish.
/// Peers replace their floor-plan row with the carried table verbatim,
/// applying by exact `table.id` lookup and storing `active_sale_id`
/// as carried, so the carried identities get the same normalisation
/// as the mobile status uplink: a legacy row holding padded spellings
/// published a frame no peer could match -- or wedged the peer row to
/// a sale no peer holds -- while the local transition answered Ok,
/// and a blank/garbled identity names no row or sale a peer holds,
/// so nothing publishes. An absent sale link stays absent (a free
/// table); a present-but-blank link is not published as absent, which
/// would hand peers an occupied row with no sale. The (status,
/// active_sale_id) pair gets the receive/discovery judgement too:
/// core's update door carries a legacy row's pair through unchanged,
/// so without this gate an occupied-with-no-sale or free-with-a-link
/// row (or an unknown status spelling) left as a frame every gated
/// peer refuses whole -- and an ungated peer wedges on -- while the
/// local edit answered Ok. Refusing whole here, rather than
/// inventing a repaired pair no transition committed, keeps the
/// producer honest about what peers will accept. The carried
/// geometry is judged for finiteness only, the one whole-row field
/// that can break the frame itself: JSON has no non-finite number,
/// so `serde_json` spells a NaN or infinite position/size as `null`
/// and every peer's `Table` deserialisation refuses the frame
/// whole, while the local door answered Ok. Core's
/// create/update/discovery doors refuse non-finite geometry
/// (TBL-08), but the status/assign/release doors carry a legacy
/// row's geometry through unjudged. Finite geometry outside the
/// discovery bounds, a blank name, and a negative capacity still
/// publish verbatim: the status receivers judge only the stamp and
/// the pair above and core writes only those fields, so
/// withholding them would lose a transition every peer would have
/// applied. So is `occurred_at`, with the required-stamp outcome
/// like the KDS frames: it has no absent spelling and peers store
/// it as the row `updated_at` under a freshness rule that orders
/// stamps as text, so a blank, padded, garbled, pre-floor, or
/// far-future stamp publishes nothing (far-future would wedge
/// the peer floor plan against every later legitimate
/// transition) and a believable one publishes canonical, not an
/// offset spelling that sorts on the wrong side.
fn table_status_event(table: &Table, occurred_at: String) -> Option<kasirmu_lan::TableSyncEvent> {
    let mut table = table.clone();
    table.id = foundation::identity::trimmed_identity_strict_control(Some(table.id))?;
    table.active_sale_id = match table.active_sale_id {
        Some(sale_id) => Some(foundation::identity::trimmed_identity_strict_control(
            Some(sale_id),
        )?),
        None => None,
    };
    if kasirmu_core::TableStatus::from_str(&table.status).is_none()
        || (table.status == "occupied") != table.active_sale_id.is_some()
        || ![table.pos_x, table.pos_y, table.width, table.height]
            .iter()
            .all(|value| value.is_finite())
    {
        return None;
    }
    let occurred_at = foundation::timestamp::bounded_stamp(&occurred_at).ok()?;
    Some(kasirmu_lan::TableSyncEvent::StatusChanged(
        kasirmu_lan::TableStatusChanged { table, occurred_at },
    ))
}

/// Publish one Table sync event on the kernel bus, best-effort.
/// The bridge owns the bus publish (main); the identity gate above
/// stays in the shell because the bridge publish carries the table
/// verbatim, so only the normalised table -- or nothing, for a
/// blank/garbled identity -- reaches it.
async fn publish_table_sync(state: &AppState, table: &Table) {
    let occurred_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let Some(event) = table_status_event(table, occurred_at) else {
        tracing::warn!(
            "table.sync not published: carried identity, status/sale pair, geometry, or occurred_at names no peer row or sale"
        );
        return;
    };
    let kasirmu_lan::TableSyncEvent::StatusChanged(changed) = event else {
        return;
    };
    let ctx = state.bridge_ctx();
    kasirmu_bridge::tables::publish_table_sync(&ctx, &changed.table).await;
}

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
    publish_table_sync(&state, &res).await;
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
    publish_table_sync(&state, &res).await;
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
    publish_table_sync(&state, &res).await;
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
    publish_table_sync(&state, &res).await;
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
    publish_table_sync(&state, &res).await;
    Ok(res)
}

// ── Cross-terminal edit leases ───────────────────────────────────────

/// This terminal's identity for lease ownership checks, in the trimmed
/// shape the tracker keys on: a blank/padded cached id names no holder, so
/// blank is absent and falls back like the bridge claim door does.
async fn local_terminal_id(state: &AppState) -> String {
    trimmed_identity(state.terminal_id.lock().await.clone())
        .unwrap_or_else(|| "local-terminal".to_string())
}

/// Publish one table-sync event on the kernel bus, best-effort.
async fn publish_table_lease_event(state: &AppState, event: &kasirmu_lan::TableSyncEvent) {
    let kernel = state.kernel.lock().await;
    if let Err(e) = kernel.event_bus().publish(event) {
        tracing::warn!(error = %e, "table lease publish failed");
    }
}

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
    // DESKTOP-TABLE-LEASE-UNGATED-01, release half: this door cleared ANY held
    // lease and broadcast `LockReleased` to every peer, with the same ungated read
    // as its gate. A low-privilege session could cancel a manager's tab-conflict
    // warning — the warning that stops two waiters overwriting one bill. Same gate
    // as the claim and as the tablet door (apps/mobile-tauri/src/commands/tables.rs:221).
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::TABLES_EDIT)
        .await?;
    validate_identity("tab_id", &tab_id).map_err(|e| AppError::Invalid(e.to_string()))?;

    let terminal_id = local_terminal_id(&state).await;
    // A claim is keyed by the table id while release only carries the cart id
    // (`tab_id`), so resolve the lease by either key before removing it —
    // otherwise a release leaves a phantom conflict behind until TTL expiry.
    // Recover a poisoned guard here too: falling back to the cart id as
    // the key published a LockReleased no peer could match to the table,
    // and skipping the write below left the lease in place until TTL.
    // Resolution must name exactly one lease held by THIS terminal (the
    // mobile twin, ca75d38c0): first-match over every holder freed an
    // arbitrary table when one cart was held against two, and a release
    // naming a foreign lease's cart broadcast LockReleased for that
    // foreign table under this terminal's id. Ambiguous or foreign
    // matches clear and publish nothing; the leases linger to a
    // table-keyed release or TTL expiry, the safe side. No match at all
    // still publishes the cart key: peers may hold the replica of a
    // lease this tracker lost (restart/expiry) and resolve it there.
    let active = state
        .table_lease_tracker
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .active_leases(kasirmu_bridge::tables::now_epoch_ms());
    let matches_tab = |l: &kasirmu_lan::TableLease| {
        l.table_id == tab_id || l.held_cart_id.as_deref() == Some(tab_id.as_str())
    };
    let mut own = active
        .iter()
        .filter(|l| l.terminal_id == terminal_id && matches_tab(l));
    let held_table_id = match (own.next(), own.next()) {
        (Some(lease), None) => lease.table_id.clone(),
        (None, _) if !active.iter().any(matches_tab) => tab_id.clone(),
        _ => {
            tracing::warn!(
                tab_id = %tab_id,
                terminal = %terminal_id,
                "refusing an ambiguous or foreign cart-keyed table lease release"
            );
            return Ok(());
        }
    };
    let released = kasirmu_lan::TableLockReleased {
        table_id: held_table_id,
        terminal_id: terminal_id.clone(),
        released_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    };
    {
        let mut tracker = state.table_lease_tracker.write().unwrap_or_else(|p| {
            tracing::warn!("table lease tracker poisoned; recovering guard to release");
            p.into_inner()
        });
        tracker.release(&released);
    }
    let event = kasirmu_lan::TableSyncEvent::LockReleased(released);
    publish_table_lease_event(&state, &event).await;
    Ok(())
}

#[cfg(test)]
#[path = "tables_tests.rs"]
mod tests;
