//! Restaurant table and section command bodies.
//!
//! Wave F: extracted byte-for-byte from
//! `apps/desktop-tauri/src/commands/tables.rs`. Only the mechanical
//! `state.*` → `ctx.*` receiver swaps and `AppError::` → `BridgeError::`
//! renames were applied; gate kinds on writes, lock order and count,
//! and all error strings are unchanged. The three floor-plan reads
//! gate on `sales:process` or `sales:view` (slice A) — a valid
//! session alone no longer reads the floor plan.

use kasirmu_core::Table;
use kasirmu_core::db::Store;
use kasirmu_core::permissions;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// List tables for the store resolved from a session token. ADR #7.
pub async fn list_tables_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    section: Option<String>,
) -> Result<Vec<Table>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    if ctx
        .require_session_permission(&session, permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, permissions::SALES_VIEW)
            .await?;
    }
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let tables = store.list_tables(section.as_deref())?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(tables)
}

/// Get a table from the store resolved from a session token. ADR #7.
pub async fn get_table_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<Option<Table>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    if ctx
        .require_session_permission(&session, permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, permissions::SALES_VIEW)
            .await?;
    }
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let table = store.get_table(id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(table)
}

/// List sections for the store resolved from a session token. ADR #7.
pub async fn list_sections_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<String>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    if ctx
        .require_session_permission(&session, permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, permissions::SALES_VIEW)
            .await?;
    }
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let sections = store.list_sections()?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(sections)
}

/// Create a table in the store resolved from a session token. ADR #7.
pub async fn create_table_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    table: Table,
) -> Result<Table, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::TABLES_CREATE)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let result = store.create_table(&table)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    emit_table_status_changed(ctx, &result);
    Ok(result)
}

/// Update a table in the store resolved from a session token. ADR #7.
pub async fn update_table_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    table: Table,
) -> Result<Table, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::TABLES_EDIT)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let result = store.update_table(&table)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    emit_table_status_changed(ctx, &result);
    Ok(result)
}

/// Delete a table in the store resolved from a session token. ADR #7.
pub async fn delete_table_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::TABLES_DELETE)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    store.delete_table(id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    if let Some(emitter) = &ctx.emitter {
        emitter.emit("tables:deleted", serde_json::json!({ "id": id }));
    }
    Ok(())
}

/// Update a table's status in the store resolved from a session token. ADR #7.
pub async fn update_table_status_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
    status: &str,
) -> Result<Table, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::TABLES_CLOSE)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let table = store.update_table_status(id, status)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    emit_table_status_changed(ctx, &table);
    Ok(table)
}

/// Assign an order to a table in the store resolved from a session token. ADR #7.
pub async fn assign_table_order_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    table_id: &str,
    sale_id: &str,
) -> Result<Table, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::TABLES_ASSIGN)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let table = store.assign_table_order(table_id, sale_id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    emit_table_status_changed(ctx, &table);
    Ok(table)
}

/// Release a table in the store resolved from a session token. ADR #7.
pub async fn release_table_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    table_id: &str,
) -> Result<Table, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::TABLES_CLOSE)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let table = store.release_table(table_id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    emit_table_status_changed(ctx, &table);
    Ok(table)
}

fn emit_table_status_changed(ctx: &BridgeCtx<'_>, table: &Table) {
    if let Some(emitter) = &ctx.emitter
        && let Ok(val) = serde_json::to_value(table)
    {
        emitter.emit("tables:status-changed", val);
    }
}

// ── LAN table-sync publish + cross-terminal edit leases ─────────────
//
// Extracted from the desktop shell's `commands/tables.rs` (the last
// hand-written bodies in that file) so the desktop command tree stays
// under its shell-size ceiling without a raise. The lease tracker is
// passed in by the shell: `BridgeCtx` does not carry it (the tablet
// keeps no tracker and broadcasts over its LAN uplink instead), while
// the session, the terminal identity and the kernel bus all come from
// the context, exactly as the shell bodies read them from `AppState`.

/// Publish one Table sync event on the kernel bus, best-effort.
pub async fn publish_table_sync(ctx: &BridgeCtx<'_>, table: &Table) {
    let kernel = ctx.kernel.lock().await;
    let bus = kernel.event_bus();
    let event = kasirmu_lan::TableSyncEvent::StatusChanged(kasirmu_lan::TableStatusChanged {
        table: table.clone(),
        occurred_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    });
    if let Err(e) = bus.publish(&event) {
        tracing::warn!(error = %e, "table.sync publish failed");
    }
}

