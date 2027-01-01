//! Unit tests for the offline-queue command helpers (test relocation:
//! moved out of `apps/desktop-client/src/commands/offline_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `offline.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the `run_*` helpers and DTOs from the bridge
//! module directly — the desktop `run_*` shims are thin `AppError`
//! adapters over these same functions.

use super::*;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    crate::testing::temp_conn()
}

#[test]
fn list_pending_offline_empty_db() {
    let conn = fresh_conn();
    let items = run_list_pending_offline(&conn).unwrap();
    assert!(items.is_empty());
}

// ── list_remote_failures (dead-letter discovery) ────────────────

#[test]
fn run_list_remote_failures_empty_db() {
    let conn = fresh_conn();
    let failures = run_list_remote_failures(&conn).unwrap();
    assert!(failures.is_empty(), "fresh db must have no failures");
}

// ── requeue_remote_failure (dead-letter requeue workflow) ────────

#[test]
fn run_requeue_remote_failure_unknown_id_errors() {
    let conn = fresh_conn();
    let err = run_requeue_remote_failure(&conn, "never-seen").unwrap_err();
    match err {
        BridgeError::Core { sub_kind, .. } => {
            assert_eq!(format!("{sub_kind:?}"), "NotFound");
        }
        other => panic!("expected NotFound Core error, got {other:?}"),
    }
}

#[test]
fn requeue_remote_failure_args_deserialize() {
    let json = r#"{"itemId":"dl-1"}"#;
    let args: RequeueRemoteFailureArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.item_id, "dl-1");
}

// -- DTO struct tests --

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

// ── C49b: the retry path CALLS the shared ordering rule ─────────
//
// `retry_offline_sync_scoped` carried the LAST copy of the queue-ordering rule:
// it sorted the pending batch by its priority column alone. Priority alone is not a
// (most items are Critical and `created_at` is millisecond precision), so the copy
// disagreed with the shared expression `kasirmu_core::offline::order_for_push` that
// the other four production paths already call.
//
// This asserts the ORDER OF THE HTTP REQUEST BODY, not a sorted local vector, so it
// is a CALL-SITE test: delete the `order_for_push` call and the body reverts to the
// un-sorted read (`created_at` ASC), which puts the Low item first and fails here.
// That is the C20 negative control on this path. The server is a raw loopback
// socket, the same pattern `sync_tests.rs` uses for `sync_run_scoped`, chosen over a
// mock HTTP crate because this crate has no dev-dependency on one.
#[tokio::test]
async fn retry_offline_sync_scoped_pushes_critical_before_an_earlier_low_item() {
    use kasirmu_core::offline::SyncPriority;
    use kasirmu_core::permissions;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // Fake push server: accept one request, capture the body, accept every item.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return String::default();
        };
        let mut buffer = vec![0_u8; 64 * 1024];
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

    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let store_id = "store-pin";

    // Configure sync through the PRODUCTION setter: `SyncConfig::from_settings`
    // reads the typed `sync_enabled` / `sync.server_url` rows, so a hand-written
    // `sync.enabled` key is ignored and the run would push nothing.
    {
        let conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = conn.lock().unwrap();
        crate::sync::update_sync_settings_data(
            &db,
            &crate::sync::UpdateSyncSettingsArgs {
                server_url: Some(server_url.clone()),
                api_key: Some("test-jwt".into()),
                enabled: true,
            },
        )
        .unwrap();
        let store = Store::new(&db);
        // Enqueued in the WRONG order on purpose: Low arrives FIRST, so
        // `ORDER BY created_at ASC` alone would keep it ahead of Critical.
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

    let ctx = bridge.ctx();
    let result = retry_offline_sync_scoped(&ctx, &token)
        .await
        .expect("the retry push must reach the fake server");
    assert_eq!(result.synced_count, 3, "all three items are accepted");

    let request = server.await.expect("the fake server task must finish");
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
        "the REQUEST BODY must carry Critical before Normal before Low; delete the order_for_push call and the Low item leads, which is the C20 negative control on this path"
    );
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

// ── State-transition refusals (coverage slice 3) ─────────────────────

#[tokio::test]
async fn enqueue_refuses_empty_action_and_payload() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    for args in [
        EnqueueOfflineArgs {
            action: "".into(),
            payload: "{}".into(),
            tenant_id: None,
            priority: None,
        },
        EnqueueOfflineArgs {
            action: "complete_sale".into(),
            payload: " ".into(),
            tenant_id: None,
            priority: None,
        },
    ] {
        let err = enqueue_offline_scoped(&bridge.ctx(), args, &token)
            .await
            .unwrap_err();
        assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    }
}

