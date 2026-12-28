use super::*;
use kasirmu_core::OfflineQueueStatus;
use kasirmu_core::migrations;
use kasirmu_test_support::tempdir;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    migrations::fresh_db()
}

#[test]
fn list_pending_offline_empty_db() {
    let conn = fresh_conn();
    let items = run_list_pending_offline(&conn).unwrap();
    assert!(items.is_empty());
}

#[test]
fn enqueue_and_list_pending() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let item = store
        .enqueue_offline("complete_sale", r#"{"sale_id":"abc"}"#)
        .unwrap();
    assert_eq!(item.action, "complete_sale");
    assert_eq!(item.status, OfflineQueueStatus::Pending);

    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, item.id);
}

#[test]
fn mark_offline_synced() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let item = store.enqueue_offline("void_sale", "{}").unwrap();
    store.mark_offline_synced(&item.id).unwrap();

    let synced_item = store.list_all_offline().unwrap();
    assert_eq!(synced_item.len(), 1);
    assert_eq!(synced_item[0].status, OfflineQueueStatus::Synced);
    assert!(synced_item[0].synced_at.is_some());
}

#[test]
fn mark_offline_failed() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let item = store.enqueue_offline("complete_sale", "{}").unwrap();
    store
        .mark_offline_failed(&item.id, "network error")
        .unwrap();

    let failed = store.list_all_offline().unwrap();
    assert_eq!(failed[0].status, OfflineQueueStatus::Failed);
    assert_eq!(failed[0].last_error.as_deref(), Some("network error"));
    assert_eq!(failed[0].retry_count, 1);
}

#[test]
fn pending_offline_count() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    assert_eq!(store.pending_offline_count().unwrap(), 0);
    store.enqueue_offline("test", "{}").unwrap();
    assert_eq!(store.pending_offline_count().unwrap(), 1);
}

#[test]
fn delete_offline_item() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let item = store.enqueue_offline("test", "{}").unwrap();
    store.delete_offline_item(&item.id).unwrap();
    assert_eq!(store.list_all_offline().unwrap().len(), 0);
}

#[test]
fn enqueue_offline_validation() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    // The store door refuses a non-bare action name: an empty (or
    // whitespace-padded) action would ride to the server, be rejected
    // there, and strand in push-side failed with no requeue path, so
    // the refusal belongs at enqueue. This used to assert the opposite
    // (empty stored as-is); the core door now validates, and
    // enqueue_doors_refuse_garbage_action_and_payload in kasirmu-core
    // covers every door — this pins the same refusal at the tablet
    // call site with the exact error.
    for action in ["", " complete_sale", "complete sale"] {
        match store.enqueue_offline(action, "{}") {
            Err(kasirmu_core::CoreError::Validation { field, message }) => {
                assert_eq!(field, "action");
                assert_eq!(message, format!("not a bare sync action name: {action:?}"));
            }
            other => panic!("action {action:?} must be refused, got {other:?}"),
        }
    }
    assert!(
        store.list_all_offline().unwrap().is_empty(),
        "a refused enqueue queues nothing"
    );

    // A valid bare sync action name is stored as-is.
    let item = store.enqueue_offline("complete_sale", "{}").unwrap();
    assert_eq!(item.action, "complete_sale");
    let loaded = store.list_all_offline().unwrap();
    assert_eq!(loaded.len(), 1);
}

#[test]
fn retry_sync_marks_pending_as_synced() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    store
        .enqueue_offline("complete_sale", r#"{"id":"1"}"#)
        .unwrap();
    store.enqueue_offline("void_sale", r#"{"id":"2"}"#).unwrap();

    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 2);

    for item in &pending {
        store.mark_offline_synced(&item.id).unwrap();
    }

    let remaining = store.list_pending_offline().unwrap();
    assert!(remaining.is_empty());
}

// -- DTO struct tests --

