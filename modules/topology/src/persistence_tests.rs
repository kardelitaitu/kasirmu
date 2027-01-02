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
fn reserved_recovery_segment_cannot_name_a_branch_diagram() {
    // The recovery journal lives at `oz-pos/topology/apply-recovery`,
    // exactly the key `topology_setting_key` derives for a branch
    // named `apply-recovery`. Two logical records sharing one
    // settings key corrupts both: persisting the journal overwrites
    // that branch's diagram, and a save carrying a request ledger
    // clears the recovery key inside its transaction -- deleting the
    // envelope it just wrote, so the next save re-mints revision 1
    // against the surviving revision row. The reserved segment must
    // refuse as a branch id, and the diagram write doors must refuse
    // the journal key itself, leaving the journal byte-identical.
    let conn = conn();
    let journal = "{\"journal\":true}";
    kasirmu_core::Settings::set(&conn, TOPOLOGY_APPLY_RECOVERY_KEY, journal).unwrap();

    let err = topology_setting_key(Some("apply-recovery")).unwrap_err();
    assert!(matches!(err, TopologyError::Invalid(_)), "{err:?}");
    // Neighbouring segments are ordinary branch ids: only the exact
    // journal segment is reserved.
    for branch in ["apply-request", "apply-recovery-2", "template"] {
        let key = topology_setting_key(Some(branch)).unwrap();
        assert_ne!(key, TOPOLOGY_APPLY_RECOVERY_KEY, "branch {branch}");
    }

    let node = serde_json::json!({"id": "store-1", "type": "store", "name": "store-1", "x": 0.0, "y": 0.0});
    let err = save_topology_json_at_key_with_revision(
        &conn,
        vec![node],
        vec![],
        TOPOLOGY_APPLY_RECOVERY_KEY,
        &[],
        None,
        Some(("oz-pos/topology/apply-request/req-1", "fingerprint-1")),
        None,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, TopologyError::Invalid(_)), "{err:?}");
    assert_eq!(
        kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY)
            .unwrap()
            .as_deref(),
        Some(journal),
        "a refused save must not move the recovery journal"
    );

    for previous in [None, Some("{\"revision\":1}")] {
        let err =
            restore_topology_setting(&conn, TOPOLOGY_APPLY_RECOVERY_KEY, previous).unwrap_err();
        assert!(matches!(err, TopologyError::Invalid(_)), "{err:?}");
        assert_eq!(
            kasirmu_core::Settings::get(&conn, TOPOLOGY_APPLY_RECOVERY_KEY)
                .unwrap()
                .as_deref(),
            Some(journal),
            "a refused restore must not move the recovery journal"
        );
    }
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
fn restore_topology_setting_keeps_the_runtime_plan_paired_with_the_diagram() {
    // Save and replication write diagram + compiled runtime plan as one
    // atomic pair, and the KDS/stock-routing consumers read only the
    // plan. Compensation restoring the diagram alone would leave those
    // consumers routing by the compensated-away topology (a legacy
    // recovery journal with no desired_topology reaches exactly this
    // restore after a crash past the global commit).
    let conn = conn();
    let key = topology_setting_key(Some("main")).unwrap();
    let runtime_key = topology_runtime_setting_key(&key).unwrap();
    let stale_plan = serde_json::json!({
        "schema_version": 1,
        "branch_id": "main",
        "routes": [{"wire_id": "w-new", "target_instance_id": "ws-compensated"}],
    })
    .to_string();
    kasirmu_core::Settings::set(&conn, &runtime_key, &stale_plan).unwrap();

    let previous = serde_json::json!({
        "schema_version": 1,
        "revision": 3,
        "nodes": [
            {"id": "store-1", "type": "store"},
            {"id": "ws-previous", "type": "warehouse"},
        ],
        "wires": [{
            "id": "w-old",
            "from_node_id": "store-1",
            "to_node_id": "ws-previous",
            "from_port_id": "stock-out",
            "to_port_id": "stock-in",
            "relationship_type": "stock-routing",
        }],
    })
    .to_string();
    restore_topology_setting(&conn, &key, Some(&previous)).unwrap();
    assert_eq!(
        kasirmu_core::Settings::get(&conn, &key).unwrap().as_deref(),
        Some(previous.as_str()),
        "the exact previous bytes are restored"
    );
    let plan: Value = serde_json::from_str(
        &kasirmu_core::Settings::get(&conn, &runtime_key)
            .unwrap()
            .expect("a restored diagram keeps a runtime plan"),
    )
    .unwrap();
    assert_eq!(plan["branch_id"], "main");
    assert_eq!(plan["routes"][0]["wire_id"], "w-old");
    assert_eq!(plan["routes"][0]["target_instance_id"], "ws-previous");

    // No previous diagram (first Apply compensated): the plan goes too,
    // or routing keeps targeting the deleted creations.
    restore_topology_setting(&conn, &key, None).unwrap();
    assert_eq!(kasirmu_core::Settings::get(&conn, &key).unwrap(), None);
    assert_eq!(
        kasirmu_core::Settings::get(&conn, &runtime_key).unwrap(),
        None,
        "no diagram means no runtime plan routing by it"
    );

    // A legacy previous envelope with no compilable graph still restores
    // byte-for-byte, but must not keep a stale plan either.
    kasirmu_core::Settings::set(&conn, &runtime_key, &stale_plan).unwrap();
    restore_topology_setting(&conn, &key, Some("{\"legacy\":true}")).unwrap();
    assert_eq!(
        kasirmu_core::Settings::get(&conn, &key).unwrap().as_deref(),
        Some("{\"legacy\":true}")
    );
    assert_eq!(
        kasirmu_core::Settings::get(&conn, &runtime_key).unwrap(),
        None
    );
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

// ── Warehouse quota / capacity pins ────────────────────────────
// Manual-mutant survivors (2026-12-31): the quota boundary and the
// whole capacity gate could be inverted or deleted arm by arm
// without any test in this crate noticing. These pins assert the
// exact refusal variant/code/ids at each boundary.

fn quota_node(id: &str, node_type: &str) -> Value {
    serde_json::json!({"id": id, "type": node_type})
}

#[test]
fn warehouse_quota_boundary_is_exactly_the_tier_limit() {
    use kasirmu_core::subscription::SubscriptionTier;
    // Free allows zero warehouses: zero is inside the quota, one is
    // over it, and non-warehouse nodes never count toward it.
    assert!(validate_warehouse_quota(&[], &SubscriptionTier::Free).is_ok());
    let stores = vec![quota_node("s1", "store"), quota_node("s2", "workspace")];
    assert!(validate_warehouse_quota(&stores, &SubscriptionTier::Free).is_ok());
    let one = vec![quota_node("s1", "store"), quota_node("w1", "warehouse")];
    let err = validate_warehouse_quota(&one, &SubscriptionTier::Free).unwrap_err();
    assert!(matches!(err, TopologyError::PermissionDenied(_)), "{err:?}");
    // Unlimited tiers admit any count.
    let many: Vec<Value> = (0..5)
        .map(|i| quota_node(&format!("w{i}"), "warehouse"))
        .collect();
    assert!(validate_warehouse_quota(&many, &SubscriptionTier::Premium).is_ok());
    assert!(validate_warehouse_quota(&many, &SubscriptionTier::Enterprise).is_ok());
}

fn capacity_warehouse(id: &str, stock: f64, capacity: f64) -> Value {
    serde_json::json!({
        "id": id,
        "type": "warehouse",
        "metadata": {"stock": stock, "capacity": capacity},
    })
}

fn route_wire(id: &str, to: &str, port: &str, relationship: &str) -> Value {
    serde_json::json!({
        "id": id,
        "to_node_id": to,
        "to_port_id": port,
        "relationship_type": relationship,
    })
}

fn capacity_err(nodes: &[Value], wires: &[Value]) -> TopologyError {
    use kasirmu_core::subscription::SubscriptionTier;
    validate_warehouse_capacity(nodes, wires, &SubscriptionTier::Premium, &[]).unwrap_err()
}

#[test]
fn warehouse_at_or_over_capacity_refuses_an_operational_route() {
    use kasirmu_core::subscription::SubscriptionTier;
    // Exactly at capacity is full: an operational route into it
    // refuses, naming the warehouse, wire and port.
    for stock in [10.0, 11.0] {
        let nodes = vec![capacity_warehouse("w1", stock, 10.0)];
        for (port, relationship) in [
            ("stock-in", "stock-routing"),
            ("transfer-in", "inventory-transfer"),
        ] {
            let wires = vec![route_wire("wire-1", "w1", port, relationship)];
            let err = capacity_err(&nodes, &wires);
            assert!(
                matches!(
                    err,
                    TopologyError::TopologyValidation {
                        ref code,
                        ref node_id,
                        ref wire_id,
                        ref port_id,
                        ..
                    } if code == "warehouse-at-capacity"
                        && node_id.as_deref() == Some("w1")
                        && wire_id.as_deref() == Some("wire-1")
                        && port_id.as_deref() == Some(port)
                ),
                "stock {stock} via {port}/{relationship}: {err:?}"
            );
        }
    }
    // Full but unrouted is not a refusal, and neither is a route
    // that is not operational (wrong port, wrong relationship, or
    // addressed to a different warehouse).
    let nodes = vec![capacity_warehouse("w1", 10.0, 10.0)];
    assert!(validate_warehouse_capacity(&nodes, &[], &SubscriptionTier::Premium, &[]).is_ok());
    for wires in [
        vec![route_wire("wire-1", "w1", "location-in", "stock-routing")],
        vec![route_wire("wire-1", "w1", "stock-in", "location")],
        vec![route_wire("wire-1", "w2", "stock-in", "stock-routing")],
    ] {
        assert!(
            validate_warehouse_capacity(&nodes, &wires, &SubscriptionTier::Premium, &[]).is_ok(),
            "{wires:?}"
        );
    }
}

#[test]
fn warehouse_below_capacity_requires_an_operational_route() {
    use kasirmu_core::subscription::SubscriptionTier;
    let nodes = vec![capacity_warehouse("w1", 5.0, 10.0)];
    // No route at all refuses as missing stock routing.
    let err = capacity_err(&nodes, &[]);
    assert!(
        matches!(
            err,
            TopologyError::TopologyValidation {
                ref code,
                ref node_id,
                wire_id: None,
                port_id: None,
                ..
            } if code == "warehouse-missing-stock-routing"
                && node_id.as_deref() == Some("w1")
        ),
        "{err:?}"
    );
    // Either operational pairing satisfies the requirement.
    for (port, relationship) in [
        ("stock-in", "stock-routing"),
        ("transfer-in", "inventory-transfer"),
    ] {
        let wires = vec![route_wire("wire-1", "w1", port, relationship)];
        assert!(
            validate_warehouse_capacity(&nodes, &wires, &SubscriptionTier::Premium, &[]).is_ok(),
            "{port}/{relationship}"
        );
    }
    // A non-operational wire, or one addressed elsewhere, does not.
    for wires in [
        vec![route_wire("wire-1", "w1", "location-in", "stock-routing")],
        vec![route_wire("wire-1", "w1", "stock-in", "location")],
        vec![route_wire("wire-1", "w2", "stock-in", "stock-routing")],
    ] {
        let err = capacity_err(&nodes, &wires);
        assert!(
            matches!(
                err,
                TopologyError::TopologyValidation { ref code, .. }
                    if code == "warehouse-missing-stock-routing"
            ),
            "{wires:?}: {err:?}"
        );
    }
    // The branch-scoped dismissal suppresses only its own warehouse.
    let dismissed = vec!["node:w1:topology-validation-warehouse-missing-stock-routing".to_string()];
    assert!(
        validate_warehouse_capacity(&nodes, &[], &SubscriptionTier::Premium, &dismissed).is_ok()
    );
    let other = vec!["node:w2:topology-validation-warehouse-missing-stock-routing".to_string()];
    assert!(validate_warehouse_capacity(&nodes, &[], &SubscriptionTier::Premium, &other).is_err());
}

#[test]
fn warehouse_capacity_gate_applies_only_to_capacity_aware_tiers() {
    use kasirmu_core::subscription::SubscriptionTier;
    let nodes = vec![capacity_warehouse("w1", 5.0, 10.0)];
    for tier in [SubscriptionTier::Free, SubscriptionTier::Plus] {
        assert!(
            validate_warehouse_capacity(&nodes, &[], &tier, &[]).is_ok(),
            "{tier:?}"
        );
    }
    for tier in [
        SubscriptionTier::Pro,
        SubscriptionTier::Premium,
        SubscriptionTier::Enterprise,
    ] {
        assert!(
            validate_warehouse_capacity(&nodes, &[], &tier, &[]).is_err(),
            "{tier:?}"
        );
    }
    // No stock/capacity metadata, and non-warehouse nodes, are
    // outside the gate even on a capacity-aware tier.
    let bare = vec![
        serde_json::json!({"id": "w1", "type": "warehouse"}),
        serde_json::json!({"id": "w2", "type": "warehouse", "metadata": {"stock": 5}}),
        serde_json::json!({"id": "w3", "type": "warehouse", "metadata": {"capacity": 10}}),
        serde_json::json!({
            "id": "s1", "type": "store",
            "metadata": {"stock": 5, "capacity": 10},
        }),
    ];
    assert!(validate_warehouse_capacity(&bare, &[], &SubscriptionTier::Premium, &[]).is_ok());
}

#[test]
fn warehouse_negative_stock_metadata_refuses_on_every_tier() {
    use kasirmu_core::subscription::SubscriptionTier;
    // The editor inputs refuse negative stock/capacity/threshold
    // (whole numbers >= 0), but a direct IPC caller bypasses the
    // editor: negative stock fabricates room (a route is admitted
    // into a warehouse whose real stock is unknown), a negative
    // capacity paired with a more-negative stock does the same, and
    // a negative low-stock threshold silently disables the low-stock
    // warning. Present numeric metadata must therefore be finite and
    // non-negative at this backend door, on every tier and even when
    // only one of the fields is carried; routing enforcement itself
    // stays Pro+.
    let route = vec![route_wire("wire-1", "w1", "stock-in", "stock-routing")];
    let invalid = [
        // Negative stock fabricates room under a real capacity.
        capacity_warehouse("w1", -1.0, 10.0),
        // Both negative: stock < capacity reads as "has room".
        capacity_warehouse("w1", -10.0, -5.0),
        // Negative capacity alone is an impossible warehouse.
        capacity_warehouse("w1", 5.0, -10.0),
        // A single carried field is still validated on its own.
        serde_json::json!({"id": "w1", "type": "warehouse", "metadata": {"stock": -1}}),
        serde_json::json!({"id": "w1", "type": "warehouse", "metadata": {"capacity": -1}}),
        // Negative threshold disables the low-stock warning.
        serde_json::json!({
            "id": "w1", "type": "warehouse",
            "metadata": {"stock": 5, "capacity": 10, "lowStockThreshold": -1},
        }),
    ];
    for node in &invalid {
        for tier in [SubscriptionTier::Free, SubscriptionTier::Premium] {
            let err = validate_warehouse_capacity(std::slice::from_ref(node), &route, &tier, &[])
                .unwrap_err();
            assert!(
                matches!(
                    err,
                    TopologyError::TopologyValidation {
                        ref code,
                        ref node_id,
                        ..
                    } if code == "warehouse-invalid-capacity-metadata"
                        && node_id.as_deref() == Some("w1")
                ),
                "{node} on {tier:?}: {err:?}"
            );
        }
    }

    // Zero is a legitimate value, not an invalid one: an empty
    // warehouse with room routes fine, a zero-capacity warehouse is
    // simply full, and a zero threshold is a real setting.
    let empty = vec![serde_json::json!({
        "id": "w1", "type": "warehouse",
        "metadata": {"stock": 0, "capacity": 10, "lowStockThreshold": 0},
    })];
    assert!(validate_warehouse_capacity(&empty, &route, &SubscriptionTier::Premium, &[]).is_ok());
    let zero_capacity = vec![capacity_warehouse("w1", 0.0, 0.0)];
    let err = capacity_err(&zero_capacity, &route);
    assert!(
        matches!(
            err,
            TopologyError::TopologyValidation { ref code, .. }
                if code == "warehouse-at-capacity"
        ),
        "{err:?}"
    );
    assert!(
        validate_warehouse_capacity(&zero_capacity, &[], &SubscriptionTier::Premium, &[]).is_ok()
    );

    // Non-warehouse metadata is arbitrary and stays outside the gate.
    let store = vec![serde_json::json!({
        "id": "s1", "type": "store",
        "metadata": {"stock": -1, "capacity": -1},
    })];
    assert!(validate_warehouse_capacity(&store, &route, &SubscriptionTier::Premium, &[]).is_ok());

    // Non-finite numbers have no JSON spelling: an overflowing
    // exponent either refuses at parse or must refuse at this gate,
    // never read as room. (A JS Infinity arrives as null, which is
    // the deliberate non-numeric skip pinned at the bridge door.)
    let raw = r#"{"id":"w1","type":"warehouse","metadata":{"stock":1e999,"capacity":10}}"#;
    if let Ok(node) = serde_json::from_str::<Value>(raw) {
        let err = validate_warehouse_capacity(&[node], &route, &SubscriptionTier::Premium, &[])
            .unwrap_err();
        assert!(
            matches!(
                err,
                TopologyError::TopologyValidation { ref code, .. }
                    if code == "warehouse-invalid-capacity-metadata"
            ),
            "{err:?}"
        );
    }
}

// ── Semantic ownership registry verdicts ───────────────────────
// Manual-mutant survivor (2026-12-31, Agent #3): inverting the
// registry EXISTS verdict in `validate_semantic_ownership_in`
// passed this crate's whole suite — the only pins lived behind the
// bridge wrapper. The module owns the gate now, so the verdicts are
// pinned here: unknown in every registry refuses, present in ANY
// registry passes, and no registries at all fails closed.

fn ownership_graph(profile_id: &str) -> (Vec<Value>, Vec<Value>) {
    let mut branch = serde_json::json!({
        "id": "branch", "type": "branch-location", "name": "branch",
        "x": 0.0, "y": 0.0,
    });
    branch["store_profile_id"] = Value::String(profile_id.into());
    let nodes = vec![
        branch,
        serde_json::json!({"id": "ws-1", "type": "workspace", "name": "ws-1", "x": 0.0, "y": 0.0}),
    ];
    let wires = vec![serde_json::json!({
        "id": "wire-1", "from_node_id": "branch", "to_node_id": "ws-1",
        "direction": "one-way", "from_port_id": "location-out",
        "to_port_id": "location-in", "relationship_type": "location",
    })];
    (nodes, wires)
}

#[test]
fn semantic_ownership_registry_verdicts_are_exact() {
    let global = conn();
    let store_db = conn();
    let (nodes, wires) = ownership_graph("branch-1");

    // Unknown in every registry: refuse, naming the profile.
    let err = validate_semantic_ownership_in(&[&global, &store_db], &nodes, &wires).unwrap_err();
    assert!(
        matches!(
            err,
            TopologyError::TopologyValidation { ref code, ref message, .. }
                if code == "unknown-branch-location" && message.contains("branch-1")
        ),
        "{err:?}"
    );
    // No registries at all fails closed the same way, never Ok.
    let err = validate_semantic_ownership_in(&[], &nodes, &wires).unwrap_err();
    assert!(
        matches!(
            err,
            TopologyError::TopologyValidation { ref code, .. }
                if code == "unknown-branch-location"
        ),
        "{err:?}"
    );

    // Present only in the SECOND registry passes (ADR #7: scoped
    // branch profiles live in the session store database).
    store_db
        .execute(
            "INSERT INTO locations (id, name) VALUES ('branch-1', 'Branch One')",
            [],
        )
        .unwrap();
    validate_semantic_ownership_in(&[&global, &store_db], &nodes, &wires).unwrap();
    // …while the global registry alone still refuses it.
    assert!(validate_semantic_ownership(&global, &nodes, &wires).is_err());
    validate_semantic_ownership(&store_db, &nodes, &wires).unwrap();
}

#[test]
fn stale_expected_revision_conflicts_in_both_directions() {
    // Manual-mutant survivor (2026-12-31, Agent #3): weakening the
    // save guard to `expected > current` passed the suite, so a
    // STALE writer (expected behind current) could silently
    // overwrite a newer envelope — the lost-update the IMMEDIATE
    // transaction exists to prevent. Both directions must refuse
    // with `topology-revision-conflict` and write nothing.
    let conn = conn();
    let key = topology_setting_key(Some("main")).unwrap();
    let node =
        |id: &str| serde_json::json!({"id": id, "type": "store", "name": id, "x": 0.0, "y": 0.0});
    let save = |expected: u64, id: &str| {
        save_topology_json_at_key_with_revision(
            &conn,
            vec![node(id)],
            vec![],
            &key,
            &[],
            Some(expected),
            None,
            None,
            None,
        )
    };
    assert_eq!(save(0, "store-1").unwrap(), 1);
    let stored = kasirmu_core::Settings::get(&conn, &key).unwrap();

    for stale in [0u64, 2] {
        let err = save(stale, "store-2").unwrap_err();
        assert!(
            matches!(
                err,
                TopologyError::TopologyValidation { ref code, .. }
                    if code == "topology-revision-conflict"
            ),
            "expected {stale}: {err:?}"
        );
        assert_eq!(
            kasirmu_core::Settings::get(&conn, &key).unwrap(),
            stored,
            "a conflicted save must not move the envelope"
        );
        assert_eq!(current_topology_revision(&conn, &key).unwrap(), 1);
    }
    // The matching expectation still saves and bumps exactly once.
    assert_eq!(save(1, "store-2").unwrap(), 2);
}

#[test]
fn topology_structure_refuses_duplicate_wires_and_unknown_ports() {
    // Manual-mutant survivors (2026-12-31, Agent #3): deleting the
    // duplicate-wire check, or checking only `from_port` for
    // Unknown, both passed the suite. A duplicated wire id makes
    // runtime-plan routing ambiguous; an unknown port on either
    // end is a corrupt diagram that must refuse at the gate.
    let nodes = vec![structure_node("n1"), structure_node("n2")];

    let dup = vec![
        structure_wire("w1", "n1", "n2"),
        structure_wire("w1", "n2", "n1"),
    ];
    let err = validate_topology_structure(&nodes, &dup).unwrap_err();
    assert!(
        matches!(err, TopologyError::Internal(ref m) if m.contains("duplicate wire id: w1")),
        "{err:?}"
    );

    for (from_port, to_port) in [
        (Some(PortName::Unknown), None),
        (None, Some(PortName::Unknown)),
        (Some(PortName::Right), Some(PortName::Unknown)),
    ] {
        let mut wire = structure_wire("w1", "n1", "n2");
        wire.from_port = from_port;
        wire.to_port = to_port;
        let err = validate_topology_structure(&nodes, &[wire]).unwrap_err();
        assert!(
            matches!(err, TopologyError::Internal(ref m) if m.contains("unknown port")),
            "{err:?}"
        );
    }

    // Known ports on both ends still pass.
    let mut wire = structure_wire("w1", "n1", "n2");
    wire.from_port = Some(PortName::Right);
    wire.to_port = Some(PortName::Left);
    validate_topology_structure(&nodes, &[wire]).unwrap();
}

#[tokio::test]
async fn compensate_deletes_only_rows_matching_the_creation_payload() {
    // AGENT3-1638-TOPOLOGY-RECOVERY-COMPENSATION-01: the recovery journal
    // is persisted before workspace CRUD, so a crash before the journal
    // is cleared can replay compensation for a creation that merely
    // collided with a pre-existing workspace. That row must survive;
    // only a row still matching what the creation would have inserted
    // may be deleted.
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-topology-compensate-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let manager = StoreDatabaseManager::new(dir.clone(), kasirmu_core::migrations::ALL);
    {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        kasirmu_core::migrations::seed_provisioned_baseline(&db);
        // Pre-existing workspace the duplicate creation collided with:
        // same id/type/store, different payload.
        db.execute(
            "INSERT INTO workspace_instances \
             (id, type_key, location_id, name, description, colour, purpose_key, status, last_accessed_at) \
             VALUES ('ws-pre-existing', 'store-pos', 'default', 'Original Till', 'keep me', '#123456', 'retail', 'active', \
                     strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            [],
        )
        .unwrap();
        // Row exactly as the Apply CRUD insert would have written it for
        // the creation below (name trimmed, absent description stored as
        // empty, absent purpose stored as 'general', status 'active').
        db.execute(
            "INSERT INTO workspace_instances \
             (id, type_key, location_id, name, description, colour, purpose_key, status, last_accessed_at) \
             VALUES ('ws-created', 'store-pos', 'default', 'Created Till', '', NULL, 'general', 'active', \
                     strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            [],
        )
        .unwrap();
    }
    let creations = vec![
        CreateInstanceRequest {
            id: "ws-pre-existing".into(),
            type_key: "store-pos".into(),
            store_id: "default".into(),
            name: "Duplicate Till".into(),
            purpose_key: None,
            description: None,
            colour: None,
        },
        CreateInstanceRequest {
            id: "ws-created".into(),
            type_key: "store-pos".into(),
            store_id: "default".into(),
            name: "  Created Till  ".into(),
            purpose_key: None,
            description: None,
            colour: None,
        },
    ];
    compensate_workspace_diff(&manager, "default", &creations, &[])
        .await
        .unwrap();
    let names: Vec<(String, String)> = {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        let mut stmt = db
            .prepare(
                "SELECT id, name FROM workspace_instances \
                 WHERE id IN ('ws-pre-existing', 'ws-created') ORDER BY id",
            )
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    drop(manager);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        names,
        vec![("ws-pre-existing".to_string(), "Original Till".to_string())],
        "pre-existing mismatched workspace must survive compensation while the matching created row is deleted"
    );
}

#[tokio::test]
async fn compensate_deletes_no_row_differing_in_a_single_creation_field() {
    // Twin/mutation follow-up to c4e353787: the earlier pin varied
    // several fields at once, so dropping any single DELETE predicate
    // still passed. Each row below differs from the creation payload in
    // exactly one field -- including bound_location_id, which the Apply
    // CRUD insert never sets (a pre-existing bound workspace matching
    // every compared field must not be destroyed) -- so every predicate
    // is load-bearing. Only the exact-match row may be deleted.
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-topology-compensate-matrix-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let manager = StoreDatabaseManager::new(dir.clone(), kasirmu_core::migrations::ALL);
    // (id, type_key, location_id, name, description, colour, purpose, status, bound)
    type WorkspaceRow = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        Option<&'static str>,
        &'static str,
        &'static str,
        Option<&'static str>,
    );
    let rows: [WorkspaceRow; 9] = [
        (
            "ws-exact",
            "store-pos",
            "default",
            "Till",
            "",
            None,
            "general",
            "active",
            None,
        ),
        (
            "ws-bound",
            "store-pos",
            "default",
            "Till",
            "",
            None,
            "general",
            "active",
            Some("inv-1"),
        ),
        (
            "ws-type", "admin", "default", "Till", "", None, "general", "active", None,
        ),
        (
            "ws-location",
            "store-pos",
            "other",
            "Till",
            "",
            None,
            "general",
            "active",
            None,
        ),
        (
            "ws-name",
            "store-pos",
            "default",
            "Other Till",
            "",
            None,
            "general",
            "active",
            None,
        ),
        (
            "ws-desc",
            "store-pos",
            "default",
            "Till",
            "keep",
            None,
            "general",
            "active",
            None,
        ),
        (
            "ws-colour",
            "store-pos",
            "default",
            "Till",
            "",
            Some("#111111"),
            "general",
            "active",
            None,
        ),
        (
            "ws-purpose",
            "store-pos",
            "default",
            "Till",
            "",
            None,
            "retail",
            "active",
            None,
        ),
        (
            "ws-status",
            "store-pos",
            "default",
            "Till",
            "",
            None,
            "general",
            "archived",
            None,
        ),
    ];
    {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        kasirmu_core::migrations::seed_provisioned_baseline(&db);
        db.execute(
            "INSERT INTO locations (id, name, is_primary) VALUES ('other', 'Other', 0)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO inventory_locations (id, name) VALUES ('inv-1', 'Store Inventory')",
            [],
        )
        .unwrap();
        for (id, type_key, location_id, name, description, colour, purpose, status, bound) in rows {
            db.execute(
                "INSERT INTO workspace_instances \
                 (id, type_key, location_id, name, description, colour, purpose_key, status, bound_location_id, last_accessed_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, \
                         strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                rusqlite::params![
                    id, type_key, location_id, name, description, colour, purpose, status, bound
                ],
            )
            .unwrap();
        }
    }
    let creations: Vec<CreateInstanceRequest> = rows
        .iter()
        .map(|(id, ..)| CreateInstanceRequest {
            id: (*id).into(),
            type_key: "store-pos".into(),
            store_id: "default".into(),
            // Padded: the insert trims, so the stored exact row is "Till".
            name: "  Till  ".into(),
            purpose_key: None,
            description: None,
            colour: None,
        })
        .collect();
    compensate_workspace_diff(&manager, "default", &creations, &[])
        .await
        .unwrap();
    let survivors: Vec<String> = {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        let mut stmt = db
            .prepare("SELECT id FROM workspace_instances WHERE id LIKE 'ws-%' ORDER BY id")
            .unwrap();
        stmt.query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    drop(manager);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        survivors,
        vec![
            "ws-bound",
            "ws-colour",
            "ws-desc",
            "ws-location",
            "ws-name",
            "ws-purpose",
            "ws-status",
            "ws-type"
        ],
        "only the exact creation-matching row may be deleted"
    );
}