#[tokio::test]
async fn offline_write_paths_refuse_without_sync_manage() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    assert!(matches!(
        list_all_offline_scoped(&bridge.ctx(), &token)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    // Wave 5 census: enqueue injects an arbitrary action/payload into the
    // sync queue and list_pending dumps queued payloads verbatim; both are
    // SYNC_MANAGE doors like the four write paths below, not session reads.
    assert!(matches!(
        enqueue_offline_scoped(
            &bridge.ctx(),
            EnqueueOfflineArgs {
                action: "complete_sale".into(),
                payload: "{}".into(),
                tenant_id: None,
                priority: None,
            },
            &token
        )
        .await
        .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        list_pending_offline_scoped(&bridge.ctx(), &token)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        retry_offline_sync_scoped(&bridge.ctx(), &token)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        delete_offline_item_scoped(&bridge.ctx(), "x".into(), &token)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        requeue_remote_failure_scoped(
            &bridge.ctx(),
            RequeueRemoteFailureArgs {
                item_id: "x".into()
            },
            &token
        )
        .await
        .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
}

#[tokio::test]
async fn offline_delete_and_requeue_refuse_empty_and_unknown_ids() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    assert!(matches!(
        delete_offline_item_scoped(&bridge.ctx(), "".into(), &token)
            .await
            .unwrap_err(),
        BridgeError::Invalid(_)
    ));
    assert!(matches!(
        requeue_remote_failure_scoped(
            &bridge.ctx(),
            RequeueRemoteFailureArgs { item_id: "".into() },
            &token
        )
        .await
        .unwrap_err(),
        BridgeError::Invalid(_)
    ));
    // Padded ids refuse as malformed, before any queue lookup.
    assert!(matches!(
        delete_offline_item_scoped(&bridge.ctx(), " item-1".into(), &token)
            .await
            .unwrap_err(),
        BridgeError::Invalid(_)
    ));
    // Unknown requeue is a core NotFound, never a silent success.
    assert!(
        requeue_remote_failure_scoped(
            &bridge.ctx(),
            RequeueRemoteFailureArgs {
                item_id: "never-seen".into()
            },
            &token
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn offline_reads_on_empty_queue_and_retry_unconfigured_refuses() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    assert!(
        list_pending_offline_scoped(&bridge.ctx(), &token)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        list_all_offline_scoped(&bridge.ctx(), &token)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        pending_offline_count_scoped(&bridge.ctx(), &token)
            .await
            .unwrap(),
        0
    );
    let summary = offline_queue_status_summary_scoped(&bridge.ctx(), &token)
        .await
        .unwrap();
    assert_eq!(
        (
            summary.pending_count,
            summary.synced_count,
            summary.failed_count
        ),
        (0, 0, 0)
    );
    assert!(
        list_remote_failures_scoped(&bridge.ctx(), &token)
            .await
            .unwrap()
            .is_empty()
    );
    // Retry with no sync configured refuses and leaves items pending.
    let err = retry_offline_sync_scoped(&bridge.ctx(), &token)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
}

#[tokio::test]
async fn offline_scoped_refuses_invalid_session() {
    let bridge = crate::testing::TestBridge::new();
    assert!(matches!(
        list_pending_offline_scoped(&bridge.ctx(), "bogus")
            .await
            .unwrap_err(),
        BridgeError::InvalidSession
    ));
    assert!(matches!(
        pending_offline_count_scoped(&bridge.ctx(), "bogus")
            .await
            .unwrap_err(),
        BridgeError::InvalidSession
    ));
}

// ── off15: enqueue/list/delete state transitions, summary, dead-letter ──

fn off15_args(action: &str, tenant_id: Option<&str>, priority: Option<&str>) -> EnqueueOfflineArgs {
    EnqueueOfflineArgs {
        action: action.into(),
        payload: "{\"n\":1}".into(),
        tenant_id: tenant_id.map(str::to_string),
        priority: priority.map(str::to_string),
    }
}

/// Enqueue defaults tenant/priority, ignores a caller-supplied tenant
/// (the row always lands in the staged `default` tenant — a caller must
/// not file queue work under another tenant), honours an explicit
/// priority, and a junk priority can never escalate past Normal. The queued rows are
/// then visible through pending list, count and list-all, and delete
/// removes exactly the named row (deleting again is a no-op success).
#[tokio::test]
async fn off15_enqueue_defaults_explicit_and_junk_priority_then_delete() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();

    let bare = enqueue_offline_scoped(&ctx, off15_args("complete_sale", None, None), &token)
        .await
        .unwrap();
    assert_eq!(bare.tenant_id, "default");
    assert_eq!(bare.priority, "normal");
    assert_eq!(bare.status, "pending");
    assert_eq!(bare.retry_count, 0);
    assert!(bare.last_error.is_none());
    assert!(bare.synced_at.is_none());
    assert!(!bare.id.is_empty() && !bare.created_at.is_empty());

    let scoped = enqueue_offline_scoped(
        &ctx,
        off15_args("void_sale", Some("store-a"), Some("critical")),
        &token,
    )
    .await
    .unwrap();
    assert_eq!(
        scoped.tenant_id, "default",
        "caller tenant_id must be ignored"
    );
    assert_eq!(scoped.priority, "critical");

    let junk = enqueue_offline_scoped(
        &ctx,
        off15_args("refund_sale", None, Some("urgent-please")),
        &token,
    )
    .await
    .unwrap();
    assert_eq!(junk.priority, "normal", "junk priority must not escalate");

    assert_eq!(pending_offline_count_scoped(&ctx, &token).await.unwrap(), 3);
    let pending = list_pending_offline_scoped(&ctx, &token).await.unwrap();
    assert_eq!(pending.len(), 3);
    assert!(pending.iter().all(|i| i.status == "pending"));
    assert_eq!(
        list_all_offline_scoped(&ctx, &token).await.unwrap().len(),
        3
    );

    delete_offline_item_scoped(&ctx, bare.id.clone(), &token)
        .await
        .unwrap();
    assert_eq!(pending_offline_count_scoped(&ctx, &token).await.unwrap(), 2);
    // Deleting the same id again, and an id that never existed, are
    // both no-op successes rather than errors.
    delete_offline_item_scoped(&ctx, bare.id, &token)
        .await
        .unwrap();
    delete_offline_item_scoped(&ctx, "never-existed".into(), &token)
        .await
        .unwrap();
    assert_eq!(pending_offline_count_scoped(&ctx, &token).await.unwrap(), 2);
}

/// The summary counts every status bucket and reports the sync
/// timing fields; list-all carries the full DTO while the pending
/// list carries only pending rows.
#[tokio::test]
async fn off15_summary_counts_and_timing_from_seeded_queue() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO offline_queue
                (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority)
             VALUES
                ('q-pend-old', 'complete_sale', '{}', 'pending',  0, NULL,       '2026-01-01T00:00:00Z', NULL,                   'store-a', 'low'),
                ('q-pend-new', 'void_sale',     '{}', 'pending',  2, 'timeout',  '2026-01-03T00:00:00Z', NULL,                   'store-a', 'critical'),
                ('q-synced',   'complete_sale', '{}', 'synced',   1, NULL,       '2026-01-02T00:00:00Z', '2026-01-04T00:00:00Z', 'default', 'normal'),
                ('q-failed',   'refund_sale',   '{}', 'failed',   5, 'rejected', '2026-01-02T12:00:00Z', NULL,                   'default', 'normal'),
                ('q-conflict', 'complete_sale', '{}', 'synced',   0, 'resolved: conflict (server-wins)', '2026-01-05T00:00:00Z', '2026-01-03T01:00:00Z', 'default', 'normal');",
        )
        .unwrap();
    }
    let ctx = bridge.ctx();

    let summary = offline_queue_status_summary_scoped(&ctx, &token)
        .await
        .unwrap();
    assert_eq!(summary.pending_count, 2);
    assert_eq!(summary.synced_count, 2);
    assert_eq!(summary.failed_count, 1);
    assert_eq!(summary.conflict_count, 1);
    assert_eq!(
        summary.last_synced_at.as_deref(),
        Some("2026-01-04T00:00:00Z")
    );
    assert_eq!(
        summary.oldest_pending_at.as_deref(),
        Some("2026-01-01T00:00:00Z")
    );

    let pending = list_pending_offline_scoped(&ctx, &token).await.unwrap();
    assert_eq!(pending.len(), 2);
    assert!(pending.iter().all(|i| i.status == "pending"));

    let all = list_all_offline_scoped(&ctx, &token).await.unwrap();
    assert_eq!(all.len(), 5);
    let failed = all.iter().find(|i| i.id == "q-failed").unwrap();
    assert_eq!(failed.action, "refund_sale");
    assert_eq!(failed.retry_count, 5);
    assert_eq!(failed.last_error.as_deref(), Some("rejected"));
    assert_eq!(failed.tenant_id, "default");
    assert_eq!(failed.priority, "normal");
    let synced = all.iter().find(|i| i.id == "q-synced").unwrap();
    assert_eq!(synced.synced_at.as_deref(), Some("2026-01-04T00:00:00Z"));
    // The DTO wire shape is camelCase.
    let json = serde_json::to_value(failed).unwrap();
    assert_eq!(json["retryCount"], 5);
    assert_eq!(json["lastError"], "rejected");
    assert_eq!(json["tenantId"], "default");
    assert!(json.get("createdAt").is_some());
}

