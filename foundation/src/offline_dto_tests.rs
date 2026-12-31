//! Conversion and wire-shape tests for the offline-queue DTOs
//! extracted from `kasirmu_bridge::offline` (2026-12-27, shell-size
//! ratchet): the `From` mappings and serde defaults must survive the
//! move verbatim.

use super::*;
use crate::offline::{OfflineQueueStatus, SyncPriority};

#[test]
fn offline_queue_item_dto_from_item_maps_status_and_priority_strings() {
    let dto = OfflineQueueItemDto::from(OfflineQueueItem {
        id: "item-1".into(),
        action: "complete_sale".into(),
        payload: "{}".into(),
        status: OfflineQueueStatus::Failed,
        retry_count: 2,
        last_error: Some("boom".into()),
        tenant_id: "default".into(),
        created_at: "2026-12-27T00:00:00Z".into(),
        synced_at: None,
        priority: SyncPriority::Critical,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    });
    assert_eq!(dto.status, "failed");
    assert_eq!(dto.priority, "critical");
    assert_eq!(dto.retry_count, 2);
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["retryCount"], 2);
    assert_eq!(json["tenantId"], "default");
    assert!(json.get("retry_count").is_none(), "wire is camelCase");
}

#[test]
fn remote_sync_failure_dto_from_failure_maps_every_field() {
    let dto = RemoteSyncFailureDto::from(RemoteSyncFailure {
        item_id: "remote-1".into(),
        action: "complete_sale".into(),
        payload: "{}".into(),
        attempts: 5,
        last_error: "conflict".into(),
        dead_lettered: true,
    });
    assert_eq!(dto.item_id, "remote-1");
    assert_eq!(dto.attempts, 5);
    assert!(dto.dead_lettered);
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["deadLettered"], true);
    assert_eq!(json["lastError"], "conflict");
}

#[test]
fn enqueue_offline_args_default_tenant_and_priority() {
    let args: EnqueueOfflineArgs =
        serde_json::from_value(serde_json::json!({ "action": "complete_sale", "payload": "{}" }))
            .unwrap();
    assert_eq!(args.tenant_id, None);
    assert_eq!(args.priority, None);
    let args: EnqueueOfflineArgs = serde_json::from_value(serde_json::json!({
        "action": "complete_sale", "payload": "{}", "tenantId": "t", "priority": "low"
    }))
    .unwrap();
    assert_eq!(args.tenant_id.as_deref(), Some("t"));
    assert_eq!(args.priority.as_deref(), Some("low"));
}

#[test]
fn sync_result_and_summary_serialize_camel_case() {
    let json = serde_json::to_value(SyncResult {
        synced_count: 4,
        failed_count: 1,
        total_count: 5,
        plan_required: true,
    })
    .unwrap();
    assert_eq!(json["syncedCount"], 4);
    assert_eq!(json["planRequired"], true);
    let json = serde_json::to_value(OfflineQueueSummaryDto {
        pending_count: 2,
        synced_count: 4,
        failed_count: 1,
        conflict_count: 0,
        last_synced_at: None,
        oldest_pending_at: Some("2026-12-27T00:00:00Z".into()),
    })
    .unwrap();
    assert_eq!(json["pendingCount"], 2);
    assert_eq!(json["oldestPendingAt"], "2026-12-27T00:00:00Z");
}
