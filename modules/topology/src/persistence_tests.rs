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

fn structure_node(id: &str) -> TopologyNodePayload {
    TopologyNodePayload {
        id: id.into(),
        node_type: "store".into(),
        name: format!("Name {id}"),
        subtitle: None,
        x: 0.0,
        y: 0.0,
        tier_requirement: None,
        telemetry_badge: None,
        telemetry_status: None,
        metadata: None,
    }
}

fn structure_wire(id: &str, from: &str, to: &str) -> TopologyWirePayload {
    TopologyWirePayload {
        id: id.into(),
        from_node_id: from.into(),
        to_node_id: to.into(),
        direction: WireDirection::OneWay,
        label: None,
        from_port: None,
        to_port: None,
    }
}

#[test]
fn topology_structure_identities_must_classify() {
    // Typed payloads always carry ids, so there is no legacy-missing
    // case here: blank, padded and control spellings refuse with the
    // same structured code the semantic gate uses, naming the element.
    for bad_id in [" n1", "n1 ", "", "   ", "n\u{7}1"] {
        let err = validate_topology_structure(&[structure_node(bad_id)], &[])
            .expect_err("a node id must classify verbatim");
        assert!(
            matches!(
                err,
                TopologyError::TopologyValidation {
                    ref code,
                    ref node_id,
                    wire_id: None,
                    ..
                } if code == "invalid-identity" && node_id.as_deref() == Some(bad_id)
            ),
            "{bad_id:?}: {err:?}"
        );
    }

    let nodes = vec![structure_node("n1"), structure_node("n2")];
    for bad_wire_id in [" w1", "", "w\u{7}1"] {
        let err = validate_topology_structure(&nodes, &[structure_wire(bad_wire_id, "n1", "n2")])
            .expect_err("a wire id must classify verbatim");
        assert!(
            matches!(
                err,
                TopologyError::TopologyValidation {
                    ref code,
                    node_id: None,
                    ref wire_id,
                    ..
                } if code == "invalid-identity" && wire_id.as_deref() == Some(bad_wire_id)
            ),
            "{bad_wire_id:?}: {err:?}"
        );
    }

    for (from, to, bad_endpoint) in [
        (" n1", "n2", " n1"),
        ("n1", "n2 ", "n2 "),
        ("n1", "", ""),
        ("n1", "n\u{7}2", "n\u{7}2"),
    ] {
        let err = validate_topology_structure(&nodes, &[structure_wire("w1", from, to)])
            .expect_err("a wire endpoint must classify verbatim");
        assert!(
            matches!(
                err,
                TopologyError::TopologyValidation {
                    ref code,
                    ref node_id,
                    ref wire_id,
                    ..
                } if code == "invalid-identity"
                    && node_id.as_deref() == Some(bad_endpoint)
                    && wire_id.as_deref() == Some("w1")
            ),
            "{bad_endpoint:?}: {err:?}"
        );
    }

    // An exact but unknown endpoint keeps the existing structural
    // refusal; only malformed spellings move to invalid-identity.
    let err = validate_topology_structure(&nodes, &[structure_wire("w1", "n1", "ghost")])
        .expect_err("a ghost endpoint must still refuse");
    assert!(
        matches!(err, TopologyError::Internal(ref m) if m.contains("unknown to_node_id")),
        "{err:?}"
    );
}
