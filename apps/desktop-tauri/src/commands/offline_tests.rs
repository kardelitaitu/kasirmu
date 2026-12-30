//! Door-level tests for the desktop offline-queue shims (ported from the tablet).
//!
//! The bodies are pure delegates now, so what these prove is that each door
//! borrows the bridge context, resolves the session through SYNC_MANAGE and maps
//! the refusal back across IPC. The core-helper tests stay in this crate's store
//! module.

use super::*;

use kasirmu_core::migrations;
use kasirmu_test_support::tempdir;

// ── The doors themselves (round 14) ─────────────────────────────────
//
// In the tablet these bodies are native (four of them deliberately, because
// delegating would erase a gate-debt row); on the desktop all nine delegate, so
// what these cases prove is the session resolve, the SYNC_MANAGE grant, the
// store lock, the summary projection and the retry phases as the SHELL enters
// them. A shell that never enters a door cannot tell a broken body from a
// working one.

use std::sync::Arc;

use kasirmu_core::Store;
use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OFFLINE_TOKEN: &str = "tok-offline-shim";
const OFFLINE_VIEWER_TOKEN: &str = "tok-offline-viewer";

fn offline_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-offline', 'offline', 'hash', 'Offline Operator', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO roles (id, name, permissions, created_at, updated_at)
         VALUES ('role-offline-viewer', 'Offline Viewer', '[\"reports:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-offline-viewer', 'offline-viewer', 'hash', 'Viewer', 'role-offline-viewer', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let mut state = crate::state::AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let store_db = state.db_manager.open_store("default").unwrap();
        let db = store_db.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (OFFLINE_TOKEN, "user-offline", "role-owner"),
            (
                OFFLINE_VIEWER_TOKEN,
                "user-offline-viewer",
                "role-offline-viewer",
            ),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "terminal-1".to_string(),
                    "default".to_string(),
                    "default-store-pos".to_string(),
                    "store-pos".to_string(),
                    None,
                    0,
                ),
            );
        }
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

fn offline_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} failed: {error:?}"),
    }
}

fn enqueue_args(action: &str, payload: &str, priority: Option<&str>) -> EnqueueOfflineArgs {
    EnqueueOfflineArgs {
        action: action.into(),
        payload: payload.into(),
        tenant_id: Some("a-foreign-tenant".into()),
        priority: priority.map(Into::into),
    }
}

fn store_conn(state: &crate::state::AppState) -> Arc<std::sync::Mutex<rusqlite::Connection>> {
    state.db_manager.open_store("default").unwrap()
}

