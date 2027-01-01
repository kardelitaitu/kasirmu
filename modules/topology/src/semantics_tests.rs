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
                Err(TopologyError::Invalid(_))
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
            Err(TopologyError::Internal(_))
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

#[test]
fn current_revision_present_but_not_u64_is_corrupt_not_zero() {
    // Absent `revision` is the legacy envelope and reads 0 (pinned
    // above), but a PRESENT revision no producer mints -- string,
    // negative, fractional, null, or beyond u64 -- is a corrupt
    // stored envelope. Reading it as 0 silently resets the counter:
    // the next save re-mints revision 1 over a live graph, desyncing
    // the envelope from the revision-row watermark replication
    // trusts. Same refusal as unparseable JSON, for the same reason.
    let conn = crate::testing::temp_conn();
    for raw in [
        r#"{"revision":"7"}"#,
        r#"{"revision":-1}"#,
        r#"{"revision":1.5}"#,
        r#"{"revision":null}"#,
        r#"{"revision":18446744073709551616}"#,
        // A non-object envelope is equally unmintable: no producer
        // writes a bare array/scalar under the topology key.
        r#"[]"#,
        r#""7""#,
    ] {
        kasirmu_core::Settings::set(&conn, "oz-pos/topology", raw).unwrap();
        assert!(
            matches!(
                current_topology_revision(&conn, "oz-pos/topology"),
                Err(TopologyError::Internal(_))
            ),
            "stored envelope {raw} must surface as corrupt, not reset to revision 0"
        );
    }

    // Controls: absent stays legacy-zero, explicit values read back.
    kasirmu_core::Settings::set(&conn, "oz-pos/topology", r#"{"nodes":[]}"#).unwrap();
    assert_eq!(
        current_topology_revision(&conn, "oz-pos/topology").unwrap(),
        0
    );
    kasirmu_core::Settings::set(&conn, "oz-pos/topology", r#"{"revision":0}"#).unwrap();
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
                Err(TopologyError::Internal(_))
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
            Err(TopologyError::TopologyValidation { code, .. }) => {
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
        Err(TopologyError::Internal(_))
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
        Err(TopologyError::TopologyValidation { .. })
    ));
}

// ── topology_validation constructor / semantic mapping ──────────────

#[test]
fn s18a_topology_validation_carries_every_id_field() {
    match topology_validation("some-code", Some("n1"), Some("w1"), Some("p1"), "boom") {
        TopologyError::TopologyValidation {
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
        TopologyError::TopologyValidation {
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
    // wire endpoints resolve to the workspace node so the
    // unknown-wire-endpoint gate does not fire first.
    let nodes = vec![serde_json::json!({
        "id": "ws-1", "type": "workspace", "name": "ws-1", "x": 0.0, "y": 0.0
    })];
    let wires = vec![serde_json::json!({
        "id": "wire-1", "from_node_id": "ws-1", "to_node_id": "ws-1",
        "direction": "one-way", "from_port_id": "location-out",
        "to_port_id": "location-in", "relationship_type": "location"
    })];
    match validate_semantic_json(&nodes, &wires) {
        Err(TopologyError::TopologyValidation { code, message, .. }) => {
            assert_eq!(code, "missing-branch-location");
            assert!(!message.is_empty());
        }
        other => panic!("expected TopologyValidation, got {other:?}"),
    }
    // The empty graph is not a semantic violation at this layer.
    assert!(validate_semantic_json(&[], &[]).is_ok());
}

// ── Slice 33e: semantics doors the ranking left ─────────────────────
//
// The fingerprint, ledger and envelope doors each carried a serialize
// mapping no real payload can trip (plain JSON data never fails to
// serialise), and the revision reader's settings fault was unpinned:
// a missing settings table must fault, never read as revision 0 and
// let a stale Apply overwrite a newer diagram. The serialize mappings
// are now one generic body per output shape, pinned below with a
// serializer that does fail.

struct S33eFailingSerialize;

impl serde::Serialize for S33eFailingSerialize {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("s33e serialize fault"))
    }
}

#[test]
fn s33e_topology_json_helpers_name_serialize_faults() {
    let err = foundation::topology_envelope::topology_json_string(
        &S33eFailingSerialize,
        "serialize topology",
    )
    .expect_err("a failing serializer must fault, not yield an empty envelope");
    assert!(
        matches!(&err, foundation::topology_envelope::TopologyEnvelopeError::Internal(msg) if msg.contains("serialize topology") && msg.contains("s33e serialize fault")),
        "{err:?}"
    );
    let err = topology_json_bytes(&S33eFailingSerialize, "serialize topology request")
        .expect_err("a failing serializer must fault, not hash an empty fingerprint input");
    assert!(
        matches!(&err, TopologyError::Internal(msg) if msg.contains("serialize topology request") && msg.contains("s33e serialize fault")),
        "{err:?}"
    );

    // Controls: real payloads serialise to the JSON both shapes store.
    let text = foundation::topology_envelope::topology_json_string(
        &serde_json::json!({"revision": 3}),
        "serialize topology",
    )
    .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["revision"], 3);
    let bytes = topology_json_bytes(
        &serde_json::json!({"revision": 3}),
        "serialize topology request",
    )
    .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["revision"],
        3
    );
}

