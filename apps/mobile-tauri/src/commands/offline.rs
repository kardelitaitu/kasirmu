//! Offline queue commands.
//!
//! These commands allow the front-end to enqueue, list, and sync
//! transactions that were created while the network was unavailable.
//!
//! # ADR #49 status — re-measured 2026-12-28
//!
//! Only [`list_all_offline_scoped`] delegates to `kasirmu_bridge::offline`;
//! the other eight doors are tablet-native bodies. Every door is gated:
//! enqueue, list-pending, retry, delete, requeue and list-remote-failures
//! require `SYNC_MANAGE`; the count and summary reads accept any of
//! `SYNC_MANAGE` (queue-screen operators), `SALES_PROCESS` (the StatusBar
//! conflict badge every register session polls; Staff holds no
//! `settings:read`) or `SETTINGS_READ` (settings screens; Auditor holds
//! no `sales:process`). No preset except Owner holds `sync:manage`, so a
//! `SYNC_MANAGE`-only gate on the reads would break those callers, while
//! the any-of covers every non-empty preset.
//!
//! The native bodies stay native for the reasons their doc comments
//! record (enqueue's subscription-check divergence from the bridge twin,
//! retry's store-database phases, delete/requeue log text); gating the
//! reads paid their gate-debt rows rather than erasing them by delegation.

use tauri::{State, command};

use kasirmu_core::permissions;
use kasirmu_core::sync_client::{self, SyncAttemptResult, SyncConfig};
use kasirmu_core::{Store, SyncPriority};

use foundation::{validate_identity, validate_not_empty};

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;

// ── DTOs ──────────────────────────────────────────────────────────────

/// Offline queue item DTO for the front-end.
///
/// Re-exported from `kasirmu_bridge::offline` rather than declared here. The two
/// definitions were field-for-field identical, `#[serde(rename_all =
/// "camelCase")]` included, and `From<OfflineQueueItem>` crossed the boundary
/// with the struct — the orphan rule forbids a shell-side impl for a type this
/// crate does not own, so the conversion could not have stayed behind. Nothing
/// outside this module names the type.
pub use kasirmu_bridge::offline::OfflineQueueItemDto;
pub use kasirmu_bridge::offline::OfflineQueueSummaryDto;

/// Retained remote-application failure DTO for the front-end.
///
/// Re-exported from `kasirmu_bridge::offline` for the same reason
/// [`OfflineQueueItemDto`] is: the definitions were identical, and
/// `From<RemoteSyncFailure>` is an impl this crate cannot write for a type it
/// does not own. It exposes everything an operator needs to decide whether to
/// requeue a dead-lettered item (via `requeue_remote_failure_scoped`): the
/// remote item id, action, retained payload for inspection, attempt count, the
/// latest error, and the dead-letter flag.
pub use kasirmu_bridge::offline::RemoteSyncFailureDto;

/// Result of a sync retry attempt.
///
/// Re-exported from `kasirmu_bridge::offline`: the two definitions were identical,
/// and [`retry_offline_sync_scoped`] is refused, so this type is shared purely
/// to keep one field list rather than two.
pub use kasirmu_bridge::offline::SyncResult;

/// Arguments for enqueuing an offline transaction.
///
/// Re-exported from `kasirmu_bridge::offline`: the field lists were identical,
/// `#[serde(default)]` on `tenant_id` and `priority` included, so the
/// wire shape cannot drift between the shells.
pub use kasirmu_bridge::offline::EnqueueOfflineArgs;

// ── Commands ──────────────────────────────────────────────────────────

fn run_list_pending_offline(
    conn: &rusqlite::Connection,
) -> Result<Vec<OfflineQueueItemDto>, AppError> {
    let store = Store::new(conn);
    let items = store.list_pending_offline()?;
    let dtos: Vec<OfflineQueueItemDto> = items.into_iter().map(OfflineQueueItemDto::from).collect();
    Ok(dtos)
}