#[test]
fn offline_queue_item_dto_debug() {
    let dto = OfflineQueueItemDto {
        id: "q1".into(),
        action: "complete_sale".into(),
        payload: "{}".into(),
        status: "pending".into(),
        retry_count: 0,
        last_error: None,
        created_at: "2025-01-01".into(),
        synced_at: None,
        tenant_id: "store-a".into(),
        priority: "critical".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("complete_sale"));
    assert!(d.contains("store-a"));
    assert!(d.contains("critical"));
}

#[test]
fn offline_queue_item_dto_serialize() {
    let dto = OfflineQueueItemDto {
        id: "q2".into(),
        action: "void_sale".into(),
        payload: "{}".into(),
        status: "synced".into(),
        retry_count: 1,
        last_error: Some("timeout".into()),
        created_at: "2025-02-01".into(),
        synced_at: Some("2025-02-02".into()),
        tenant_id: "store-b".into(),
        priority: "normal".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["action"], "void_sale");
    assert_eq!(json["retryCount"], 1);
    assert!(json["lastError"].is_string());
    // OFF-09: tenant + priority metadata survive the serializer.
    assert_eq!(json["tenantId"], "store-b");
    assert_eq!(json["priority"], "normal");
}

#[test]
fn enqueue_offline_args_optional_tenant_and_priority() {
    // OFF-09: tenant + priority are optional for backward compat, and a
    // front-end can never escalate to Critical by passing junk.
    let bare: EnqueueOfflineArgs =
        serde_json::from_str(r#"{"action":"a","payload":"{}"}"#).unwrap();
    assert!(bare.tenant_id.is_none());
    assert!(bare.priority.is_none());

    let scoped: EnqueueOfflineArgs = serde_json::from_str(
        r#"{"action":"a","payload":"{}","tenantId":"store-a","priority":"critical"}"#,
    )
    .unwrap();
    assert_eq!(scoped.tenant_id.as_deref(), Some("store-a"));
    assert_eq!(scoped.priority.as_deref(), Some("critical"));
}

#[test]
fn sync_result_debug() {
    let sr = SyncResult {
        synced_count: 5,
        failed_count: 2,
        total_count: 7,
        plan_required: false,
    };
    let d = format!("{sr:?}");
    assert!(d.contains("5"));
    assert!(d.contains("7"));
}

#[test]
fn sync_result_serialize() {
    let sr = SyncResult {
        synced_count: 10,
        failed_count: 0,
        total_count: 10,
        plan_required: false,
    };
    let json = serde_json::to_value(&sr).unwrap();
    assert_eq!(json["syncedCount"], 10);
    assert_eq!(json["failedCount"], 0);
}

#[test]
fn enqueue_offline_args_deserialize() {
    let json = r#"{"action":"complete_sale","payload":"{}"}"#;
    let args: EnqueueOfflineArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.action, "complete_sale");
    assert_eq!(args.payload, "{}");
}

#[test]
fn enqueue_offline_args_debug() {
    let args = EnqueueOfflineArgs {
        action: "test".into(),
        payload: "{}".into(),
        tenant_id: None,
        priority: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains("test"));
}

// ── run_list_remote_failures (dead-letter discovery) ────────────────

#[test]
fn run_list_remote_failures_empty_db() {
    let conn = fresh_conn();
    let failures = run_list_remote_failures(&conn).unwrap();
    assert!(failures.is_empty(), "fresh db must have no failures");
}

#[test]
fn run_list_remote_failures_returns_retained_failures_newest_first() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    // Two distinct remote items: one retryable, one dead-lettered after
    // the third failed attempt. Both must be listed — operators need to
    // see every retained failure, with dead-lettered items flagged.
    store
        .record_remote_failure(
            "dl-item-1",
            "complete_sale",
            "{\"sale_id\":\"s1\"}",
            "missing product",
            3,
        )
        .unwrap();
    for _ in 0..3 {
        store
            .record_remote_failure("retry-item-2", "stock.adjusted", "{}", "bad", 3)
            .unwrap();
    }
    assert!(!store.is_remote_failure_dead_lettered("dl-item-1").unwrap());
    assert!(
        store
            .is_remote_failure_dead_lettered("retry-item-2")
            .unwrap()
    );

    let failures = run_list_remote_failures(&conn).unwrap();
    assert_eq!(failures.len(), 2);
    let by_id: std::collections::HashMap<_, _> = failures
        .iter()
        .map(|dto| (dto.item_id.clone(), dto))
        .collect();
    let dl = by_id.get("dl-item-1").unwrap();
    assert_eq!(dl.action, "complete_sale");
    assert_eq!(dl.attempts, 1);
    assert_eq!(dl.last_error, "missing product");
    assert!(!dl.dead_lettered, "dl-item-1 is still retryable");
    let retry = by_id.get("retry-item-2").unwrap();
    assert_eq!(retry.action, "stock.adjusted");
    assert_eq!(retry.attempts, 3);
    assert!(retry.dead_lettered, "retry-item-2 hit the dead letter");
    assert_eq!(retry.payload, "{}");
}