#[tokio::test]
async fn compensate_snapshot_restore_preserves_fields_apply_never_writes() {
    // Apply CRUD writes name + purpose on update and status on archive;
    // it never writes description or colour (update passes None/None).
    // Snapshot compensation rewriting those two columns can only clobber
    // an edit made after the snapshot (e.g. between crash and recovery),
    // never undo an Apply write.
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-topology-compensate-snapshot-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let manager = StoreDatabaseManager::new(dir.clone(), kasirmu_core::migrations::ALL);
    {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        kasirmu_core::migrations::seed_provisioned_baseline(&db);
        db.execute(
            "INSERT INTO workspace_instances \
             (id, type_key, location_id, name, description, colour, purpose_key, status, last_accessed_at) \
             VALUES ('ws-snap', 'store-pos', 'default', 'Applied Name', 'edited later', '#abcdef', 'retail', 'archived', \
                     strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            [],
        )
        .unwrap();
    }
    let snapshots = vec![WorkspaceApplySnapshot {
        id: "ws-snap".into(),
        name: "Original Name".into(),
        description: "original".into(),
        colour: None,
        purpose_key: "general".into(),
        status: "active".into(),
    }];
    compensate_workspace_diff(&manager, "default", &[], &snapshots)
        .await
        .unwrap();
    let row: (String, String, Option<String>, String, String) = {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT name, description, colour, purpose_key, status \
             FROM workspace_instances WHERE id = 'ws-snap'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap()
    };
    drop(manager);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        row,
        (
            "Original Name".to_string(),
            "edited later".to_string(),
            Some("#abcdef".to_string()),
            "general".to_string(),
            "active".to_string()
        ),
        "name/purpose/status restore; description/colour are outside the Apply footprint"
    );
}