/// Dead-letter flow through the scoped doors: a retained failure is
/// listed with its payload/attempts, a not-yet-dead-lettered failure
/// refuses requeue, and a dead-lettered one requeues exactly once.
#[tokio::test]
async fn off15_remote_failure_list_and_requeue_transitions() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        // max_attempts 3: first record is retained but not quarantined.
        assert!(
            !store
                .record_remote_failure("item-live", "complete_sale", "{\"a\":1}", "boom", 3)
                .unwrap()
        );
        // max_attempts 1: immediately dead-lettered.
        assert!(
            store
                .record_remote_failure("item-dead", "void_sale", "{\"b\":2}", "gone", 1)
                .unwrap()
        );
    }
    let ctx = bridge.ctx();

    let failures = list_remote_failures_scoped(&ctx, &token).await.unwrap();
    assert_eq!(failures.len(), 2);
    let dead = failures.iter().find(|f| f.item_id == "item-dead").unwrap();
    assert_eq!(dead.action, "void_sale");
    assert_eq!(dead.payload, "{\"b\":2}");
    assert_eq!(dead.attempts, 1);
    assert_eq!(dead.last_error, "gone");
    assert!(dead.dead_lettered);
    let live = failures.iter().find(|f| f.item_id == "item-live").unwrap();
    assert!(!live.dead_lettered);
    let json = serde_json::to_value(dead).unwrap();
    assert_eq!(json["itemId"], "item-dead");
    assert_eq!(json["deadLettered"], true);

    // Not quarantined yet: requeue refuses and keeps the row.
    assert!(
        requeue_remote_failure_scoped(
            &ctx,
            RequeueRemoteFailureArgs {
                item_id: "item-live".into()
            },
            &token,
        )
        .await
        .is_err()
    );
    assert_eq!(
        list_remote_failures_scoped(&ctx, &token)
            .await
            .unwrap()
            .len(),
        2
    );

    // Dead-lettered: requeue succeeds once, then the id is unknown.
    requeue_remote_failure_scoped(
        &ctx,
        RequeueRemoteFailureArgs {
            item_id: "item-dead".into(),
        },
        &token,
    )
    .await
    .unwrap();
    let remaining = list_remote_failures_scoped(&ctx, &token).await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].item_id, "item-live");
    assert!(
        requeue_remote_failure_scoped(
            &ctx,
            RequeueRemoteFailureArgs {
                item_id: "item-dead".into()
            },
            &token,
        )
        .await
        .is_err(),
        "a second requeue of the same id must refuse"
    );
}