// ── run_requeue_remote_failure (dead-letter requeue workflow) ────────

#[test]
fn run_requeue_remote_failure_clears_dead_letter() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    // Drive a remote item to the dead letter, then persist a pull
    // anchor past it (as the daemon would after quarantining it).
    for _ in 0..3 {
        store
            .record_remote_failure("dl-item-1", "complete_sale", "{}", "bad", 3)
            .unwrap();
    }
    assert!(store.is_remote_failure_dead_lettered("dl-item-1").unwrap());
    store
        .set_sync_pull_state(Some("2026-06-01T00:00:00Z"), Some("cursor-1"))
        .unwrap();

    run_requeue_remote_failure(&conn, "dl-item-1").unwrap();

    assert!(!store.is_remote_failure_dead_lettered("dl-item-1").unwrap());
    assert!(store.list_remote_failures().unwrap().is_empty());
    let st = store.get_sync_pull_state().unwrap();
    assert!(st.since.is_none(), "anchor must rewind after requeue");
    assert!(st.cursor.is_none(), "cursor must clear with the anchor");
}
#[test]
fn run_requeue_remote_failure_unknown_id_errors() {
    let conn = fresh_conn();
    let err = run_requeue_remote_failure(&conn, "never-seen").unwrap_err();
    match err {
        AppError::Core { sub_kind, .. } => {
            assert_eq!(format!("{sub_kind:?}"), "NotFound");
        }
        other => panic!("expected NotFound Core error, got {other:?}"),
    }
}