/// Arguments for `requeue_remote_failure_scoped`.
///
/// Re-exported from `kasirmu_bridge::offline`; the single-field definition was
/// identical on both sides.
pub use kasirmu_bridge::offline::RequeueRemoteFailureArgs;

/// Execute the requeue against a connection, extracted so the command
/// boundary is unit-testable without a Tauri runtime.
fn run_requeue_remote_failure(conn: &rusqlite::Connection, item_id: &str) -> Result<(), AppError> {
    let store = Store::new(conn);
    store.requeue_remote_failure(item_id)?;
    Ok(())
}

/// Execute the listing against a connection, extracted so the command
/// boundary is unit-testable without a Tauri runtime.
fn run_list_remote_failures(
    conn: &rusqlite::Connection,
) -> Result<Vec<RemoteSyncFailureDto>, AppError> {
    let store = Store::new(conn);
    let failures = store.list_remote_failures()?;
    Ok(failures
        .into_iter()
        .map(RemoteSyncFailureDto::from)
        .collect())
}

/// Any-of gate for the queue count/summary reads; see the module header
/// for why no single key covers every legitimate caller.
async fn require_queue_read_permission(
    state: &AppState,
    session: &kasirmu_core::session::SessionContext,
) -> Result<(), AppError> {
    for key in [permissions::SALES_PROCESS, permissions::SETTINGS_READ] {
        if require_permission_for_session(state, session, key)
            .await
            .is_ok()
        {
            return Ok(());
        }
    }
    // Last, so a refusal names the queue operators' own key.
    require_permission_for_session(state, session, permissions::SYNC_MANAGE).await
}

/// Manually enqueue a transaction for later sync resolved from a session token. ADR #7.
///
/// Requires `SYNC_MANAGE`. Tablet-native rather than delegated: the bridge
/// twin also loads the tenant subscription and enforces POS-writable
/// before queueing, which this shell has never done — whether an
/// offline-first tablet should verify a cloud subscription before
/// queueing a sale it cannot yet send is an owner ruling, not an
/// extraction.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn enqueue_offline_scoped(
    session_token: String,
    args: EnqueueOfflineArgs,
    state: State<'_, AppState>,
) -> Result<OfflineQueueItemDto, AppError> {
    validate_not_empty("action", &args.action).map_err(|e| AppError::Invalid(e.to_string()))?;
    validate_not_empty("payload", &args.payload).map_err(|e| AppError::Invalid(e.to_string()))?;

    // OFF-09 priority tier at the command boundary: a missing priority
    // falls back to Normal (never escalated from a stale front-end).
    // args.tenant_id is caller-supplied identity and is IGNORED — the
    // staged tenant is always "default", mirroring the bridge twin; a
    // caller must not file queue work under another tenant.
    let tenant_id = "default";
    let priority = args
        .priority
        .as_deref()
        .map_or(SyncPriority::Normal, SyncPriority::from_str_lenient);

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    let (_session, conn_arc) = state.resolve_scope(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    let item = store.enqueue_offline_scoped(&args.action, &args.payload, tenant_id, priority)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop releases the db lock

    tracing::info!(id = %item.id, action = %item.action, tenant_id, "offline transaction enqueued");
    Ok(item.into())
}

/// List all pending (unsynced) offline queue items, oldest first resolved from a session token. ADR #7.
///
/// Requires `SYNC_MANAGE`, like its queue-mutating neighbours.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn list_pending_offline_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<OfflineQueueItemDto>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    let (_session, conn_arc) = state.resolve_scope(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    run_list_pending_offline(&db_guard)
}