/// The count/summary reads gate on SALES_PROCESS | SETTINGS_READ |
/// SYNC_MANAGE: no preset except Owner holds SYNC_MANAGE, so that key
/// alone would lock out the manager/settings and status-bar callers,
/// while sales (Staff) and settings (Manager/Admin/Auditor) cover
/// every preset audience. A session holding none of the three is
/// refused; the remote-failure list stays session-only in the bridge
/// (both shells gate their wrappers on SYNC_MANAGE).
#[tokio::test]
async fn off15_count_summary_gate_any_of_sales_settings_sync() {
    let bridge = crate::testing::TestBridge::new();
    let reader = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    assert!(matches!(
        pending_offline_count_scoped(&ctx, &reader).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        offline_queue_status_summary_scoped(&ctx, &reader).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(
        list_remote_failures_scoped(&ctx, &reader)
            .await
            .unwrap()
            .is_empty()
    );

    for permission in [
        permissions::SALES_PROCESS,
        permissions::SETTINGS_READ,
        permissions::SYNC_MANAGE,
    ] {
        let token = bridge.token_granting(permission).await;
        assert_eq!(
            pending_offline_count_scoped(&ctx, &token).await.unwrap(),
            0,
            "{permission} must read the pending count"
        );
        let summary = offline_queue_status_summary_scoped(&ctx, &token)
            .await
            .unwrap();
        assert_eq!(
            summary.pending_count, 0,
            "{permission} must read the summary"
        );
    }
}

/// Every scoped door refuses a bogus session as InvalidSession,
/// including the session-only reads.
#[tokio::test]
async fn off15_all_doors_refuse_invalid_session() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();

    assert!(matches!(
        enqueue_offline_scoped(&ctx, off15_args("complete_sale", None, None), "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_all_offline_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        offline_queue_status_summary_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        retry_offline_sync_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        delete_offline_item_scoped(&ctx, "x".into(), "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        requeue_remote_failure_scoped(
            &ctx,
            RequeueRemoteFailureArgs {
                item_id: "x".into()
            },
            "bogus",
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_remote_failures_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
}

/// Retry with sync configured but an empty queue is a zero-count
/// success (no server is contacted for an empty batch), distinct
/// from the unconfigured refusal.
#[tokio::test]
async fn off15_retry_configured_empty_queue_is_zero_success() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        crate::sync::update_sync_settings_data(
            &db,
            &crate::sync::UpdateSyncSettingsArgs {
                server_url: Some("http://127.0.0.1:9".into()),
                api_key: None,
                enabled: true,
            },
        )
        .unwrap();
    }
    let ctx = bridge.ctx();
    let result = retry_offline_sync_scoped(&ctx, &token).await.unwrap();
    assert_eq!(result.synced_count, 0);
    assert_eq!(result.failed_count, 0);
    assert_eq!(result.total_count, 0);
    assert!(!result.plan_required);
}

/// The `run_*` helpers surface a broken table as an error instead of
/// an empty success.
#[test]
fn off15_run_helpers_error_on_broken_tables() {
    let conn = fresh_conn();
    conn.execute_batch("DROP TABLE offline_queue;").unwrap();
    assert!(run_list_pending_offline(&conn).is_err());

    let conn = fresh_conn();
    conn.execute_batch("DROP TABLE sync_remote_failures;")
        .unwrap();
    assert!(run_list_remote_failures(&conn).is_err());
    assert!(run_requeue_remote_failure(&conn, "item-dead").is_err());
}

// ── slice28 lane D: uncovered door arms ─────────────────────────────

/// One-shot push server answering `status`/`body` to a single request.
async fn s28d_push_server(
    status: u16,
    body: &'static str,
) -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buffer = vec![0_u8; 64 * 1024];
        let _ = socket.read(&mut buffer).await;
        let reason = match status {
            200 => "OK",
            403 => "Forbidden",
            _ => "Bad Gateway",
        };
        let response = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = socket.write_all(response.as_bytes()).await;
    });
    (url, server)
}

