//! Slice 18a: topology semantics/persistence doors that had no sibling
//! test file — apply-request key, revision reading, fingerprint/ledger,
//! envelope serialisation/validation, legacy branch ownership, and the
//! foundation-error mapping. Mounted beside `semantics.rs`.

use super::*;

fn creation(id: &str) -> CreateInstanceRequest {
    CreateInstanceRequest {
        id: id.into(),
        type_key: "pos".into(),
        store_id: "store-1".into(),
        name: "Till".into(),
        purpose_key: None,
        description: None,
        colour: None,
    }
}

// ── topology_apply_request_key ──────────────────────────────────────

#[test]
fn s18a_request_key_rejects_empty_blank_control_and_overlong() {
    for bad in ["", "   ", "\t\n", "req\u{0}1", "req\u{1f}1", "a/b"] {
        assert!(
            matches!(
                topology_apply_request_key(bad),
                Err(BridgeError::Invalid(_))
            ),
            "request id {bad:?} must be refused as Invalid"
        );
    }
    assert!(topology_apply_request_key(&"r".repeat(201)).is_err());
}

#[test]
fn s18a_request_key_accepts_boundary_and_preserves_id_verbatim() {
    let at_limit = "r".repeat(200);
    assert_eq!(
        topology_apply_request_key(&at_limit).unwrap(),
        format!("{TOPOLOGY_APPLY_REQUEST_PREFIX}{at_limit}")
    );
    // Only slash/control are separators here: backslash, unicode and
    // surrounding spaces survive verbatim (trim is an emptiness check,
    // not a rewrite), so two distinct ids can never collide in the ledger.
    assert_eq!(
        topology_apply_request_key(" req\\café ").unwrap(),
        format!("{TOPOLOGY_APPLY_REQUEST_PREFIX} req\\café ")
    );
}

// ── topology_revision_from_json / current_topology_revision ─────────

#[test]
fn s18a_revision_from_json_defaults_every_non_u64_to_zero() {
    assert_eq!(topology_revision_from_json(&serde_json::json!({})), 0);
    assert_eq!(
        topology_revision_from_json(&serde_json::json!({"revision": "7"})),
        0
    );
    assert_eq!(
        topology_revision_from_json(&serde_json::json!({"revision": -1})),
        0
    );
    assert_eq!(
        topology_revision_from_json(&serde_json::json!({"revision": 1.5})),
        0
    );
    assert_eq!(
        topology_revision_from_json(&serde_json::json!({"revision": null})),
        0
    );
    assert_eq!(topology_revision_from_json(&Value::Null), 0);
    assert_eq!(
        topology_revision_from_json(&serde_json::json!({"revision": 42})),
        42
    );
}