/// Resolve the human label for this terminal (falling back to `"terminal"`).
async fn local_terminal_label(ctx: &BridgeCtx<'_>) -> String {
    // Normalise the cached identity like the LAN daemon and tablet lease
    // doors: the cache can hold a legacy provisioning row verbatim, and
    // the lease tracker (like every peer) refuses blank/padded identity.
    foundation::identity::trimmed_identity(ctx.terminal_id.lock().await.clone())
        .unwrap_or_else(|| "terminal".to_string())
}

async fn local_terminal_id(ctx: &BridgeCtx<'_>) -> String {
    foundation::identity::trimmed_identity(ctx.terminal_id.lock().await.clone())
        .unwrap_or_else(|| "local-terminal".to_string())
}

/// Current epoch time in milliseconds (the lease tracker's clock).
#[must_use]
pub fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Publish one table-sync event on the kernel bus, best-effort.
async fn publish_table_lease_event(ctx: &BridgeCtx<'_>, event: &kasirmu_lan::TableSyncEvent) {
    let kernel = ctx.kernel.lock().await;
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
pub async fn claim_table_lease_scoped(
    ctx: &BridgeCtx<'_>,
    tracker: &std::sync::RwLock<kasirmu_lan::TableLeaseTracker>,
    session_token: &str,
    tab_id: String,
    table_number: Option<String>,
) -> Result<(), BridgeError> {
    // DESKTOP-TABLE-LEASE-UNGATED-01: the gate here used to be a call to
    // the floor-plan list read, which proves the token is a live session
    // and opens the store, and asks nobody whether the caller may HOLD a
    // lease. The write twin is gated on the assign key and the tablet's
    // same door requires the edit key, so a cashier could squat a tab for
    // the full 300_000 ms TTL and every peer terminal would refuse it as
    // "being edited". A lease is opened for EDITING, which is what the
    // edit key names.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::TABLES_EDIT)
        .await?;
    foundation::validate_identity("tab_id", &tab_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    if let Some(table_number) = &table_number {
        foundation::validate_identity_exact("table_number", table_number)
            .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    }

    let terminal_id = local_terminal_id(ctx).await;
    let terminal_label = local_terminal_label(ctx).await;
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
        let mut tracker = tracker.write().unwrap_or_else(|p| {
            tracing::warn!("table lease tracker poisoned; recovering guard to claim");
            p.into_inner()
        });
        tracker.try_acquire(lock.clone(), now_ms)
    };
    if let Err(current) = granted {
        return Err(BridgeError::Invalid(format!(
            "tab is being edited by {}",
            current.terminal_id
        )));
    }
    let event = kasirmu_lan::TableSyncEvent::LockAcquired(lock);
    publish_table_lease_event(ctx, &event).await;
    Ok(())
}

/// Release the cross-terminal edit lease for an open bill / tab. ADR #7.
pub async fn release_table_lease_scoped(
    ctx: &BridgeCtx<'_>,
    tracker: &std::sync::RwLock<kasirmu_lan::TableLeaseTracker>,
    session_token: &str,
    tab_id: String,
) -> Result<(), BridgeError> {
    // DESKTOP-TABLE-LEASE-UNGATED-01, release half: this door cleared ANY
    // held lease and broadcast `LockReleased` to every peer, with the same
    // ungated read as its gate. A low-privilege session could cancel a
    // manager's tab-conflict warning — the warning that stops two waiters
    // overwriting one bill. Same edit gate as the claim and as the tablet
    // door.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::TABLES_EDIT)
        .await?;
    foundation::validate_identity("tab_id", &tab_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let terminal_id = local_terminal_id(ctx).await;
    // A claim is keyed by the table id while release only carries the cart id
    // (`tab_id`), so resolve the lease by either key before removing it —
    // otherwise a release leaves a phantom conflict behind until TTL expiry.
    // Recover a poisoned guard here too: falling back to the cart id as
    // the key published a LockReleased no peer could match to the table,
    // and skipping the write below left the lease in place until TTL.
    let held_table_id = tracker
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .active_leases(now_epoch_ms())
        .into_iter()
        .find(|l| l.table_id == tab_id || l.held_cart_id.as_deref() == Some(tab_id.as_str()))
        .map(|l| l.table_id)
        .unwrap_or_else(|| tab_id.clone());
    let released = kasirmu_lan::TableLockReleased {
        table_id: held_table_id,
        terminal_id: terminal_id.clone(),
        released_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    };
    {
        let mut tracker = tracker.write().unwrap_or_else(|p| {
            tracing::warn!("table lease tracker poisoned; recovering guard to release");
            p.into_inner()
        });
        tracker.release(&released);
    }
    let event = kasirmu_lan::TableSyncEvent::LockReleased(released);
    publish_table_lease_event(ctx, &event).await;
    Ok(())
}

#[cfg(test)]
#[path = "tables_tests.rs"]
mod tables_tests;