/// Configure sync in the scoped store and seed pending rows with
/// deterministic ids/creation order (`s28d-q1`, `s28d-q2`, ...).
fn s28d_seed_retry_queue(bridge: &crate::testing::TestBridge, url: &str, actions: &[&str]) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    crate::sync::update_sync_settings_data(
        &db,
        &crate::sync::UpdateSyncSettingsArgs {
            server_url: Some(url.to_string()),
            api_key: Some("key-1".to_string()),
            enabled: true,
        },
    )
    .unwrap();
    for (index, action) in actions.iter().enumerate() {
        db.execute(
            "INSERT INTO offline_queue \
                (id, action, payload, status, retry_count, last_error, created_at, \
                 synced_at, tenant_id, priority) \
             VALUES (?1, ?2, '{}', 'pending', 0, NULL, ?3, NULL, 'default', 'normal')",
            rusqlite::params![
                format!("s28d-q{}", index + 1),
                action,
                format!("2026-01-01T00:00:0{index}Z"),
            ],
        )
        .unwrap();
    }
}

/// A batch the server never judged — plan gate (403) or a gateway
/// fault (502) — is not a per-item verdict: counts stay zero, only
/// the plan flag distinguishes the gate, and every row stays pending
/// with its retry count and error untouched for the next cycle.
#[tokio::test]
async fn s28d_retry_plan_required_and_server_error_leave_batch_pending() {
    for (status, body, plan_required) in [
        (403_u16, r#"{"error":"plan_required"}"#, true),
        (502, r#"{"error":"upstream down"}"#, false),
    ] {
        let (url, server) = s28d_push_server(status, body).await;
        let bridge = crate::testing::TestBridge::new();
        let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
        s28d_seed_retry_queue(&bridge, &url, &["complete_sale", "void_sale"]);
        let ctx = bridge.ctx();

        let result = retry_offline_sync_scoped(&ctx, &token).await.unwrap();
        assert_eq!(
            (
                result.synced_count,
                result.failed_count,
                result.total_count,
                result.plan_required
            ),
            (0, 0, 2, plan_required),
            "status {status}: an undelivered batch syncs and fails nothing"
        );
        server.await.unwrap();
        assert_eq!(pending_offline_count_scoped(&ctx, &token).await.unwrap(), 2);
        let all = list_all_offline_scoped(&ctx, &token).await.unwrap();
        assert!(all.iter().all(|item| item.status == "pending"
            && item.retry_count == 0
            && item.last_error.is_none()));
        let summary = offline_queue_status_summary_scoped(&ctx, &token)
            .await
            .unwrap();
        assert_eq!((summary.pending_count, summary.failed_count), (2, 0));
    }
}

/// Mixed per-item verdicts are each counted once: accepted and a
/// duplicate-id replay land synced, a genuine rejection lands failed
/// with its reason, and the total is the batch that was attempted.
#[tokio::test]
async fn s28d_retry_mixed_outcomes_counts_each_verdict_once() {
    let (url, server) = s28d_push_server(
        200,
        r#"{"results":[{"outcome":"accepted"},{"outcome":"rejected","reason":"unknown sku"},{"outcome":"rejected","reason":"duplicate id: s28d-q3"}]}"#,
    )
    .await;
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s28d_seed_retry_queue(
        &bridge,
        &url,
        &["complete_sale", "void_sale", "refund_sale"],
    );
    let ctx = bridge.ctx();

    let result = retry_offline_sync_scoped(&ctx, &token).await.unwrap();
    assert_eq!(
        (
            result.synced_count,
            result.failed_count,
            result.total_count,
            result.plan_required
        ),
        (2, 1, 3, false)
    );
    server.await.unwrap();
    let all = list_all_offline_scoped(&ctx, &token).await.unwrap();
    let status_of = |id: &str| {
        all.iter()
            .find(|item| item.id == id)
            .map(|item| (item.status.clone(), item.last_error.clone()))
            .unwrap()
    };
    assert_eq!(status_of("s28d-q1").0, "synced");
    assert_eq!(
        status_of("s28d-q2"),
        ("failed".to_string(), Some("unknown sku".to_string()))
    );
    assert_eq!(
        status_of("s28d-q3").0,
        "synced",
        "a duplicate-id replay is already on the server, not a failure"
    );
    assert_eq!(pending_offline_count_scoped(&ctx, &token).await.unwrap(), 0);
}

/// A short outcome list never lends its verdict to the tail: the
/// acknowledged item syncs, the unacknowledged one stays pending,
/// and the total still reports the whole attempted batch.
#[tokio::test]
async fn s28d_retry_short_outcome_list_leaves_tail_pending() {
    let (url, server) = s28d_push_server(200, r#"{"results":[{"outcome":"accepted"}]}"#).await;
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    s28d_seed_retry_queue(&bridge, &url, &["complete_sale", "void_sale"]);
    let ctx = bridge.ctx();

    let result = retry_offline_sync_scoped(&ctx, &token).await.unwrap();
    assert_eq!(
        (result.synced_count, result.failed_count, result.total_count),
        (1, 0, 2)
    );
    server.await.unwrap();
    let pending = list_pending_offline_scoped(&ctx, &token).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, "s28d-q2");
}

/// Enqueue's subscription gate refuses before anything queues: a
/// missing row is an Internal fault, a tampered signature refuses,
/// and an expired (read-only) register refuses — each leaving the
/// queue empty rather than staging work it may not take.
#[tokio::test]
async fn s28d_enqueue_subscription_gates_refuse_without_queueing() {
    for (case, sql) in [
        ("missing", "DELETE FROM tenant_subscription;"),
        (
            "tampered",
            "UPDATE tenant_subscription SET signature = 'not-a-signature';",
        ),
        (
            "expired",
            "UPDATE tenant_subscription SET status = 'expired';",
        ),
    ] {
        let bridge = crate::testing::TestBridge::new();
        let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
        let ctx = bridge.ctx();
        {
            let conn = ctx.db.lock().await;
            conn.execute_batch(sql).unwrap();
        }
        let err = enqueue_offline_scoped(&ctx, off15_args("complete_sale", None, None), &token)
            .await
            .expect_err("the subscription gate must refuse enqueue");
        match case {
            "missing" => assert!(
                matches!(&err, BridgeError::Internal(message)
                    if message.contains("subscription not found")),
                "a missing subscription row is an Internal fault, got {err:?}"
            ),
            "expired" => assert!(
                format!("{err:?}").contains("read-only"),
                "an expired register must name the read-only lock, got {err:?}"
            ),
            _ => assert!(
                !matches!(
                    err,
                    BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
                ),
                "a tampered signature is not an auth verdict, got {err:?}"
            ),
        }
        assert_eq!(
            pending_offline_count_scoped(&ctx, &token).await.unwrap(),
            0,
            "{case}: nothing may queue behind a refused gate"
        );
    }
}

/// The enqueue read-only lock is judged at ledger time, not the
/// wall clock: a Plus row expired 7 days ago is inside its 14-day
/// grace on the wall clock (writable), but the ledger 40 days ahead
/// proves grace lapsed, so enqueue refuses as read-only and queues
/// nothing. This door has no `validate_clock_rollback` on its path.
///
/// The Plus stamp rides the seeded `BOOTSTRAP_FREE` sentinel, which
/// only a debug build accepts on a paid row
/// (`seeded_row_reaches_a_paid_tier`); no fixture can mint a
/// verifying paid signature. Release therefore never reaches the
/// read-only lock: the signature gate ahead of it refuses first,
/// and that precedence — not a weakened read-only assertion — is
/// what the release arm pins. The ledger-time lock itself is
/// pinned profile-independently in kasirmu-core
/// (`test_enforce_pos_writable_for_connection`).
#[tokio::test]
async fn enqueue_judges_read_only_lock_at_ledger_time() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let ctx = bridge.ctx();
    {
        let expiry = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
        let ledger_now = (chrono::Utc::now() + chrono::Duration::days(40)).to_rfc3339();
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE tenant_subscription SET tier_key = 'plus', status = 'active', \
             expires_at = ?1 WHERE tenant_id = 'default'",
            rusqlite::params![expiry],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at) \
             VALUES ('aud-ledger', 'user-ledger', 'login', 'user', 'user-ledger', '{}', 'success', ?1)",
            rusqlite::params![ledger_now],
        )
        .unwrap();
    }
    let result =
        enqueue_offline_scoped(&ctx, off15_args("complete_sale", None, None), &token).await;
    if crate::testing::seeded_row_reaches_a_paid_tier() {
        let err = result.expect_err("ledger-proven grace lapse must lock the register read-only");
        assert!(
            format!("{err:?}").contains("read-only"),
            "the refusal must name the read-only lock, got {err:?}"
        );
    } else {
        crate::testing::assert_refused_by_the_seeded_row(&bridge, result, "plus").await;
    }
    assert_eq!(
        pending_offline_count_scoped(&ctx, &token).await.unwrap(),
        0,
        "nothing may queue behind the read-only lock"
    );
}