/// List all offline queue items (most recent first) resolved from a session token. ADR #7.
///
/// # ADR #49 — ported 2026-09-16
///
/// Delegates to [`kasirmu_bridge::offline::list_all_offline_scoped`]. The bodies were
/// statement-identical and the gate matches in kind and order (`resolve_scope` →
/// `SYNC_MANAGE` → store lock), so this is a whole-body move. Because the door
/// names a permission it is already `Gated`, which is what makes the delegation
/// ledger-neutral — the only door in this module where both filters agree.
#[command]
#[specta::specta]
pub async fn list_all_offline_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<OfflineQueueItemDto>, AppError> {
    let ctx = state.bridge_ctx();
    kasirmu_bridge::offline::list_all_offline_scoped(&ctx, &session_token)
        .await
        .map_err(Into::into)
}

/// Get the count of pending offline items resolved from a session token. ADR #7.
///
/// Any-of gated on `SYNC_MANAGE`|`SALES_PROCESS`|`SETTINGS_READ`
/// (`require_queue_read_permission`): the offline-queue screen and the
/// updater safety gate read it from settings/register sessions that do
/// not hold `sync:manage`.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn pending_offline_count_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<i64, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_queue_read_permission(&state, &session).await?;
    let (_session, conn_arc) = state.resolve_scope(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let count = Store::new(&db_guard).pending_offline_count()?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop releases the db lock
    Ok(count)
}

/// Get a summary of the offline queue status (scoped).
///
/// The tablet shell never registered this command, so the offline-queue
/// screen's read failed with "Command offline_queue_status_summary_scoped
/// not found" twice per visit and the section rendered its empty state —
/// measured by the device walk's IPC recorder. Tablet-native, like its
/// neighbours here: it reads the STORE database, any-of gated on
/// `SYNC_MANAGE`|`SALES_PROCESS`|`SETTINGS_READ`
/// (`require_queue_read_permission`) because the StatusBar polls it for
/// every register session.
#[command]
#[specta::specta]
pub async fn offline_queue_status_summary_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<OfflineQueueSummaryDto, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_queue_read_permission(&state, &session).await?;
    let (_session, conn_arc) = state.resolve_scope(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db_guard);
    let summary = store.offline_queue_status_summary()?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(OfflineQueueSummaryDto {
        pending_count: summary.pending_count,
        synced_count: summary.synced_count,
        failed_count: summary.failed_count,
        conflict_count: summary.conflict_count,
        last_synced_at: summary.last_synced_at,
        oldest_pending_at: summary.oldest_pending_at,
    })
}

