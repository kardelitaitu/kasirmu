//! Unit tests for topology persistence at the module surface: template
//! CRUD, the recovery journal round-trip, settings-key wrappers, and
//! the warehouse quota refusal arm.

use super::*;

fn conn() -> rusqlite::Connection {
    crate::testing::temp_conn()
}

#[test]
fn template_round_trip_list_and_delete() {
    let conn = conn();
    let key = topology_setting_key(Some("main")).unwrap();
    assert!(template_load(&conn, &key, "morning").unwrap().is_none());
    template_save(&conn, &key, "morning", &serde_json::json!({"nodes": []})).unwrap();
    template_save(&conn, &key, "evening", &serde_json::json!({"nodes": [1]})).unwrap();
    assert_eq!(
        template_load(&conn, &key, "morning").unwrap(),
        Some(serde_json::json!({"nodes": []}))
    );
    assert_eq!(
        template_list(&conn, &key).unwrap(),
        vec!["evening".to_string(), "morning".to_string()]
    );
    assert!(template_delete(&conn, &key, "morning").unwrap());
    assert!(!template_delete(&conn, &key, "morning").unwrap());
    assert_eq!(
        template_list(&conn, &key).unwrap(),
        vec!["evening".to_string()]
    );
}

#[test]
fn template_name_refusal_is_invalid() {
    let conn = conn();
    let key = topology_setting_key(None).unwrap();
    let err = template_save(&conn, &key, "  ", &serde_json::json!({})).unwrap_err();
    assert!(matches!(err, TopologyError::Invalid(_)), "{err:?}");
}

#[test]
fn recovery_journal_persist_and_clear() {
    let conn = conn();
    let recovery = TopologyApplyRecovery {
        store_id: "store-1".into(),
        topology_branch_id: Some("main".into()),
        creations: vec![CreateInstanceRequest {
            id: "ws-1".into(),
            type_key: "pos".into(),
            store_id: "store-1".into(),
            name: "Till".into(),
            purpose_key: None,
            description: None,
            colour: None,
        }],
        snapshots: Vec::new(),
        previous_topology: Some("{}".into()),
        desired_topology: Some("{\"revision\":1}".into()),
    };
    persist_topology_recovery(&conn, &recovery).unwrap();
    let raw = kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY)
        .unwrap()
        .expect("journal row");
    let back: TopologyApplyRecovery = serde_json::from_str(&raw).unwrap();
    assert_eq!(back.store_id, "store-1");
    assert_eq!(back.creations.len(), 1);
    assert_eq!(back.creations[0].id, "ws-1");
    clear_topology_recovery(&conn).unwrap();
    assert!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY)
            .unwrap()
            .is_none()
    );
}

#[test]
fn restore_topology_setting_writes_and_removes() {
    let conn = conn();
    let key = topology_setting_key(Some("main")).unwrap();
    restore_topology_setting(&conn, &key, Some("{\"revision\":3}")).unwrap();
    assert_eq!(current_topology_revision(&conn, &key).unwrap(), 3);
    restore_topology_setting(&conn, &key, None).unwrap();
    assert_eq!(current_topology_revision(&conn, &key).unwrap(), 0);
}

#[test]
fn warehouse_quota_refusal_is_permission_denied() {
    use kasirmu_core::subscription::SubscriptionTier;
    let nodes = vec![
        serde_json::json!({"id": "w1", "type": "warehouse"}),
        serde_json::json!({"id": "w2", "type": "warehouse"}),
    ];
    let err = validate_warehouse_quota(&nodes, &SubscriptionTier::Free).unwrap_err();
    assert!(
        matches!(err, TopologyError::PermissionDenied(ref m) if m.contains("quota")),
        "{err:?}"
    );
    assert!(validate_warehouse_quota(&nodes, &SubscriptionTier::Enterprise).is_ok());
}

#[test]
fn serialize_json_fault_is_internal_naming_the_payload() {
    struct Boom;
    impl Serialize for Boom {
        fn serialize<S: serde::Serializer>(&self, _s: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("boom"))
        }
    }
    let err = serialize_json(&Boom, "topology template").unwrap_err();
    assert!(
        matches!(err, TopologyError::Internal(ref m) if m.contains("topology template")),
        "{err:?}"
    );
}