#[test]
fn s33e_current_revision_settings_fault_is_not_zero() {
    let conn = crate::testing::temp_conn();
    kasirmu_core::Settings::set(&conn, "oz-pos/topology", r#"{"revision":9}"#).unwrap();
    assert_eq!(
        current_topology_revision(&conn, "oz-pos/topology").unwrap(),
        9,
        "control: the stored revision reads back before the fault"
    );

    conn.execute_batch("DROP TABLE settings").unwrap();
    let result = current_topology_revision(&conn, "oz-pos/topology");
    assert!(
        matches!(
            result,
            Err(TopologyError::Core(ref core))
                if matches!(
                    core.kind(),
                    kasirmu_core::CoreErrorKind::Db | kasirmu_core::CoreErrorKind::Platform
                )
        ),
        "a missing settings table is a fault, not a fresh diagram at revision 0: {result:?}"
    );
}

#[test]
fn s33e_fingerprint_binds_diagram_nodes() {
    // The s18a matrix varied every Apply dimension except the diagram
    // nodes themselves; a fingerprint that ignored them would let a
    // replayed request id smuggle a different diagram past the ledger.
    let fingerprint = |nodes: &[Value]| {
        topology_apply_fingerprint("store-1", Some("b1"), 4, &[], &[], &[], nodes, &[], &[])
            .unwrap()
    };
    let one = fingerprint(&[serde_json::json!({"id": "n1"})]);
    assert_eq!(one, fingerprint(&[serde_json::json!({"id": "n1"})]));
    assert_ne!(
        one,
        fingerprint(&[serde_json::json!({"id": "n2"})]),
        "a different node must change the fingerprint"
    );
    assert_ne!(
        one,
        fingerprint(&[
            serde_json::json!({"id": "n1"}),
            serde_json::json!({"id": "n2"})
        ]),
        "an added node must change the fingerprint"
    );
    assert_ne!(one, fingerprint(&[]), "no nodes is a different request");
}

#[test]
fn s33e_legacy_ownership_reads_a_valid_versioned_envelope() {
    // The s18a pins covered the unversioned shape and versioned
    // envelopes that fail validation; a valid versioned envelope must
    // still resolve its branch, not degrade to "belongs to nobody".
    let envelope = serde_json::json!({
        "schema_version": TOPOLOGY_SCHEMA_VERSION,
        "revision": 2,
        "nodes": [{
            "id": "branch-a", "type": "branch-location",
            "store_profile_id": "branch-a"
        }],
        "wires": [],
        "resolved_issue_keys": []
    });
    assert!(legacy_topology_belongs_to_branch(&envelope, "branch-a").unwrap());
    assert!(!legacy_topology_belongs_to_branch(&envelope, "branch-b").unwrap());
}

#[test]
fn s33e_load_shape_refuses_non_object_nodes_and_wires() {
    // The topology_tests load-shape pins refuse objects with unusable
    // ids; a stored node or wire that is not an object at all is
    // corruption of the same kind and must fault Internal naming the
    // position, not be served to an editor that keys by id.
    for bad in [
        serde_json::json!("n1"),
        serde_json::json!(7),
        Value::Null,
        serde_json::json!(["n1"]),
    ] {
        let node = validate_load_shape(std::slice::from_ref(&bad), &[]);
        assert!(
            matches!(&node, Err(TopologyError::Internal(msg)) if msg.contains("node must be an object")),
            "non-object node {bad} must refuse: {node:?}"
        );
        let wire = validate_load_shape(&[], std::slice::from_ref(&bad));
        assert!(
            matches!(&wire, Err(TopologyError::Internal(msg)) if msg.contains("wire must be an object")),
            "non-object wire {bad} must refuse: {wire:?}"
        );
    }
    // Control: bare-id objects still load.
    assert!(
        validate_load_shape(
            &[serde_json::json!({"id": "n1"})],
            &[serde_json::json!({"id": "w1"})]
        )
        .is_ok()
    );
}