fn s28d_assert_store_lock_internal<T>(door: &str, result: Result<T, BridgeError>) {
    match result {
        Err(BridgeError::Internal(message)) => {
            assert!(message.contains("store db lock"), "{door}: got {message}");
        }
        Err(other) => panic!("{door}: a poisoned store lock must fault Internal, got {other:?}"),
        Ok(_) => panic!("{door}: a poisoned store lock must refuse, not succeed"),
    }
}

/// Every offline door faults Internal on a poisoned store lock —
/// never a panic, an empty success, or an auth-shaped denial.
#[tokio::test]
async fn s28d_poisoned_store_lock_refuses_every_offline_door_as_internal() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().expect("store db lock");
        panic!("scripted store lock poison");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");
    let ctx = bridge.ctx();

    s28d_assert_store_lock_internal(
        "enqueue",
        enqueue_offline_scoped(&ctx, off15_args("complete_sale", None, None), &token).await,
    );
    s28d_assert_store_lock_internal(
        "list_pending",
        list_pending_offline_scoped(&ctx, &token).await,
    );
    s28d_assert_store_lock_internal("list_all", list_all_offline_scoped(&ctx, &token).await);
    s28d_assert_store_lock_internal(
        "summary",
        offline_queue_status_summary_scoped(&ctx, &token).await,
    );
    s28d_assert_store_lock_internal("count", pending_offline_count_scoped(&ctx, &token).await);
    s28d_assert_store_lock_internal("retry", retry_offline_sync_scoped(&ctx, &token).await);
    s28d_assert_store_lock_internal(
        "delete",
        delete_offline_item_scoped(&ctx, "s28d-q1".into(), &token).await,
    );
    s28d_assert_store_lock_internal(
        "requeue",
        requeue_remote_failure_scoped(
            &ctx,
            RequeueRemoteFailureArgs {
                item_id: "s28d-q1".into(),
            },
            &token,
        )
        .await,
    );
    s28d_assert_store_lock_internal(
        "list_remote_failures",
        list_remote_failures_scoped(&ctx, &token).await,
    );
}