#[test]
fn semantic_ownership_profile_identity_is_exact_under_loose_collation() {
    // The revision doors pin `COLLATE BINARY` on branch identity so a
    // rebuilt/restored table declaring a loose collation cannot let a
    // case-variant spelling read another branch's history. The
    // ownership registry lookup is the same identity question one
    // door earlier: under `COLLATE NOCASE` a diagram naming profile
    // `BRANCH-1` must not be vouched for by the distinct stored
    // profile `branch-1`, or Apply publishes routing for a branch
    // profile that does not exactly exist.
    let registry = rusqlite::Connection::open_in_memory().unwrap();
    registry
        .execute_batch(
            "CREATE TABLE locations (id TEXT PRIMARY KEY COLLATE NOCASE, name TEXT NOT NULL);
             INSERT INTO locations (id, name) VALUES ('branch-1', 'Branch One');",
        )
        .unwrap();

    let (nodes, wires) = ownership_graph("BRANCH-1");
    let err = validate_semantic_ownership(&registry, &nodes, &wires).unwrap_err();
    assert!(
        matches!(
            err,
            TopologyError::TopologyValidation { ref code, .. }
                if code == "unknown-branch-location"
        ),
        "case-variant profile must refuse as unknown, got {err:?}"
    );

    // The exact spelling still passes: the pin narrows identity, it
    // does not break the registry.
    let (nodes, wires) = ownership_graph("branch-1");
    validate_semantic_ownership(&registry, &nodes, &wires).unwrap();
}