/// Attempt to sync all pending offline items through the real cloud sync resolved from a session token. ADR #7.
///
/// # ADR #49 NOT APPLIED, deliberately — the body stays tablet-native
///
/// **Its twin is `kasirmu_bridge::offline::retry_offline_sync_scoped`
/// (`crates/kasirmu-bridge/src/offline.rs`), which the desktop command
/// (`apps/desktop-tauri/src/commands/offline.rs`) delegates to.** The two bodies are
/// one operation implemented twice, and the ordering half — which is now the shared
/// `kasirmu_core::offline::order_for_push` on both sides — is pinned by
/// `offline_tests::retry_offline_sync_scoped_pushes_critical_before_an_earlier_low_item`.
///
/// Refused 2026-09-16 on the storage source, which was the one real difference.
/// **That divergence is FIXED (C59): Phase 3 now writes the STORE database.** The
/// delegation is still not made: this body is already gated on
/// `SYNC_MANAGE` through the shell's own `require_permission_for_session`,
/// so delegating would be a body move with no gate-debt row left to pay.
///
/// # The live bug this body carried
///
/// Phase 1 reads the pending rows from the STORE database (`state.resolve_scope` →
/// `db_manager.open_store` → `<data_dir>/store-<id>.sqlite`). Phase 3 then locked
/// `state.db` — the **global identity** database (`<app_data_dir>/kasir.db`,
/// `AppState::new` → `resolve_db_path`) — and handed that to `apply_sync_outcomes` /
/// `mark_all_failed`. Those store-row ids do not exist in the global file, so
/// `mark_offline_synced` returned `CoreError::NotFound`
/// (`crates/kasirmu-core/src/db/offline.rs:643-666`) and the `?` inside
/// `apply_sync_outcomes` aborted the command *after* Phase 2 had already pushed the
/// items to the server. The store's rows therefore stayed `pending` and every retry
/// re-sent them — a permanent, silent duplicate-push loop. Recorded open at
/// `docs/records/findings/audit-open-findings.md:1640-1650`; closed here.
///
/// Phase 3 re-resolves the STORE scope, which is the same shape this shell's
/// `sync_run_scoped` uses and the bridge twin uses.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn retry_offline_sync_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<SyncResult, AppError> {
    // Phase 1: Read pending items and config from DB (brief lock).
    let (pending_items, config_opt) = {
        let session = state.resolve_session(&session_token)?;
        require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
        let conn_arc = state.resolve_store(&session_token)?;
        let db_guard = conn_arc
            .lock()
            .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
        let db = &*db_guard;
        let store = Store::new(&db);
        let pending = store.list_pending_offline_for_push_bounded(
            kasirmu_core::offline::DEFAULT_MAX_OUTBOX_BATCH_ITEMS,
        )?;
        let config = SyncConfig::from_settings(&store)?;
        (pending, config)
    };

    let total_count = pending_items.len() as i64;
    let config = match config_opt {
        Some(c) => c,
        None => {
            // SYNC-04: never fabricate a successful retry when sync is
            // unconfigured — surface the error so the UI catch handler
            // shows the honest failure and the items stay pending.
            return Err(AppError::Invalid(
                "Sync is not configured or disabled — items remain pending".into(),
            ));
        }
    };

    if pending_items.is_empty() {
        return Ok(SyncResult {
            synced_count: 0,
            failed_count: 0,
            total_count: 0,
            plan_required: false,
        });
    }

    // C49: critical-before-normal ordering, through the ONE shared rule
    // (`kasirmu_core::offline::order_for_push`). `Store::list_pending_offline`
    // returns created_at ASC, so without this a Critical item queued behind a
    // bulk one waits a whole cycle. The shared key is total — priority, then
    // created_at, then the UUID v7 id — so same-millisecond items do not fall
    // back to SQLite's unspecified row order.
    //
    // Sorted ONCE, before the push: Phase 3 below reuses this same vector, so
    // the server's index-aligned outcome list still lines up.
    let mut pending_items = pending_items;
    kasirmu_core::offline::order_for_push(&mut pending_items);

    // Phase 2: Async HTTP push (no DB lock held).
    let outcomes = sync_client::send_items_to_server(&config, &pending_items).await;

    // Phase 3: Write outcomes back to the SAME store database the pending items
    // were read from (brief lock, re-resolved after the HTTP await).
    //
    // C59: this used to lock `state.db` — the GLOBAL identity connection
    // (`<app_data_dir>/kasir.db`) — so the marks landed on a different file's
    // `offline_queue` than the rows Phase 1 read. Those ids do not exist there, so
    // `mark_offline_synced` returned `CoreError::NotFound` and the `?` inside
    // `apply_sync_outcomes` aborted the command AFTER the push had already reached
    // the server: the store's rows stayed `pending` and every retry re-sent them —
    // a permanent duplicate-push loop. Re-resolve the scope here rather than
    // carrying the Phase 1 guard across the `send_items_to_server` await (the store
    // manager's std::sync::Mutex guard is not `Send`). Same shape as this shell's
    // `sync_run_scoped` and as `kasirmu_bridge::offline::retry_offline_sync_scoped`.
    let (_session, conn_arc) = state.resolve_scope(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    let db = &*db_guard;
    let store = Store::new(&db);
    let attempt = match outcomes {
        Ok(outcomes) => sync_client::apply_sync_outcomes(&store, &pending_items, &outcomes)?,
        // ADR sync-plan-gating: a free tenant is gated, not broken. Do NOT
        // mark the items failed — they stay `pending` and sync automatically
        // once the tenant upgrades.
        Err(sync_client::SyncHttpError::PlanRequired) => SyncAttemptResult {
            synced: 0,
            failed: 0,
            error: Some("cloud sync requires a paid plan".into()),
            plan_required: true,
        },
        // A batch the server never saw is retried, not condemned: `failed` is
        // terminal for a push item. See `sync_client::undelivered_batch`.
        Err(e) => sync_client::undelivered_batch(&e),
    };

    Ok(SyncResult {
        synced_count: attempt.synced as i64,
        failed_count: attempt.failed as i64,
        total_count,
        plan_required: attempt.plan_required,
    })
}