#[tokio::test]
async fn the_queue_doors_enqueue_list_and_summarise() {
    let (app, _dir) = offline_state();
    let state = app.state::<crate::state::AppState>();
    let token = OFFLINE_TOKEN.to_string();

    let blank_action =
        enqueue_offline_scoped(enqueue_args("", "{}", None), token.clone(), state.clone()).await;
    assert!(
        matches!(&blank_action, Err(AppError::Invalid(message)) if message.contains("action")),
        "a blank action must be named, got {blank_action:?}"
    );
    let blank_payload = enqueue_offline_scoped(
        enqueue_args("complete_sale", "", None),
        token.clone(),
        state.clone(),
    )
    .await;
    assert!(
        matches!(&blank_payload, Err(AppError::Invalid(message)) if message.contains("payload")),
        "a blank payload must be named, got {blank_payload:?}"
    );

    let critical = offline_ok(
        "enqueue critical",
        enqueue_offline_scoped(
            enqueue_args("complete_sale", "{\"sale\":1}", Some("critical")),
            token.clone(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(critical.action, "complete_sale");
    assert_eq!(critical.status, "pending");
    assert_eq!(
        critical.tenant_id, "default",
        "the staged tenant is always default"
    );
    assert_eq!(critical.priority, "critical");

    let normal = offline_ok(
        "enqueue normal",
        enqueue_offline_scoped(
            enqueue_args("void_sale", "{\"sale\":2}", None),
            token.clone(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(normal.priority, "normal", "a missing priority is Normal");

    let pending = offline_ok(
        "list_pending_offline_scoped",
        list_pending_offline_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(pending.len(), 2);
    let all = offline_ok(
        "list_all_offline_scoped",
        list_all_offline_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(all.len(), 2);
    let count = offline_ok(
        "pending_offline_count_scoped",
        pending_offline_count_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(count, 2);

    let summary = offline_ok(
        "offline_queue_status_summary_scoped",
        offline_queue_status_summary_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(summary.pending_count, 2);
    assert_eq!(summary.synced_count, 0);
    assert_eq!(summary.failed_count, 0);
    assert!(summary.oldest_pending_at.is_some());
}

#[tokio::test]
async fn deleting_and_requeueing_answer_from_the_store() {
    let (app, _dir) = offline_state();
    let state = app.state::<crate::state::AppState>();
    let token = OFFLINE_TOKEN.to_string();

    let first = offline_ok(
        "enqueue",
        enqueue_offline_scoped(
            enqueue_args("complete_sale", "{}", None),
            token.clone(),
            state.clone(),
        )
        .await,
    );

    offline_ok(
        "delete_offline_item_scoped",
        delete_offline_item_scoped(first.id.clone(), token.clone(), state.clone()).await,
    );
    let count_after = offline_ok(
        "count after delete",
        pending_offline_count_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(count_after, 0);

    let blank_id = delete_offline_item_scoped("  ".into(), token.clone(), state.clone()).await;
    assert!(matches!(blank_id, Err(AppError::Invalid(_))));
    // The store deletes by id and does not check the affected count, so removing
    // an id that is not there is a no-op rather than a refusal. Pinned as the
    // behaviour it is, not as the one this test first assumed.
    offline_ok(
        "delete an absent id",
        delete_offline_item_scoped("ghost-item".into(), token.clone(), state.clone()).await,
    );

    // A dead-lettered remote item is the only requeueable shape.
    {
        let conn = store_conn(&state);
        let db = conn.lock().unwrap();
        Store::new(&db)
            .record_remote_failure("remote-1", "complete_sale", "{}", "permanent", 1)
            .unwrap();
    }
    let failures = offline_ok(
        "list_remote_failures_scoped",
        list_remote_failures_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].item_id, "remote-1");
    assert!(failures[0].dead_lettered);

    offline_ok(
        "requeue_remote_failure_scoped",
        requeue_remote_failure_scoped(
            RequeueRemoteFailureArgs {
                item_id: "remote-1".into(),
            },
            token.clone(),
            state.clone(),
        )
        .await,
    );
    let emptied = offline_ok(
        "list_remote_failures_scoped after requeue",
        list_remote_failures_scoped(token.clone(), state.clone()).await,
    );
    assert!(emptied.is_empty());

    let non_dead = requeue_remote_failure_scoped(
        RequeueRemoteFailureArgs {
            item_id: "never-seen".into(),
        },
        token,
        state.clone(),
    )
    .await;
    assert!(
        non_dead.is_err(),
        "an item with no failure row cannot be requeued"
    );
}

#[tokio::test]
async fn a_retry_with_no_cloud_configuration_leaves_the_items_pending() {
    let (app, _dir) = offline_state();
    let state = app.state::<crate::state::AppState>();
    let token = OFFLINE_TOKEN.to_string();

    offline_ok(
        "enqueue",
        enqueue_offline_scoped(
            enqueue_args("complete_sale", "{\"sale\":3}", Some("low")),
            token.clone(),
            state.clone(),
        )
        .await,
    );

    let result = retry_offline_sync_scoped(token.clone(), state.clone()).await;
    assert!(
        matches!(&result, Err(AppError::Invalid(message)) if message.contains("Sync is not configured")),
        "an unconfigured store must refuse the retry, got {result:?}"
    );

    let count = offline_ok(
        "count after retry",
        pending_offline_count_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(count, 1, "the item must still be pending");
}

#[tokio::test]
async fn every_queue_door_refuses_a_session_without_sync_manage() {
    let (app, _dir) = offline_state();
    let state = app.state::<crate::state::AppState>();
    let viewer = OFFLINE_VIEWER_TOKEN.to_string();

    let no_enqueue = enqueue_offline_scoped(
        enqueue_args("complete_sale", "{}", None),
        viewer.clone(),
        state.clone(),
    )
    .await;
    assert!(matches!(no_enqueue, Err(AppError::PermissionDenied(_))));
    let no_pending = list_pending_offline_scoped(viewer.clone(), state.clone()).await;
    assert!(matches!(no_pending, Err(AppError::PermissionDenied(_))));
    let no_all = list_all_offline_scoped(viewer.clone(), state.clone()).await;
    assert!(matches!(no_all, Err(AppError::PermissionDenied(_))));
    // Count/summary gate any-of sales:process|settings:read|sync:manage
    // in the bridge; the viewer holds only reports:view, so both refuse.
    let summary = offline_queue_status_summary_scoped(viewer.clone(), state.clone()).await;
    assert!(matches!(summary, Err(AppError::PermissionDenied(_))));
    let no_count = pending_offline_count_scoped(viewer.clone(), state.clone()).await;
    assert!(matches!(no_count, Err(AppError::PermissionDenied(_))));
    let no_delete =
        delete_offline_item_scoped("item-1".into(), viewer.clone(), state.clone()).await;
    assert!(matches!(no_delete, Err(AppError::PermissionDenied(_))));
    let no_failures = list_remote_failures_scoped(viewer.clone(), state.clone()).await;
    assert!(matches!(no_failures, Err(AppError::PermissionDenied(_))));

    let invalid = list_all_offline_scoped("not-a-session".into(), state.clone()).await;
    assert!(matches!(invalid, Err(AppError::InvalidSession)));
}

/// The handwritten `list_remote_failures_scoped` door is the one offline
/// read whose gate lives in this shell rather than the bridge, and its rows
/// carry retained payloads. A holder trashed or deactivated after login
/// must not keep reading them on a live session: the door gate has to read
/// the live roster, not just the session's role snapshot.
#[tokio::test]
async fn list_remote_failures_refuses_a_trashed_or_deactivated_holder() {
    let (app, _dir) = offline_state();
    let state = app.state::<crate::state::AppState>();
    let token = OFFLINE_TOKEN.to_string();

    {
        let conn = store_conn(&state);
        let db = conn.lock().unwrap();
        Store::new(&db)
            .record_remote_failure("remote-trashed", "complete_sale", "{}", "permanent", 1)
            .unwrap();
    }

    // Live control: the owner reads the retained failure.
    let live = offline_ok(
        "list_remote_failures_scoped live",
        list_remote_failures_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].item_id, "remote-trashed");

    // Trashed after login (deleted_at set, is_active still 1) refuses.
    state
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = '2026-12-30T00:00:00.000Z' WHERE id = 'user-offline'",
            [],
        )
        .unwrap();
    let trashed = list_remote_failures_scoped(token.clone(), state.clone()).await;
    assert!(
        matches!(trashed, Err(AppError::PermissionDenied(_))),
        "a trashed-but-active holder must not list remote failures, got {trashed:?}"
    );

    // Deactivated (restored from trash, is_active = 0) also refuses.
    state
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = NULL, is_active = 0 WHERE id = 'user-offline'",
            [],
        )
        .unwrap();
    let deactivated = list_remote_failures_scoped(token.clone(), state.clone()).await;
    assert!(
        matches!(deactivated, Err(AppError::PermissionDenied(_))),
        "a deactivated holder must not list remote failures, got {deactivated:?}"
    );

    // Restored, the same holder reads again — the refusals above were the
    // roster state, not a broken store.
    state
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET is_active = 1 WHERE id = 'user-offline'",
            [],
        )
        .unwrap();
    let restored = offline_ok(
        "list_remote_failures_scoped restored",
        list_remote_failures_scoped(token, state.clone()).await,
    );
    assert_eq!(restored.len(), 1);
}