#[tokio::test]
async fn compensate_workspace_identity_is_exact_under_loose_collation() {
    // Compensation is destructive: it deletes created rows and
    // rewrites snapshotted ones. Under a rebuilt table declaring
    // `COLLATE NOCASE` on the id, a journal naming `WS-CREATED` /
    // `WS-SNAP` must not delete or rewrite the distinct stored
    // workspaces `ws-created` / `ws-snap`; only the exact identity
    // may be compensated.
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-topology-compensate-collation-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let manager = StoreDatabaseManager::new(dir.clone(), kasirmu_core::migrations::ALL);
    {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        kasirmu_core::migrations::seed_provisioned_baseline(&db);
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             CREATE TABLE workspace_instances_loose (
                 id TEXT PRIMARY KEY COLLATE NOCASE,
                 type_key TEXT NOT NULL,
                 location_id TEXT NOT NULL,
                 name TEXT NOT NULL,
                 description TEXT NOT NULL DEFAULT '',
                 colour TEXT,
                 purpose_key TEXT NOT NULL DEFAULT 'general',
                 status TEXT NOT NULL DEFAULT 'active',
                 bound_location_id TEXT,
                 last_accessed_at TEXT,
                 updated_at TEXT
             );
             DROP TABLE workspace_instances;
             ALTER TABLE workspace_instances_loose RENAME TO workspace_instances;
             INSERT INTO workspace_instances
                 (id, type_key, location_id, name, description, colour, purpose_key, status)
             VALUES
                 ('ws-created', 'store-pos', 'default', 'Created Till', '', NULL, 'general', 'active'),
                 ('ws-snap', 'store-pos', 'default', 'Applied Name', '', NULL, 'retail', 'archived');",
        )
        .unwrap();
    }
    // The snapshot read is the same identity question: a
    // case-variant update id must not snapshot the stored row.
    let variant = vec![UpdateInstanceRequest {
        id: "WS-SNAP".into(),
        name: "Renamed".into(),
        purpose_key: None,
    }];
    assert!(
        snapshot_workspace_rows(&manager, "default", &variant, &[])
            .await
            .is_err(),
        "case-variant snapshot id must not read the stored workspace"
    );
    let exact = vec![UpdateInstanceRequest {
        id: "ws-snap".into(),
        name: "Renamed".into(),
        purpose_key: None,
    }];
    let snapped = snapshot_workspace_rows(&manager, "default", &exact, &[])
        .await
        .unwrap();
    assert_eq!(snapped.len(), 1);
    assert_eq!(snapped[0].id, "ws-snap");

    let creations = vec![CreateInstanceRequest {
        id: "WS-CREATED".into(),
        type_key: "store-pos".into(),
        store_id: "default".into(),
        name: "Created Till".into(),
        purpose_key: None,
        description: None,
        colour: None,
    }];
    let snapshots = vec![WorkspaceApplySnapshot {
        id: "WS-SNAP".into(),
        name: "Original Name".into(),
        description: String::new(),
        colour: None,
        purpose_key: "general".into(),
        status: "active".into(),
    }];
    compensate_workspace_diff(&manager, "default", &creations, &snapshots)
        .await
        .unwrap();
    let rows: Vec<(String, String, String, String)> = {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        let mut stmt = db
            .prepare(
                "SELECT id, name, purpose_key, status FROM workspace_instances \
                 WHERE id COLLATE BINARY IN ('ws-created', 'ws-snap') ORDER BY id",
            )
            .unwrap();
        stmt.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    };
    drop(manager);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        rows,
        vec![
            (
                "ws-created".to_string(),
                "Created Till".to_string(),
                "general".to_string(),
                "active".to_string()
            ),
            (
                "ws-snap".to_string(),
                "Applied Name".to_string(),
                "retail".to_string(),
                "archived".to_string()
            ),
        ],
        "case-variant journal identities must not delete or rewrite stored workspaces"
    );
}