/// If the store lock is poisoned while the push is in flight, the
/// retry faults on re-acquiring it and applies no outcome: the row
/// stays pending for a later cycle (whose duplicate-id handling
/// covers the server having accepted it).
#[tokio::test]
async fn s28d_retry_lock_poisoned_during_push_does_not_apply_outcomes() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    s28d_seed_retry_queue(&bridge, &url, &["complete_sale"]);
    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let server = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut buffer = vec![0_u8; 64 * 1024];
        let _ = socket.read(&mut buffer).await;
        let poisoner = std::thread::spawn(move || {
            let _guard = store_conn.lock().expect("store db lock");
            panic!("scripted store lock poison during push");
        });
        assert!(poisoner.join().is_err());
        let body = r#"{"results":[{"outcome":"accepted"}]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = socket.write_all(response.as_bytes()).await;
    });

    let ctx = bridge.ctx();
    s28d_assert_store_lock_internal(
        "retry-after-push",
        retry_offline_sync_scoped(&ctx, &token).await,
    );
    server.await.unwrap();

    // The scoped doors are locked out by the poison, so read the
    // store file directly: the accepted outcome was never applied.
    let path = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    let conn = Connection::open(path).unwrap();
    let status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 's28d-q1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "pending");
}

/// Broken queue tables fault on the scoped doors instead of reading
/// as an empty queue or a successful write.
#[tokio::test]
async fn s28d_scoped_doors_error_on_broken_queue_tables() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE offline_queue;").unwrap();
    }
    let ctx = bridge.ctx();
    assert!(list_pending_offline_scoped(&ctx, &token).await.is_err());
    assert!(list_all_offline_scoped(&ctx, &token).await.is_err());
    assert!(
        offline_queue_status_summary_scoped(&ctx, &token)
            .await
            .is_err()
    );
    assert!(pending_offline_count_scoped(&ctx, &token).await.is_err());
    assert!(retry_offline_sync_scoped(&ctx, &token).await.is_err());
    assert!(
        delete_offline_item_scoped(&ctx, "s28d-q1".into(), &token)
            .await
            .is_err()
    );
    assert!(
        enqueue_offline_scoped(&ctx, off15_args("complete_sale", None, None), &token)
            .await
            .is_err(),
        "enqueue into a broken queue must fault, not report a staged row"
    );

    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::SYNC_MANAGE).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE sync_remote_failures;")
            .unwrap();
    }
    let ctx = bridge.ctx();
    assert!(list_remote_failures_scoped(&ctx, &token).await.is_err());
    assert!(
        requeue_remote_failure_scoped(
            &ctx,
            RequeueRemoteFailureArgs {
                item_id: "s28d-q1".into()
            },
            &token,
        )
        .await
        .is_err()
    );
}

/// Argument validation runs before session resolution on the write
/// doors: an empty id/action is Invalid even for a bogus token, so
/// the refusal shape does not depend on who asked.
#[tokio::test]
async fn s28d_empty_args_refuse_before_session_resolution() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    assert!(matches!(
        enqueue_offline_scoped(&ctx, off15_args("", None, None), "bogus").await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        delete_offline_item_scoped(&ctx, " ".into(), "bogus").await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        requeue_remote_failure_scoped(
            &ctx,
            RequeueRemoteFailureArgs { item_id: "".into() },
            "bogus",
        )
        .await,
        Err(BridgeError::Invalid(_))
    ));
}
