//! Conversion and wire-shape tests for the memo DTOs extracted from
//! `kasirmu_bridge::memo` (2026-12-27, shell-size ratchet): the
//! `From` mappings and serde defaults must survive the move verbatim.

use super::*;
use crate::memo::{DeliveryStatus, MemoDuration};

fn sample_memo() -> Memo {
    Memo {
        id: "memo-1".into(),
        tenant_id: "tenant-1".into(),
        location_ids: vec!["loc-1".into()],
        author_user_id: "user-1".into(),
        author_role: "manager".into(),
        title: "Close early".into(),
        body: "Inventory count tonight".into(),
        status: MemoStatus::Published,
        duration: MemoDuration::Hours24,
        revision: 3,
        published_at: Some("2026-12-27T01:00:00Z".into()),
        expires_at: Some("2026-12-28T01:00:00Z".into()),
        stopped_at: None,
        stopped_by: None,
        archived_at: None,
        created_at: "2026-12-27T00:00:00Z".into(),
        updated_at: "2026-12-27T01:00:00Z".into(),
    }
}

#[test]
fn memo_dto_from_memo_maps_every_field_and_wire_names() {
    let dto = MemoDto::from(sample_memo());
    assert_eq!(dto.id, "memo-1");
    assert_eq!(dto.tenant_id, "tenant-1");
    assert_eq!(dto.location_ids, ["loc-1"]);
    assert_eq!(dto.status, "published");
    assert_eq!(dto.duration, "24h");
    assert_eq!(dto.revision, 3);
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["locationIds"][0], "loc-1");
    assert_eq!(json["authorUserId"], "user-1");
    assert_eq!(json["publishedAt"], "2026-12-27T01:00:00Z");
    assert!(json.get("location_ids").is_none(), "wire is camelCase");
}

#[test]
fn active_memo_dto_from_active_memo_carries_delivery_state() {
    let dto = ActiveMemoDto::from(ActiveMemo {
        memo: sample_memo(),
        delivery_status: DeliveryStatus::Delivered,
    });
    assert_eq!(dto.memo.id, "memo-1");
    assert_eq!(dto.delivery_status, "delivered");
}

#[test]
fn active_memo_dto_from_cloud_fills_tenant_and_published_status() {
    let dto = ActiveMemoDto::from(ActiveMemoCloud {
        id: "memo-9".into(),
        location_ids: vec![],
        author_user_id: "user-9".into(),
        author_role: "owner".into(),
        title: "Cloud".into(),
        body: "Served".into(),
        duration: "7d".into(),
        revision: 1,
        published_at: None,
        expires_at: None,
        created_at: "2026-12-27T00:00:00Z".into(),
        delivery_status: "pending".into(),
    });
    // The cloud read is claim-scoped and published-only: those two DTO
    // fields come from the read's invariants, never from the payload.
    assert_eq!(dto.memo.tenant_id, DEFAULT_TENANT_ID);
    assert_eq!(dto.memo.status, "published");
    assert_eq!(dto.delivery_status, "pending");
}

#[test]
fn cloud_response_deserializes_snake_case_wire() {
    let response: ActiveMemosCloudResponse = serde_json::from_value(serde_json::json!({
        "memos": [{
            "id": "memo-9",
            "location_ids": [],
            "author_user_id": "user-9",
            "author_role": "owner",
            "title": "Cloud",
            "body": "Served",
            "duration": "7d",
            "revision": 1,
            "published_at": null,
            "expires_at": null,
            "created_at": "2026-12-27T00:00:00Z",
            "delivery_status": "pending"
        }],
        "cadence": { "base_interval_secs": 900, "kds_interval_secs": 1800 }
    }))
    .unwrap();
    assert_eq!(response.memos.len(), 1);
    assert_eq!(response.cadence.base_interval_secs, 900);
    assert_eq!(response.cadence.kds_interval_secs, 1800);
}

#[test]
fn create_memo_args_default_location_and_duration() {
    let args: CreateMemoArgs =
        serde_json::from_value(serde_json::json!({ "title": "T", "body": "B" })).unwrap();
    assert!(
        args.location_ids.is_empty(),
        "omitted means organization-wide"
    );
    assert_eq!(
        args.duration, None,
        "omitted duration defaults at the store"
    );
    let args: CreateMemoArgs = serde_json::from_value(serde_json::json!({
        "locationIds": ["loc-1"], "title": "T", "body": "B", "duration": "3d"
    }))
    .unwrap();
    assert_eq!(args.location_ids, ["loc-1"]);
    assert_eq!(args.duration.as_deref(), Some("3d"));
}
