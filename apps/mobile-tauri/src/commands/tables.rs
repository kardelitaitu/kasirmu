use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use tauri::{State, command};

use kasirmu_core::Table;
use kasirmu_core::db::Store;
use kasirmu_core::session::SessionContext;

use foundation::{validate_identity, validate_identity_exact};

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;

/// Lock a store database, naming the failure the same way at every door.
fn lock_store(
    conn: &Arc<Mutex<rusqlite::Connection>>,
) -> Result<MutexGuard<'_, rusqlite::Connection>, AppError> {
    conn.lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))
}

/// Table reads accept either sales permission (bridge parity).
async fn require_table_read(state: &AppState, session: &SessionContext) -> Result<(), AppError> {
    // Fully qualified so the gate census key collector
    // (apps/desktop-tauri/tests/gate_audit.rs), which reads
    // `permissions::KEY` tokens, still pins these two keys.
    if require_permission_for_session(state, session, kasirmu_core::permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        require_permission_for_session(state, session, kasirmu_core::permissions::SALES_VIEW)
            .await?;
    }
    Ok(())
}

/// List tables resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn list_tables_scoped(
    session_token: String,
    section: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<Table>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_table_read(&state, &session).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = lock_store(&conn_arc)?;
    let store = Store::new(&db_guard);
    let tables = store.list_tables(section.as_deref())?;
    Ok(tables)
}

/// Get one table resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn get_table_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<Table>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_table_read(&state, &session).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = lock_store(&conn_arc)?;
    let store = Store::new(&db_guard);
    let table = store.get_table(&id)?;
    Ok(table)
}

// ── Scoped writes (T8: session-derived identity, F-017 parity) ────────
//
// All six scoped writes below declared a required `user_id: String` and gated on
// `require_permission_for_user(&store, &user_id, TABLES_*)`, while every wrapper
// in `ui/src/api/tables.ts` sends only `{ sessionToken, … }` — `create_table_scoped`
// `{sessionToken, table}`, `update_table_scoped` `{sessionToken, table}`,
// `delete_table_scoped` `{sessionToken, id}`, `update_table_status_scoped`
// `{sessionToken, id, status}`, `assign_table_order_scoped`
// `{sessionToken, tableId, saleId}`, `release_table_scoped` `{sessionToken, tableId}`.
// Tauri camelCase-converts outer argument names and passes nothing else, so the
// missing key was a hard rejection (`tauri-2.11.3/src/ipc/command.rs:100`)
// comment-citation: allow: vendored Tauri macro source, resolved in the cargo registry
// before any body ran — the whole table-management write surface was dead on
// this shell, the third occurrence after settings (T4-1) and terminals (T7-2).
// The actor now comes from the session, matching `kasirmu_bridge::tables`, whose
// twins never took a caller-named id (`crates/kasirmu-bridge/src/tables.rs:99` resolves
// the session and calls `require_session_permission(&session, TABLES_CREATE)`),
// and the check is awaited before the store lock rather than inside it.
//
// The six unscoped variants that used to sit above took a caller-named `user_id`
// and were registered in neither shell (see T7-4 for the same dead surface in
// terminals). They are now deleted rather than merely left alone, which is the
// stronger form of the same conclusion: the caller-named-actor door cannot be
// re-opened through a function that no longer exists. Recovered 2026-09-16 in the
// T19 thinning, which is also why `require_permission_for_user` is no longer
// imported here -- other modules still gate on it, this one no longer can.

/// Create a table resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn create_table_scoped(
    session_token: String,
    // Named `table`, as the desktop's identical command names it (and as this file's own
    // `update_table_scoped` names its parameter below), because the parameter name IS the payload
    // key Tauri looks for: `ui/src/api/tables.ts` sends `{ sessionToken, table }`, so this shell
    // rejected every create-table call its twin accepted. The local that held the created row used
    // to be `table`, which is why the rename reaches line 89 too. Found by the arg-shape leg (T34).
    table: Table,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::TABLES_CREATE)
        .await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = lock_store(&conn_arc)?;
    let store = Store::new(&db_guard);
    let created = store.create_table(&table)?;
    Ok(created)
}

/// Update a table resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn update_table_scoped(
    session_token: String,
    table: Table,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::TABLES_EDIT)
        .await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = lock_store(&conn_arc)?;
    let store = Store::new(&db_guard);
    let result = store.update_table(&table)?;
    Ok(result)
}

/// Delete a table resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn delete_table_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::TABLES_DELETE)
        .await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = lock_store(&conn_arc)?;
    let store = Store::new(&db_guard);
    store.delete_table(&id)?;
    Ok(())
}

/// Update a table status resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn update_table_status_scoped(
    session_token: String,
    id: String,
    status: String,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::TABLES_CLOSE)
        .await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = lock_store(&conn_arc)?;
    let store = Store::new(&db_guard);
    let table = store.update_table_status(&id, &status)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop releases the db lock
    publish_table_status_transition(&table);
    Ok(table)
}

/// Publish one committed table status transition to LAN peers.
///
/// Every door that moves a table's status or sale link goes
/// through here: the status door, assign (occupied, sale linked)
/// and release (cleaning, link cleared). Assign/release used to
/// skip the publish the desktop twin makes for all three, so a
/// tablet seating or freeing a table answered Ok while every peer
/// floor plan kept the old occupancy until the next discovery
/// snapshot. Callers drop the db guard first, like the status
/// door always did; a frame naming no peer row/sale publishes
/// nothing (`lan_uplink` judges the carried identities).
fn publish_table_status_transition(table: &Table) {
    if let Some(json) =
        crate::lan_uplink::table_status_uplink(table, chrono::Utc::now().to_rfc3339())
    {
        crate::send_lan_uplink(json);
    }
}