/// Delete a processed offline queue item resolved from a session token. ADR #7.
///
/// # ADR #49 NOT APPLIED, deliberately — the log line is the only obstacle
///
/// Refused 2026-09-16. The body is otherwise statement-identical to
/// [`kasirmu_bridge::offline::delete_offline_item_scoped`]: same gate
/// (`SYNC_MANAGE`), same order, same SQL. The one delta is the log text — this
/// shell logs `"offline queue item deleted"` (line 491 here) where the bridge logs
/// `"offline queue item deleted (scoped)"`
/// (`crates/kasirmu-bridge/src/offline.rs:429`). §4 pins log text byte-identical, and
/// the `resolve_boot_store` refusal set that precedent.
///
/// This is a **decision rather than work**: reconcile the `(scoped)` suffix on
/// one side and the door becomes a whole-body move with nothing left to rewrite.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn delete_offline_item_scoped(
    session_token: String,
    id: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    validate_identity("id", &id).map_err(|e| AppError::Invalid(e.to_string()))?;

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    Store::new(&db_guard).delete_offline_item(&id)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop releases the db lock

    tracing::info!(id, "offline queue item deleted");
    Ok(())
}

/// Requeue a dead-lettered remote item so the next sync cycle retries it resolved from a session token. ADR #7.
///
/// # ADR #49 NOT APPLIED, deliberately — the log line is the only obstacle
///
/// Refused 2026-09-16 on the same ground as [`delete_offline_item_scoped`]. The
/// SQL is already shared — this door calls `run_requeue_remote_failure`, the
/// bridge's own helper — and the gate matches, so nothing but the log text
/// differs: `"dead-lettered remote item requeued for sync retry"` here (line 520)
/// against `"dead-lettered remote item requeued (scoped)"` in the twin
/// (`crates/kasirmu-bridge/src/offline.rs:451`). §4 pins log text byte-identical.
#[allow(clippy::needless_borrow, dropping_references)]
#[command]
#[specta::specta]
pub async fn requeue_remote_failure_scoped(
    session_token: String,
    args: RequeueRemoteFailureArgs,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    validate_identity("itemId", &args.item_id).map_err(|e| AppError::Invalid(e.to_string()))?;

    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    run_requeue_remote_failure(&db_guard, &args.item_id)?;
    drop(db_guard); // skipcq: RS-E1011 -- not a Copy type; early drop releases the db lock

    tracing::info!(item_id = %args.item_id, "dead-lettered remote item requeued for sync retry");
    Ok(())
}

/// List retained remote-application failures (dead-letter discovery) resolved from a session token. ADR #7.
///
/// Requires `SYNC_MANAGE` — a manager-only view.
#[command]
#[specta::specta]
pub async fn list_remote_failures_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<Vec<RemoteSyncFailureDto>, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SYNC_MANAGE).await?;
    let conn_arc = state.resolve_store(&session_token)?;
    let db_guard = conn_arc
        .lock()
        .map_err(|e| AppError::Internal(format!("store db lock: {e}")))?;
    run_list_remote_failures(&db_guard)
}

#[cfg(test)]
#[path = "offline_tests.rs"]
mod tests;