#[test]
fn s18a_current_revision_absent_is_zero_and_corrupt_is_internal() {
    let conn = crate::testing::temp_conn();
    assert_eq!(
        current_topology_revision(&conn, "oz-pos/topology").unwrap(),
        0,
        "a never-saved diagram starts at revision 0"
    );

    kasirmu_core::Settings::set(&conn, "oz-pos/topology", "{not json").unwrap();
    assert!(
        matches!(
            current_topology_revision(&conn, "oz-pos/topology"),
            Err(BridgeError::Internal(_))
        ),
        "corrupt stored JSON must surface, not silently reset the revision"
    );

    kasirmu_core::Settings::set(&conn, "oz-pos/topology", r#"{"nodes":[]}"#).unwrap();
    assert_eq!(
        current_topology_revision(&conn, "oz-pos/topology").unwrap(),
        0
    );

    kasirmu_core::Settings::set(&conn, "oz-pos/topology", r#"{"revision":9}"#).unwrap();
    assert_eq!(
        current_topology_revision(&conn, "oz-pos/topology").unwrap(),
        9
    );
}

// ── fingerprint / ledger ────────────────────────────────────────────

#[test]
fn s18a_fingerprint_binds_every_apply_dimension() {
    let base = |store: &str,
                branch: Option<&str>,
                rev: u64,
                creations: &[CreateInstanceRequest],
                updates: &[UpdateInstanceRequest],
                archives: &[String],
                wires: &[Value],
                resolved: &[String]| {
        topology_apply_fingerprint(
            store,
            branch,
            rev,
            creations,
            updates,
            archives,
            &[serde_json::json!({"id": "n1"})],
            wires,
            resolved,
        )
        .unwrap()
    };
    let reference = base("store-1", Some("b1"), 4, &[], &[], &[], &[], &[]);
    assert_eq!(reference.len(), 64, "SHA-256 hex");
    assert!(
        reference
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    // Deterministic: the identical logical request replays identically.
    assert_eq!(
        reference,
        base("store-1", Some("b1"), 4, &[], &[], &[], &[], &[])
    );

    let update = [UpdateInstanceRequest {
        id: "ws-1".into(),
        name: "Renamed".into(),
        purpose_key: None,
    }];
    for (label, changed) in [
        (
            "store",
            base("store-2", Some("b1"), 4, &[], &[], &[], &[], &[]),
        ),
        (
            "unscoped branch",
            base("store-1", None, 4, &[], &[], &[], &[], &[]),
        ),
        (
            "base revision",
            base("store-1", Some("b1"), 5, &[], &[], &[], &[], &[]),
        ),
        (
            "creations",
            base(
                "store-1",
                Some("b1"),
                4,
                &[creation("ws-9")],
                &[],
                &[],
                &[],
                &[],
            ),
        ),
        (
            "updates",
            base("store-1", Some("b1"), 4, &[], &update, &[], &[], &[]),
        ),
        (
            "archives",
            base(
                "store-1",
                Some("b1"),
                4,
                &[],
                &[],
                &["ws-1".into()],
                &[],
                &[],
            ),
        ),
        (
            "wires",
            base(
                "store-1",
                Some("b1"),
                4,
                &[],
                &[],
                &[],
                &[serde_json::json!({"id": "w1"})],
                &[],
            ),
        ),
        (
            "resolved issues",
            base(
                "store-1",
                Some("b1"),
                4,
                &[],
                &[],
                &[],
                &[],
                &["issue-1".into()],
            ),
        ),
    ] {
        assert_ne!(reference, changed, "fingerprint must bind {label}");
    }
}

#[test]
fn s18a_ledger_json_roundtrips_exactly_two_fields() {
    let raw = topology_apply_ledger_json(7, "abc123").unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["revision"], 7);
    assert_eq!(value["fingerprint"], "abc123");
    assert_eq!(
        value.as_object().unwrap().len(),
        2,
        "no extra ledger fields may drift in"
    );
}

// ── topology_envelope_json ──────────────────────────────────────────

#[test]
fn s18a_envelope_defaults_missing_ports_and_preserves_the_rest() {
    let nodes = vec![serde_json::json!({"id": "n1", "type": "store"})];
    let wires = vec![
        serde_json::json!({"id": "w1"}),
        serde_json::json!({"id": "w2", "from_port": "top", "to_port": "bottom"}),
        serde_json::json!({"id": "w3", "from_port": null}),
        serde_json::json!("not-an-object"),
    ];
    let raw = topology_envelope_json(&nodes, &wires, 3, &["issue-1".into()]).unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["schema_version"], TOPOLOGY_SCHEMA_VERSION);
    assert_eq!(value["revision"], 3);
    assert_eq!(value["nodes"], serde_json::json!(nodes));
    assert_eq!(value["resolved_issue_keys"], serde_json::json!(["issue-1"]));
    assert_eq!(value["wires"][0]["from_port"], "right");
    assert_eq!(value["wires"][0]["to_port"], "left");
    assert_eq!(value["wires"][1]["from_port"], "top", "explicit ports win");
    assert_eq!(value["wires"][1]["to_port"], "bottom");
    // An explicit null is present, so the default must not overwrite it;
    // the frontend heals null ports at load.
    assert!(value["wires"][2]["from_port"].is_null());
    assert_eq!(value["wires"][2]["to_port"], "left");
    assert_eq!(
        value["wires"][3], "not-an-object",
        "non-object wires pass through"
    );
}

// ── validate_topology_envelope ──────────────────────────────────────

#[test]
fn s18a_envelope_validation_refuses_non_object_and_missing_arrays() {
    for bad in [
        serde_json::json!([]),
        serde_json::json!("x"),
        Value::Null,
        serde_json::json!({"wires": []}),
        serde_json::json!({"nodes": []}),
        serde_json::json!({"nodes": {}, "wires": []}),
        serde_json::json!({"nodes": [], "wires": "no"}),
    ] {
        assert!(
            matches!(
                validate_topology_envelope(&bad),
                Err(BridgeError::Internal(_))
            ),
            "{bad} must be refused as Internal"
        );
    }
}

#[test]
fn s18a_envelope_validation_schema_version_gate() {
    // Absent schema_version is the legacy shape and stays readable.
    let legacy = serde_json::json!({"nodes": [{"id": "n1"}], "wires": [{"id": "w1"}]});
    let (nodes, wires) = validate_topology_envelope(&legacy).unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(wires.len(), 1);

    let current = serde_json::json!({
        "schema_version": TOPOLOGY_SCHEMA_VERSION, "nodes": [], "wires": []
    });
    assert!(validate_topology_envelope(&current).is_ok());

    // A string version is not the numeric version, however plausible.
    for bad_version in [
        serde_json::json!("1"),
        serde_json::json!(0),
        serde_json::json!(2),
    ] {
        let value = serde_json::json!({
            "schema_version": bad_version, "nodes": [], "wires": []
        });
        match validate_topology_envelope(&value) {
            Err(BridgeError::TopologyValidation { code, .. }) => {
                assert_eq!(code, "unsupported-schema-version")
            }
            other => panic!("expected unsupported-schema-version, got {other:?}"),
        }
    }
}

// ── legacy_topology_belongs_to_branch ───────────────────────────────

#[test]
fn s18a_legacy_ownership_never_guesses_an_unscoped_diagram() {
    // Non-object payloads are corruption, not "belongs to nobody".
    assert!(matches!(
        legacy_topology_belongs_to_branch(&serde_json::json!([]), "branch-a"),
        Err(BridgeError::Internal(_))
    ));
    // Missing/non-array nodes or wires: no profile id, so no branch.
    for value in [
        serde_json::json!({}),
        serde_json::json!({"nodes": "no", "wires": []}),
        serde_json::json!({"nodes": [{"id": "b", "type": "branch-location"}], "wires": []}),
    ] {
        assert!(
            !legacy_topology_belongs_to_branch(&value, "branch-a").unwrap(),
            "{value} carries no stable store_profile_id and must not be guessed"
        );
    }
}

#[test]
fn s18a_legacy_ownership_reads_unversioned_and_rejects_bad_envelopes() {
    // Legacy shape without schema_version still resolves its branch.
    let legacy = serde_json::json!({
        "nodes": [{
            "id": "branch-a", "type": "branch-location",
            "store_profile_id": "branch-a"
        }],
        "wires": []
    });
    assert!(legacy_topology_belongs_to_branch(&legacy, "branch-a").unwrap());
    assert!(!legacy_topology_belongs_to_branch(&legacy, "branch-b").unwrap());

    // A versioned envelope that fails validation propagates the refusal
    // instead of degrading to `false` (which would hide corruption).
    let broken = serde_json::json!({
        "schema_version": TOPOLOGY_SCHEMA_VERSION, "wires": []
    });
    assert!(legacy_topology_belongs_to_branch(&broken, "branch-a").is_err());
    let future = serde_json::json!({
        "schema_version": 99, "nodes": [], "wires": []
    });
    assert!(matches!(
        legacy_topology_belongs_to_branch(&future, "branch-a"),
        Err(BridgeError::TopologyValidation { .. })
    ));
}

// ── topology_validation constructor / semantic mapping ──────────────

#[test]
fn s18a_topology_validation_carries_every_id_field() {
    match topology_validation("some-code", Some("n1"), Some("w1"), Some("p1"), "boom") {
        BridgeError::TopologyValidation {
            code,
            node_id,
            wire_id,
            port_id,
            message,
        } => {
            assert_eq!(code, "some-code");
            assert_eq!(node_id.as_deref(), Some("n1"));
            assert_eq!(wire_id.as_deref(), Some("w1"));
            assert_eq!(port_id.as_deref(), Some("p1"));
            assert_eq!(message, "boom");
        }
        other => panic!("expected TopologyValidation, got {other:?}"),
    }
    match topology_validation("bare", None, None, None, String::from("owned")) {
        BridgeError::TopologyValidation {
            node_id,
            wire_id,
            port_id,
            message,
            ..
        } => {
            assert!(node_id.is_none() && wire_id.is_none() && port_id.is_none());
            assert_eq!(message, "owned");
        }
        other => panic!("expected TopologyValidation, got {other:?}"),
    }
}

#[test]
fn s18a_semantic_validation_maps_foundation_error_onto_bridge_error() {
    // A semantic graph with no branch-location node: the foundation code
    // must survive the mapping onto the bridge wire shape verbatim. The
    // workspace's store_profile_id is the semantic marker; a location
    // wire from a nonexistent "branch" node would now report
    // unknown-wire-endpoint first and mask the code under test.
    let nodes = vec![serde_json::json!({
        "id": "ws-1", "type": "workspace", "name": "ws-1", "x": 0.0, "y": 0.0,
        "store_profile_id": "default"
    })];
    let wires = vec![];
    match validate_semantic_json(&nodes, &wires) {
        Err(BridgeError::TopologyValidation { code, message, .. }) => {
            assert_eq!(code, "missing-branch-location");
            assert_ne!(message, "");
        }
        other => panic!("expected TopologyValidation, got {other:?}"),
    }
    // The empty graph is not a semantic violation at this layer.
    assert!(validate_semantic_json(&[], &[]).is_ok());
}