/// Gate a lease door on `tables:edit` and resolve this terminal's identity.
async fn lease_terminal_id(state: &AppState, session_token: &str) -> Result<String, AppError> {
    let session = state.resolve_session(session_token)?;
    require_permission_for_session(state, &session, kasirmu_core::permissions::TABLES_EDIT).await?;
    // Normalise like the LAN daemon does: the cache can hold a legacy
    // provisioning row verbatim after boot, and every peer's lease
    // tracker refuses a blank/padded terminal identity, so publishing
    // the cache as-is would broadcast a lease no peer accepts while
    // this door still answers Ok.
    Ok(
        crate::state::normalize_terminal_id(state.terminal_id.lock().await.clone())
            .unwrap_or_else(|| "local-terminal".to_string()),
    )
}

/// Table key each outstanding claim broadcast under, by terminal + tab.
/// Mobile has no lease tracker and the release door only carries the
/// tab id, so without this the release published the tab id as
/// `table_id` and no peer could match it to the claimed table (the
/// lease lingered to TTL, still raising conflicts). Process-global
/// like the LAN uplink itself; entries are consumed on release and
/// the map is bounded in `remember_lease_table`.
fn lease_table_keys() -> &'static Mutex<HashMap<String, String>> {
    static KEYS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    KEYS.get_or_init(Default::default)
}

/// Lock the lease key map, recovering a poisoned guard: entries are
/// whole strings written by single insert/remove steps, so a panic
/// under the guard cannot leave one half-written (desktop parity).
fn lock_lease_table_keys() -> MutexGuard<'static, HashMap<String, String>> {
    lease_table_keys().lock().unwrap_or_else(|poisoned| {
        tracing::warn!("lease key map poisoned; recovering guard");
        poisoned.into_inner()
    })
}

fn remember_lease_table(terminal_id: &str, tab_id: &str, table_id: &str) {
    let mut keys = lock_lease_table_keys();
    let key = format!("{terminal_id}\0{tab_id}");
    // Bound the map without forgetting every outstanding claim: a
    // forgotten key makes that tab's release publish the tab id
    // instead of the claimed table key, so the peer lease lingers
    // to TTL. A re-claim needs no eviction; a new claim at the
    // bound evicts a single entry.
    if keys.len() >= 512
        && !keys.contains_key(&key)
        && let Some(evicted) = keys.keys().next().cloned()
    {
        keys.remove(&evicted);
    }
    keys.insert(key, table_id.to_string());
}

fn take_lease_table(terminal_id: &str, tab_id: &str) -> Option<String> {
    lock_lease_table_keys().remove(&format!("{terminal_id}\0{tab_id}"))
}

/// Claim the cross-terminal edit lease for an open bill / tab. ADR #7.
///
/// Mobile tablets are peers on the LAN bridge: the claim is published as a
/// `LockAcquired` table-sync event so a desktop terminal raises its tab-conflict
/// warning. Without a LAN uplink the call is a no-op success (local-only use).
#[command]
#[specta::specta]
pub async fn claim_table_lease_scoped(
    session_token: String,
    tab_id: String,
    table_number: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let terminal_id = lease_terminal_id(&state, &session_token).await?;
    validate_identity("tab_id", &tab_id).map_err(|e| AppError::Invalid(e.to_string()))?;
    if let Some(table_number) = &table_number {
        validate_identity_exact("table_number", table_number)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
    }
    let (table_id, frame) = crate::lan_uplink::table_lease_claim_uplink(
        &tab_id,
        table_number.as_deref(),
        &terminal_id,
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    );
    remember_lease_table(&terminal_id, &tab_id, &table_id);
    if let Some(json) = frame {
        crate::send_lan_uplink(json);
    }
    Ok(())
}

/// Release the cross-terminal edit lease for an open bill / tab. ADR #7.
#[command]
#[specta::specta]
pub async fn release_table_lease_scoped(
    session_token: String,
    tab_id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let terminal_id = lease_terminal_id(&state, &session_token).await?;
    validate_identity("tab_id", &tab_id).map_err(|e| AppError::Invalid(e.to_string()))?;
    // Publish the key the claim broadcast under; the tab id alone
    // matches nothing on a peer when a table number was claimed.
    let table_id = take_lease_table(&terminal_id, &tab_id).unwrap_or(tab_id);
    if let Some(json) = crate::lan_uplink::table_lease_release_uplink(
        &table_id,
        &terminal_id,
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    ) {
        crate::send_lan_uplink(json);
    }
    Ok(())
}

/// Assign an order to a table, resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn assign_table_order_scoped(
    session_token: String,
    table_id: String,
    sale_id: String,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::TABLES_ASSIGN)
        .await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = lock_store(&conn_arc)?;
    let store = Store::new(&db_guard);
    let table = store.assign_table_order(&table_id, &sale_id)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop releases the db lock
    publish_table_status_transition(&table);
    Ok(table)
}

/// Release a table resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn release_table_scoped(
    session_token: String,
    table_id: String,
    state: State<'_, AppState>,
) -> Result<Table, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::TABLES_CLOSE)
        .await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = lock_store(&conn_arc)?;
    let store = Store::new(&db_guard);
    let table = store.release_table(&table_id)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop releases the db lock
    publish_table_status_transition(&table);
    Ok(table)
}

/// List sections resolved from a session token. ADR #7.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn list_sections_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<String>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_table_read(&state, &session).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = lock_store(&conn_arc)?;
    let store = Store::new(&db_guard);
    let sections = store.list_sections()?;
    Ok(sections)
}

#[cfg(test)]
#[path = "tables_tests.rs"]
mod tests;