#[tokio::test]
async fn duplicate_workspace_rows_refuse_snapshot_and_compensation_without_mutating() {
    // The revision doors refuse duplicate (branch, revision) rows
    // instead of first-row-wins or mutating both twins. The workspace
    // compensation doors are the same identity question with a
    // destructive write behind it: two rows carrying one workspace id
    // (possible only without the PRIMARY KEY, e.g. a rebuilt/restored
    // table) must not let the snapshot read pick whichever twin it
    // visits first, the snapshot restore rewrite BOTH twins to one
    // snapshot, or the creation delete destroy both identical rows
    // when only one can be the row this Apply created. Refuse whole,
    // mutate nothing, and let compensation proceed once the identity
    // is unambiguous again.
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-topology-compensate-duplicate-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let manager = StoreDatabaseManager::new(dir.clone(), kasirmu_core::migrations::ALL);
    {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        kasirmu_core::migrations::seed_provisioned_baseline(&db);
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             CREATE TABLE workspace_instances_dup (
                 id TEXT,
                 type_key TEXT NOT NULL,
                 location_id TEXT NOT NULL,
                 name TEXT NOT NULL,
                 description TEXT NOT NULL DEFAULT '',
                 colour TEXT,
                 purpose_key TEXT NOT NULL DEFAULT 'general',
                 status TEXT NOT NULL DEFAULT 'active',
                 bound_location_id TEXT,
                 last_accessed_at TEXT,
                 updated_at TEXT
             );
             DROP TABLE workspace_instances;
             ALTER TABLE workspace_instances_dup RENAME TO workspace_instances;
             INSERT INTO workspace_instances
                 (id, type_key, location_id, name, description, colour, purpose_key, status)
             VALUES
                 ('ws-dup', 'store-pos', 'default', 'First Till', '', NULL, 'retail', 'archived'),
                 ('ws-dup', 'store-pos', 'default', 'Second Till', '', NULL, 'general', 'active'),
                 ('ws-created', 'store-pos', 'default', 'Created Till', '', NULL, 'general', 'active'),
                 ('ws-created', 'store-pos', 'default', 'Created Till', '', NULL, 'general', 'active'),
                 ('ws-single', 'store-pos', 'default', 'Single Till', '', NULL, 'general', 'active');",
        )
        .unwrap();
    }
    let updates = vec![UpdateInstanceRequest {
        id: "ws-dup".into(),
        name: "Renamed".into(),
        purpose_key: None,
    }];
    assert!(
        snapshot_workspace_rows(&manager, "default", &updates, &[])
            .await
            .is_err(),
        "duplicate workspace rows must refuse the snapshot instead of first-row-wins"
    );

    let snapshots = vec![WorkspaceApplySnapshot {
        id: "ws-dup".into(),
        name: "Original Till".into(),
        description: String::new(),
        colour: None,
        purpose_key: "general".into(),
        status: "active".into(),
    }];
    // Each arm refuses on its own: a snapshot-only compensation must
    // not rewrite both twins, and a creation-only compensation must
    // not delete both identical rows (nor the unambiguous single
    // row travelling with them).
    assert!(
        compensate_workspace_diff(&manager, "default", &[], &snapshots)
            .await
            .is_err(),
        "duplicate snapshot identity must refuse instead of rewriting both twins"
    );
    let creations = vec![
        CreateInstanceRequest {
            id: "ws-created".into(),
            type_key: "store-pos".into(),
            store_id: "default".into(),
            name: "Created Till".into(),
            purpose_key: None,
            description: None,
            colour: None,
        },
        CreateInstanceRequest {
            id: "ws-single".into(),
            type_key: "store-pos".into(),
            store_id: "default".into(),
            name: "Single Till".into(),
            purpose_key: None,
            description: None,
            colour: None,
        },
    ];
    assert!(
        compensate_workspace_diff(&manager, "default", &creations, &[])
            .await
            .is_err(),
        "duplicate creation identity must refuse instead of deleting both twins"
    );
    assert!(
        compensate_workspace_diff(&manager, "default", &creations, &snapshots)
            .await
            .is_err(),
        "duplicate workspace rows must refuse compensation instead of mutating both twins"
    );
    let rows = |manager: &StoreDatabaseManager| {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        let mut stmt = db
            .prepare(
                "SELECT id, name, purpose_key, status FROM workspace_instances \
                 WHERE id LIKE 'ws-%' ORDER BY id, name",
            )
            .unwrap();
        stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    };
    assert_eq!(
        rows(&manager),
        vec![
            (
                "ws-created".into(),
                "Created Till".into(),
                "general".into(),
                "active".into()
            ),
            (
                "ws-created".into(),
                "Created Till".into(),
                "general".into(),
                "active".into()
            ),
            (
                "ws-dup".into(),
                "First Till".into(),
                "retail".into(),
                "archived".into()
            ),
            (
                "ws-dup".into(),
                "Second Till".into(),
                "general".into(),
                "active".into()
            ),
            (
                "ws-single".into(),
                "Single Till".into(),
                "general".into(),
                "active".into()
            ),
        ],
        "a refused compensation must mutate nothing, not even the unambiguous rows"
    );

    // Once each identity is unambiguous again the same compensation
    // proceeds: the refusal protects the twins, it does not wedge
    // recovery for a repaired table.
    {
        let conn = manager.open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "DELETE FROM workspace_instances WHERE id = 'ws-dup' AND name = 'Second Till';
             DELETE FROM workspace_instances WHERE rowid IN \
                 (SELECT rowid FROM workspace_instances WHERE id = 'ws-created' LIMIT 1);",
        )
        .unwrap();
    }
    compensate_workspace_diff(&manager, "default", &creations, &snapshots)
        .await
        .unwrap();
    let survivors = rows(&manager);
    drop(manager);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        survivors,
        vec![(
            "ws-dup".into(),
            "Original Till".into(),
            "general".into(),
            "active".into()
        )],
        "unambiguous compensation deletes the created rows and restores the snapshot"
    );
}
