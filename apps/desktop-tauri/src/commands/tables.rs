//! Table management Tauri commands.
//!
//! CRUD for restaurant floor-plan tables plus section listing.
//!
//! All commands have scoped variants (ADR #7) that use the session token
//! pattern. Old commands are preserved with deprecation notices.

// Wave F: the bodies moved to kasirmu_bridge::tables. The three read commands
// stay GATE-FREE (no permission check by design — resolve_store alone);
// the six write commands keep their TABLES_* gates in the bridge fn.

use kasirmu_core::Table;
use tauri::State;

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;
use foundation::{identity::trimmed_identity, validate_identity, validate_identity_exact};
use kasirmu_bridge::error::BridgeError;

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
async fn publish_table_sync(state: &AppState, table: &Table) {
    let occurred_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let Some(event) = table_status_event(table, occurred_at) else {
        tracing::warn!(
            "table.sync not published: carried identity, status/sale pair, geometry, or occurred_at names no peer row or sale"
        );
        return;
    };
    let kernel = state.kernel.lock().await;
    if let Err(e) = kernel.event_bus().publish(&event) {
        tracing::warn!(error = %e, "table.sync publish failed");
    }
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

// Normalise the cached identity like the LAN daemon and the tablet
// lease doors do: the cache can hold a legacy provisioning row verbatim
// after boot, and the lease tracker (like every peer) refuses a
// blank/padded terminal identity, so trusting the cache as-is turned
// every claim into a phantom conflict naming this terminal itself and
// published releases no tracker could match. Blank is absent, hence
// the fallbacks.
async fn local_terminal_label(state: &AppState) -> String {
    trimmed_identity(state.terminal_id.lock().await.clone())
        .unwrap_or_else(|| "terminal".to_string())
}

async fn local_terminal_id(state: &AppState) -> String {
    trimmed_identity(state.terminal_id.lock().await.clone())
        .unwrap_or_else(|| "local-terminal".to_string())
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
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
    // DESKTOP-TABLE-LEASE-UNGATED-01: the gate here used to be a call to
    // `tables::list_tables_scoped`, which is marked `ungated-ok` in the bridge —
    // it proves the token is a live session and opens the store, and asks nobody
    // whether the caller may HOLD a lease. The write twin is gated
    // (`crates/kasirmu-bridge/src/tables.rs:173`, TABLES_ASSIGN) and the tablet's
    // same door requires TABLES_EDIT, so a cashier could squat a tab for the full
    // 300_000 ms TTL and every peer terminal would refuse it as "being edited".
    // A lease is opened for EDITING, which is what TABLES_EDIT names.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::TABLES_EDIT)
        .await?;
    validate_identity("tab_id", &tab_id).map_err(|e| AppError::Invalid(e.to_string()))?;
    if let Some(table_number) = &table_number {
        validate_identity_exact("table_number", table_number)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
    }

    let terminal_id = local_terminal_id(&state).await;
    let terminal_label = local_terminal_label(&state).await;
    // `table_number` carries the human table name (or id) the UI passes as
    // `selected.name`; the lease is keyed on the table while the held cart id
    // (`tab_id`) lets peer terminals match it against `activeBill.id`
    // (see useTabLeases wireLeaseKey).
    let table_id = table_number.clone().unwrap_or_else(|| tab_id.clone());
    let lock = kasirmu_lan::TableLockAcquired {
        table_id,
        terminal_id: terminal_id.clone(),
        terminal_label: Some(terminal_label),
        held_cart_id: Some(tab_id.clone()),
        lease_ttl_ms: kasirmu_lan::table_sync::DEFAULT_TABLE_LEASE_TTL_MS,
        acquired_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    };
    let now_ms = now_epoch_ms();
    // Recover a poisoned guard, as the setup_lan arms do: the tracker is a
    // plain map of whole leases mutated by single insert/remove steps, so a
    // panic under the guard cannot leave a lease half-written. Refusing
    // here wedged every later claim for the session while peers kept
    // acting on their holders; recovery preserves the holder, so a foreign
    // lease still conflicts below.
    let granted = {
        let mut tracker = state.table_lease_tracker.write().unwrap_or_else(|p| {
            tracing::warn!("table lease tracker poisoned; recovering guard to claim");
            p.into_inner()
        });
        tracker.try_acquire(lock.clone(), now_ms)
    };
    if let Err(current) = granted {
        return Err(AppError::from(BridgeError::Invalid(format!(
            "tab is being edited by {}",
            current.terminal_id
        ))));
    }
    let event = kasirmu_lan::TableSyncEvent::LockAcquired(lock);
    publish_table_lease_event(&state, &event).await;
    Ok(())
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
        .active_leases(now_epoch_ms());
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