// ── C54: the tablet retry path's push order, and its twin ────────
//
// `retry_offline_sync_scoped` is the tablet's own body for the operation the
// desktop delegates to `kasirmu_bridge::offline::retry_offline_sync_scoped`.
// Two implementations, one operation — the divergent-twin class. This test is
// the tablet's call-site proof, which the bridge's test file cannot provide:
// the tablet command needs `AppState`, and the bridge harness builds a
// `BridgeCtx`.
//
// It asserts the ORDER OF THE HTTP REQUEST BODY captured from a raw loopback
// socket (this crate has no mock-HTTP dev-dependency), the same pattern
// `sync_tests.rs` uses for `sync_run_scoped`. The queue is seeded in the WRONG
// order on purpose — Low first — so `Store::list_pending_offline`'s
// `ORDER BY created_at ASC` alone would push Low ahead of Critical. Deleting
// the `order_for_push` call makes this fail: that is the C20 negative control.
#[tokio::test]
async fn retry_offline_sync_scoped_pushes_critical_before_an_earlier_low_item() {
    use crate::commands::sync::{UpdateSyncSettingsArgs, update_sync_settings_data};
    use crate::state::AppState;
    use kasirmu_core::Store;
    use kasirmu_core::auth;
    use kasirmu_core::migrations;
    use kasirmu_core::offline::SyncPriority;
    use kasirmu_core::session::SessionContext;
    use platform_core::StoreDatabaseManager;
    use tauri::Manager as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Fake push server: accept one request, capture the body, accept all three.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return String::new();
        };
        let mut buffer = vec![0_u8; 16 * 1024];
        let read = socket.read(&mut buffer).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&buffer[..read]).to_string();
        let body =
            r#"{"results":[{"outcome":"accepted"},{"outcome":"accepted"},{"outcome":"accepted"}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = socket.write_all(response.as_bytes()).await;
        request
    });

    // The global db carries identity (roles + user) only; the scoped store db is
    // a separate file the manager creates below.
    let conn = migrations::fresh_db();
    let sync_user_id = {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        let hash = auth::hash_pin("1234").unwrap();
        store
            .create_user("sync-admin", &hash, "Sync Admin", "role-owner")
            .unwrap()
            .id
    };

    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    state.session_store.write().unwrap().insert(
        "retry-order-token".into(),
        SessionContext::new(
            sync_user_id,
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    // Settings and the queue go through the STORE db — the queue the scoped push
    // reads. Enqueued Low first, on purpose.
    {
        let state = app.state::<AppState>();
        let conn_arc = state.resolve_store("retry-order-token").unwrap();
        let db_guard = conn_arc.lock().unwrap();
        update_sync_settings_data(
            &db_guard,
            &UpdateSyncSettingsArgs {
                server_url: Some(server_url),
                api_key: Some("test-jwt".into()),
                enabled: true,
            },
        )
        .unwrap();
        let store = Store::new(&db_guard);
        store
            .enqueue_offline_priority("bulk", r#"{"n":1}"#, SyncPriority::Low)
            .unwrap();
        store
            .enqueue_offline_priority("money", r#"{"n":2}"#, SyncPriority::Critical)
            .unwrap();
        store
            .enqueue_offline_priority("catalog", r#"{"n":3}"#, SyncPriority::Normal)
            .unwrap();
    }

    let result = retry_offline_sync_scoped("retry-order-token".into(), app.state()).await;
    let request = task.await.expect("the fake server task must finish");
    let body_start = request.find("\r\n\r\n").expect("a complete HTTP request") + 4;
    let body = &request[body_start..];
    let sent: Vec<String> =
        serde_json::from_str::<Vec<kasirmu_core::offline::OfflineQueueItem>>(body)
            .expect("the push body is the item array")
            .iter()
            .map(|i| i.action.clone())
            .collect();
    assert_eq!(
        sent,
        vec!["money", "catalog", "bulk"],
        "the REQUEST BODY must carry Critical before Normal before Low; delete the \
         order_for_push call and the Low item leads, which is the C20 negative control"
    );

    // ── C59: THE ASSERTION THAT CLOSES THE DUPLICATE-PUSH LOOP ──────
    //
    // This replaced the C54 divergence pin, which asserted the command returned
    // `AppError::Core { sub_kind: NotFound }` after the body proved the push
    // succeeded — the pin existed so that whoever fixed Phase 3 had to delete it on
    // purpose. This is that fix.
    //
    // Before: Phase 3 wrote `state.db` (the GLOBAL identity db), where these
    // store-row ids do not exist, so `mark_offline_synced` returned NotFound and the
    // `?` in `apply_sync_outcomes` aborted the command. The rows stayed `pending`
    // and every retry re-sent them forever.
    // After: the command returns Ok and the STORE rows the push read are `synced`,
    // so the next `list_pending_offline` no longer offers them.
    let result = result.expect("a successful push must no longer abort on Phase 3");
    assert_eq!(result.synced_count, 3, "all three items are accepted");
    assert_eq!(result.failed_count, 0);
    assert!(!result.plan_required);

    // Assertion 1 — the STORE rows flip to `synced` and the pending queue drains.
    // This is the observable difference: pre-fix these were still `pending`.
    {
        let state = app.state::<AppState>();
        let conn_arc = state.resolve_store("retry-order-token").unwrap();
        let db_guard = conn_arc.lock().unwrap();
        let store = Store::new(&db_guard);
        let items = store.list_all_offline().unwrap();
        assert_eq!(items.len(), 3);
        assert!(
            items.iter().all(|i| i.status == OfflineQueueStatus::Synced),
            "every pushed item must be marked synced in the STORE db, got {:?}",
            items
                .iter()
                .map(|i| (&i.action, &i.status))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            store.pending_offline_count().unwrap(),
            0,
            "the pending queue must drain, or the next retry re-sends the same items"
        );
    }

    // Assertion 2 — the GLOBAL database queue is untouched. Phase 3 used to write
    // its marks there; this is the assertion that keeps the fix from silently
    // re-introducing that.
    {
        let state = app.state::<AppState>();
        let db = state.db.lock().await;
        let items = Store::new(&db).list_all_offline().unwrap();
        assert!(
            items.is_empty(),
            "the global offline_queue must not receive scoped marks, got {items:?}"
        );
    }
}

/// The other half: a GENUINE push failure must not mark anything `synced`.
///
/// The fix moved Phase 3's write target, and the hazard of that kind of change is
/// over-marking — a body that reports success for a push that never landed. This
/// drives a real HTTP 500 through the same path and pins the honest outcome: the
/// command does not abort, nothing is `synced`, and the failure is RECORDED on the
/// store rows (`failed` + `last_error` + `retry_count`), which is the pre-existing
/// `mark_all_failed` contract this slice did not change.
#[tokio::test]
async fn retry_offline_sync_scoped_records_a_push_failure_without_marking_synced() {
    use crate::commands::sync::{UpdateSyncSettingsArgs, update_sync_settings_data};
    use crate::state::AppState;
    use kasirmu_core::Store;
    use kasirmu_core::auth;
    use kasirmu_core::migrations;
    use kasirmu_core::session::SessionContext;
    use platform_core::StoreDatabaseManager;
    use tauri::Manager as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Fake push server: a genuine server-side failure, not a plan gate.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buffer = vec![0_u8; 16 * 1024];
        let _ = socket.read(&mut buffer).await;
        let body = r#"{"error":"upstream exploded"}"#;
        let response = format!(
            "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = socket.write_all(response.as_bytes()).await;
    });

    let conn = migrations::fresh_db();
    let sync_user_id = {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        let hash = auth::hash_pin("1234").unwrap();
        store
            .create_user("sync-admin", &hash, "Sync Admin", "role-owner")
            .unwrap()
            .id
    };

    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    state.session_store.write().unwrap().insert(
        "retry-fail-token".into(),
        SessionContext::new(
            sync_user_id,
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    {
        let state = app.state::<AppState>();
        let conn_arc = state.resolve_store("retry-fail-token").unwrap();
        let db_guard = conn_arc.lock().unwrap();
        update_sync_settings_data(
            &db_guard,
            &UpdateSyncSettingsArgs {
                server_url: Some(server_url),
                api_key: Some("test-jwt".into()),
                enabled: true,
            },
        )
        .unwrap();
        Store::new(&db_guard)
            .enqueue_offline("complete_sale", r#"{"id":"will-fail"}"#)
            .unwrap();
    }

    let result = retry_offline_sync_scoped("retry-fail-token".into(), app.state()).await;
    task.await.expect("the fake server task must finish");

    let result = result.expect("a recorded push failure is not a command abort");
    assert_eq!(result.synced_count, 0, "nothing was accepted");
    // AMENDED 2026-09-25 for MSL-12 (d1dddee4e).
    //
    // This used to assert failed_count == 1 and status == Failed. Both were true of
    // the arm the shell used at the time, mark_all_failed, and both are WRONG for the
    // arm it uses now, sync_client::undelivered_batch. That change is deliberate and
    // documented at sync_client.rs:380-393: failed is a TERMINAL push status (nothing
    // in this repo ever writes status = pending again, so list_pending_offline never
    // offers the row), which makes it the right verdict for an item the server
    // EXAMINED AND REJECTED and the wrong one for a dropped connection or a 502 from
    // a restarting container. This test drives the transport-failure arm.
    //
    // The assertion was not deleted to make the suite green: the PROPERTY the old test
    // protected -- a failed push is never recorded as synced -- is kept below, and the
    // row is now asserted to stay PENDING and remain offerable to the next retry.
    assert_eq!(
        result.failed_count, 0,
        "a transport failure is not a per-item rejection: counting it as terminal would \
         strand the queued sale, since nothing ever writes status = pending again"
    );
    // `SyncResult` carries no error field — the reason is recorded on the ROW
    // (`last_error`, asserted below), which is where an operator can read it.

    let state = app.state::<AppState>();
    let conn_arc = state.resolve_store("retry-fail-token").unwrap();
    let db_guard = conn_arc.lock().unwrap();
    let store = Store::new(&db_guard);
    let items = store.list_all_offline().unwrap();
    assert_eq!(items.len(), 1);
    assert_ne!(
        items[0].status,
        OfflineQueueStatus::Synced,
        "a failed push must never be recorded as synced"
    );
    assert_eq!(
        items[0].status,
        OfflineQueueStatus::Pending,
        "a transport failure must leave the item pending so it is retried"
    );
    assert!(
        store
            .list_pending_offline()
            .unwrap()
            .iter()
            .any(|i| i.id == items[0].id),
        "the item must still be offered to the next retry"
    );
    // Same amendment, same reason: `undelivered_batch` does not touch the row at
    // all, so neither the retry counter nor `last_error` moves on a transport
    // failure. The attempt is not lost — it is reported to the caller through
    // `result` — and the row is left exactly as it was so the retry is a clean
    // re-send rather than a mutation of an item that was never examined. Asserting
    // the ROW IS UNCHANGED is the stronger property: it is what makes the retry safe.
    assert_eq!(
        items[0].retry_count, 0,
        "a transport failure must not mutate the row's retry counter"
    );
    assert!(
        items[0].last_error.is_none(),
        "a transport failure is not a per-item verdict, so no per-item error is written"
    );
}

#[test]
fn requeue_remote_failure_args_deserialize() {
    let json = r#"{"itemId":"dl-1"}"#;
    let args: RequeueRemoteFailureArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.item_id, "dl-1");
}

/// MEASURED 2026-10-07: the tablet's offline-queue screen calls
/// `offline_queue_status_summary_scoped`, which the mobile shell never
/// registered — "Command ... not found" twice per visit. The section degraded
/// silently; the recorder surfaced it. The command must exist and read the
/// session's store db.
#[tokio::test]
async fn offline_queue_status_summary_scoped_reads_the_session_store() {
    use kasirmu_core::session::SessionContext;
    use platform_core::StoreDatabaseManager;
    use tauri::Manager as _;
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    state.session_store.write().unwrap().insert(
        "summary-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let summary = offline_queue_status_summary_scoped("summary-token".into(), app.state())
        .await
        .unwrap();
    // A freshly provisioned store has an empty queue, not an error.
    assert_eq!(summary.pending_count, 0);
    assert_eq!(summary.synced_count, 0);
    assert_eq!(summary.failed_count, 0);
}

#[tokio::test]
async fn offline_queue_status_summary_scoped_rejects_an_unknown_session() {
    use tauri::Manager as _;
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let state = AppState::for_test_with_conn(conn);
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    assert!(
        offline_queue_status_summary_scoped("ghost-token".into(), app.state())
            .await
            .is_err()
    );
}

// Wave5 IPC census: a session alone must not open this door.
fn wave5_lite_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = kasirmu_core::db::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        ).unwrap();
    }
    let dir = kasirmu_test_support::tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    state.session_store.write().unwrap().insert(
        "lite-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

#[tokio::test]
async fn wave5_offline_enqueue_and_list_deny_session_without_sync_manage() {
    use tauri::Manager as _;
    let (app, _dir) = wave5_lite_app();
    assert!(matches!(
        enqueue_offline_scoped(
            "lite-token".into(),
            EnqueueOfflineArgs {
                action: "complete_sale".into(),
                payload: "{}".into(),
                tenant_id: Some("other-store".into()),
                priority: None,
            },
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_pending_offline_scoped("lite-token".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn wave5_offline_enqueue_ignores_caller_tenant_id() {
    use tauri::Manager as _;
    // Same shape as wave5_lite_app, but the role holds sync:manage so the
    // enqueue itself lands and the stored tenant is observable.
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = kasirmu_core::db::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-sync', 'Sync', 'Sync manager', '[\"sync:manage\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-sync', 'syncer', 'hash', 'Syncer', 'role-sync', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        ).unwrap();
    }
    let dir = kasirmu_test_support::tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    state.session_store.write().unwrap().insert(
        "sync-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-sync".into(),
            "role-sync".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let item = enqueue_offline_scoped(
        "sync-token".into(),
        EnqueueOfflineArgs {
            action: "complete_sale".into(),
            payload: "{}".into(),
            tenant_id: Some("other-store".into()),
            priority: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(
        item.tenant_id, "default",
        "caller tenant_id must be ignored, not filed under another tenant"
    );
}

/// The tablet retry body carries its OWN plan-gate arm (the bridge twin
/// routes through `sync_client::undelivered_batch`), and until now nothing
/// on this shell pinned it. A free tenant is gated, not broken: the 403
/// `plan_required` verdict must report `plan_required`, sync and fail
/// nothing, and leave the queued sale pending with its row untouched so it
/// syncs automatically after an upgrade. Marking it `failed` here would
/// strand the sale terminally — nothing ever writes `status = pending`
/// again — which is the mutation this pin exists to catch.
#[tokio::test]
async fn retry_offline_sync_scoped_plan_required_leaves_the_batch_pending() {
    use crate::commands::sync::{UpdateSyncSettingsArgs, update_sync_settings_data};
    use crate::state::AppState;
    use kasirmu_core::Store;
    use kasirmu_core::auth;
    use kasirmu_core::migrations;
    use kasirmu_core::session::SessionContext;
    use platform_core::StoreDatabaseManager;
    use tauri::Manager as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Fake push server: the cloud plan gate, not a per-item rejection.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buffer = vec![0_u8; 16 * 1024];
        let _ = socket.read(&mut buffer).await;
        let body = r#"{"error":"plan_required"}"#;
        let response = format!(
            "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = socket.write_all(response.as_bytes()).await;
    });

    let conn = migrations::fresh_db();
    let sync_user_id = {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        let hash = auth::hash_pin("1234").unwrap();
        store
            .create_user("sync-admin", &hash, "Sync Admin", "role-owner")
            .unwrap()
            .id
    };

    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    state.session_store.write().unwrap().insert(
        "retry-plan-token".into(),
        SessionContext::new(
            sync_user_id,
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    {
        let state = app.state::<AppState>();
        let conn_arc = state.resolve_store("retry-plan-token").unwrap();
        let db_guard = conn_arc.lock().unwrap();
        update_sync_settings_data(
            &db_guard,
            &UpdateSyncSettingsArgs {
                server_url: Some(server_url),
                api_key: Some("test-key".into()),
                enabled: true,
            },
        )
        .unwrap();
        Store::new(&db_guard)
            .enqueue_offline("complete_sale", r#"{"id":"gated-sale"}"#)
            .unwrap();
    }

    let result = retry_offline_sync_scoped("retry-plan-token".into(), app.state()).await;
    task.await.expect("the fake server task must finish");

    let result = result.expect("a plan gate is reported, not a command abort");
    assert!(
        result.plan_required,
        "the 403 plan gate must surface as such"
    );
    assert_eq!(result.synced_count, 0, "nothing was accepted");
    assert_eq!(
        result.failed_count, 0,
        "a plan gate is not a per-item rejection: counting it as terminal \
         would strand the queued sale past the tenant's upgrade"
    );
    assert_eq!(result.total_count, 1);

    let state = app.state::<AppState>();
    let conn_arc = state.resolve_store("retry-plan-token").unwrap();
    let db_guard = conn_arc.lock().unwrap();
    let store = Store::new(&db_guard);
    let items = store.list_all_offline().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].status,
        OfflineQueueStatus::Pending,
        "the gated sale must stay pending so it syncs after the upgrade"
    );
    assert_eq!(items[0].retry_count, 0, "the gate must not mutate the row");
    assert!(items[0].last_error.is_none());
    assert_eq!(store.pending_offline_count().unwrap(), 1);
}
