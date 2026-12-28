//! Equivalent tests for the pure topology envelope/key/template helpers
//! moved from kasirmu-bridge, for foundation coverage attribution; the
//! bridge semantics/persistence tests stay as the wire-shape pins.

use super::*;
use crate::topology_model::{
    MAX_TEMPLATE_NAME_CHARS, TOPOLOGY_APPLY_REQUEST_PREFIX, TOPOLOGY_RUNTIME_SETTING_KEY,
    TOPOLOGY_SCHEMA_VERSION, TOPOLOGY_SETTING_KEY,
};

struct FailingSerialize;

impl serde::Serialize for FailingSerialize {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("envelope serialize fault"))
    }
}

#[test]
fn json_helpers_name_serialize_faults_as_internal() {
    let err = topology_json_string(&FailingSerialize, "serialize topology").unwrap_err();
    assert!(
        matches!(&err, TopologyEnvelopeError::Internal(msg)
            if msg.contains("serialize topology") && msg.contains("envelope serialize fault")),
        "{err:?}"
    );
    let err = serialize_json(&FailingSerialize, "topology template").unwrap_err();
    assert!(
        matches!(&err, TopologyEnvelopeError::Internal(msg)
            if msg.contains("serialize topology template")),
        "{err:?}"
    );
    assert_eq!(
        topology_json_string(&serde_json::json!({"revision": 3}), "serialize topology").unwrap(),
        r#"{"revision":3}"#
    );
    assert_eq!(
        serialize_json(&serde_json::json!([1, 2]), "payload").unwrap(),
        "[1,2]"
    );
}

#[test]
fn apply_request_key_refuses_blank_control_slash_and_overlong() {
    for bad in ["", "   ", "\t\n", "req\u{0}1", "req\u{1f}1", "a/b"] {
        assert!(
            matches!(
                topology_apply_request_key(bad),
                Err(TopologyEnvelopeError::Invalid(_))
            ),
            "request id {bad:?} must be refused as Invalid"
        );
    }
    assert!(topology_apply_request_key(&"r".repeat(201)).is_err());
    let at_limit = "r".repeat(200);
    assert_eq!(
        topology_apply_request_key(&at_limit).unwrap(),
        format!("{TOPOLOGY_APPLY_REQUEST_PREFIX}{at_limit}")
    );
    assert_eq!(
        topology_apply_request_key(" req\\café ").unwrap(),
        format!("{TOPOLOGY_APPLY_REQUEST_PREFIX} req\\café ")
    );
    // Interior whitespace is part of the spelled id, kept verbatim in
    // the ledger key; a control character hiding behind that
    // whitespace (or spelled as a tab) is still garbled material.
    assert_eq!(
        topology_apply_request_key("req a").unwrap(),
        format!("{TOPOLOGY_APPLY_REQUEST_PREFIX}req a")
    );
    assert!(topology_apply_request_key("req \u{7}a").is_err());
    assert!(topology_apply_request_key("req\ta").is_err());
}

#[test]
fn revision_from_json_defaults_every_non_u64_to_zero() {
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
fn ledger_json_roundtrips_exactly_two_fields() {
    let raw = topology_apply_ledger_json(7, "abc123").unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["revision"], 7);
    assert_eq!(value["fingerprint"], "abc123");
    assert_eq!(value.as_object().unwrap().len(), 2);
}

#[test]
fn envelope_defaults_missing_ports_and_preserves_the_rest() {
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
    assert_eq!(value["wires"][1]["from_port"], "top");
    assert_eq!(value["wires"][1]["to_port"], "bottom");
    assert!(value["wires"][2]["from_port"].is_null());
    assert_eq!(value["wires"][2]["to_port"], "left");
    assert_eq!(value["wires"][3], "not-an-object");
}

#[test]
fn envelope_validation_refuses_non_object_and_missing_arrays() {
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
                Err(TopologyEnvelopeError::Internal(_))
            ),
            "{bad} must be refused as Internal"
        );
    }
}

#[test]
fn envelope_validation_schema_version_gate() {
    let legacy = serde_json::json!({"nodes": [{"id": "n1"}], "wires": [{"id": "w1"}]});
    let (nodes, wires) = validate_topology_envelope(&legacy).unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(wires.len(), 1);
    let current = serde_json::json!({
        "schema_version": TOPOLOGY_SCHEMA_VERSION, "nodes": [], "wires": []
    });
    assert!(validate_topology_envelope(&current).is_ok());
    for bad_version in [
        serde_json::json!("1"),
        serde_json::json!(0),
        serde_json::json!(2),
    ] {
        let value = serde_json::json!({
            "schema_version": bad_version, "nodes": [], "wires": []
        });
        match validate_topology_envelope(&value) {
            Err(TopologyEnvelopeError::Validation(v)) => {
                assert_eq!(v.code, "unsupported-schema-version");
                assert!(v.node_id.is_none() && v.wire_id.is_none() && v.port_id.is_none());
                assert!(v.message.contains("unsupported topology schema version"));
            }
            other => panic!("expected unsupported-schema-version, got {other:?}"),
        }
    }
}

#[test]
fn legacy_ownership_never_guesses_and_reads_valid_envelopes() {
    assert!(matches!(
        legacy_topology_belongs_to_branch(&serde_json::json!([]), "branch-a"),
        Err(TopologyEnvelopeError::Internal(_))
    ));
    for value in [
        serde_json::json!({}),
        serde_json::json!({"nodes": "no", "wires": []}),
        serde_json::json!({"nodes": [{"id": "b", "type": "branch-location"}], "wires": []}),
    ] {
        assert!(!legacy_topology_belongs_to_branch(&value, "branch-a").unwrap());
    }
    let legacy = serde_json::json!({
        "nodes": [{"id": "branch-a", "type": "branch-location", "store_profile_id": "branch-a"}],
        "wires": []
    });
    assert!(legacy_topology_belongs_to_branch(&legacy, "branch-a").unwrap());
    assert!(!legacy_topology_belongs_to_branch(&legacy, "branch-b").unwrap());
    let envelope = serde_json::json!({
        "schema_version": TOPOLOGY_SCHEMA_VERSION, "revision": 2,
        "nodes": [{"id": "branch-a", "type": "branch-location", "store_profile_id": "branch-a"}],
        "wires": [], "resolved_issue_keys": []
    });
    assert!(legacy_topology_belongs_to_branch(&envelope, "branch-a").unwrap());
    let broken = serde_json::json!({"schema_version": TOPOLOGY_SCHEMA_VERSION, "wires": []});
    assert!(legacy_topology_belongs_to_branch(&broken, "branch-a").is_err());
    let future = serde_json::json!({"schema_version": 99, "nodes": [], "wires": []});
    assert!(matches!(
        legacy_topology_belongs_to_branch(&future, "branch-a"),
        Err(TopologyEnvelopeError::Validation(_))
    ));
}

#[test]
fn load_shape_requires_object_with_non_empty_id() {
    for bad in [
        serde_json::json!("n1"),
        serde_json::json!(7),
        Value::Null,
        serde_json::json!(["n1"]),
        serde_json::json!({}),
        serde_json::json!({"id": ""}),
        serde_json::json!({"id": "   "}),
        serde_json::json!({"id": 7}),
    ] {
        assert!(matches!(
            validate_load_shape(std::slice::from_ref(&bad), &[]),
            Err(TopologyEnvelopeError::Internal(_))
        ));
        assert!(matches!(
            validate_load_shape(&[], std::slice::from_ref(&bad)),
            Err(TopologyEnvelopeError::Internal(_))
        ));
        assert!(require_load_id(&bad, "node").is_err());
    }
    assert!(
        validate_load_shape(
            &[serde_json::json!({"id": "n1"})],
            &[serde_json::json!({"id": "w1"})]
        )
        .is_ok()
    );
    assert!(require_load_id(&serde_json::json!({"id": "n1"}), "node").is_ok());
    // The load door only requires a non-blank id: padding and even a
    // control character load as spelled, because the strict typed
    // parse at the save/Apply boundary is where the healed value
    // must hold (see validate_load_shape).
    assert!(require_load_id(&serde_json::json!({"id": " n1 "}), "node").is_ok());
    assert!(require_load_id(&serde_json::json!({"id": "n\u{7}1"}), "node").is_ok());
}

#[test]
fn setting_keys_scope_by_branch_and_refuse_bad_ids() {
    assert_eq!(topology_setting_key(None).unwrap(), TOPOLOGY_SETTING_KEY);
    assert_eq!(
        topology_setting_key(Some("branch-a")).unwrap(),
        format!("{TOPOLOGY_SETTING_KEY}/branch-a")
    );
    for bad in [
        "",
        "   ",
        "a/b",
        "a\u{1}b",
        " branch-a",
        "branch-a ",
        "\tbranch-a",
    ] {
        assert!(matches!(
            topology_setting_key(Some(bad)),
            Err(TopologyEnvelopeError::Invalid(_))
        ));
    }
    assert!(topology_setting_key(Some(&"b".repeat(201))).is_err());
    assert!(topology_setting_key(Some(&"b".repeat(200))).is_ok());
    // Interior whitespace is part of the branch spelling and scopes
    // the key as spelled; only padding is refused above. A control
    // character behind that whitespace (or spelled as a tab) is
    // still garbled material.
    assert_eq!(
        topology_setting_key(Some("branch a")).unwrap(),
        format!("{TOPOLOGY_SETTING_KEY}/branch a")
    );
    assert!(topology_setting_key(Some("branch \u{7}a")).is_err());
    assert!(topology_setting_key(Some("branch\ta")).is_err());

    assert_eq!(
        topology_runtime_setting_key(TOPOLOGY_SETTING_KEY).unwrap(),
        TOPOLOGY_RUNTIME_SETTING_KEY
    );
    assert_eq!(
        topology_runtime_setting_key(&format!("{TOPOLOGY_SETTING_KEY}/branch-a")).unwrap(),
        format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/branch-a")
    );
    for bad in ["", "other/key", &format!("{TOPOLOGY_SETTING_KEY}/")] {
        assert!(matches!(
            topology_runtime_setting_key(bad),
            Err(TopologyEnvelopeError::Internal(_))
        ));
    }
}

#[test]
fn runtime_plan_keeps_operational_routes_with_known_endpoints() {
    let nodes = vec![
        serde_json::json!({"id": "pos-1", "type": "store-pos"}),
        serde_json::json!({"id": "wh-1", "type": "warehouse"}),
        serde_json::json!({"type": "no-id"}),
    ];
    let wires = vec![
        serde_json::json!({
            "id": "w1", "from_node_id": "pos-1", "to_node_id": "wh-1",
            "from_port_id": "stock-out", "to_port_id": "stock-in",
            "relationship_type": "inventory"
        }),
        serde_json::json!({
            "id": "w2", "from_node_id": "pos-1", "to_node_id": "wh-1",
            "relationship_type": "location"
        }),
        serde_json::json!({
            "id": "w3", "from_node_id": "ghost", "to_node_id": "wh-1",
            "relationship_type": "inventory"
        }),
        serde_json::json!({"id": "w4", "relationship_type": "inventory"}),
    ];
    let plan = compile_topology_runtime_plan(&nodes, &wires, Some("branch-a".into()));
    assert_eq!(plan["schema_version"], TOPOLOGY_SCHEMA_VERSION);
    assert_eq!(plan["branch_id"], "branch-a");
    let routes = plan["routes"].as_array().unwrap();
    assert_eq!(
        routes.len(),
        1,
        "location and unknown-endpoint wires drop: {plan}"
    );
    assert_eq!(routes[0]["wire_id"], "w1");
    assert_eq!(routes[0]["source_instance_id"], "pos-1");
    assert_eq!(routes[0]["target_instance_id"], "wh-1");
    assert_eq!(routes[0]["from_port_id"], "stock-out");
    assert_eq!(routes[0]["to_port_id"], "stock-in");
    assert_eq!(routes[0]["relationship_type"], "inventory");
    assert_eq!(routes[0]["target_node_kind"], "warehouse");

    let unscoped = compile_topology_runtime_plan(&[], &[], None);
    assert!(unscoped["branch_id"].is_null());
    assert_eq!(unscoped["routes"].as_array().unwrap().len(), 0);
}

#[test]
fn template_names_trim_bound_and_refuse_separators() {
    assert_eq!(
        normalize_template_name("  Weekend Setup  ").unwrap(),
        "Weekend Setup"
    );
    assert_eq!(normalize_template_name("開店").unwrap(), "開店");
    for bad in ["", "   ", "a/b", "a\\b", "a\u{1}b"] {
        assert!(matches!(
            normalize_template_name(bad),
            Err(TopologyEnvelopeError::Invalid(_))
        ));
    }
    let at_limit = "開".repeat(MAX_TEMPLATE_NAME_CHARS);
    assert_eq!(normalize_template_name(&at_limit).unwrap(), at_limit);
    assert!(normalize_template_name(&"a".repeat(MAX_TEMPLATE_NAME_CHARS + 1)).is_err());
}

#[test]
fn template_keys_nest_under_branch_key_and_sort_is_total() {
    let key = template_setting_key("oz-pos/topology/branch-a", "Weekend Setup");
    assert_eq!(key, "oz-pos/topology/branch-a/template/Weekend Setup");
    let prefix = template_key_prefix("oz-pos/topology/branch-a");
    assert!(key.starts_with(&prefix));
    assert_ne!(
        template_key_prefix("oz-pos/topology"),
        template_key_prefix("oz-pos/topology/branch-a")
    );
    assert_eq!(
        sort_template_names(vec![
            "banana".into(),
            "Apple".into(),
            "apple".into(),
            "café".into()
        ]),
        vec!["Apple", "apple", "banana", "café"]
    );
    assert_eq!(sort_template_names(vec![]), Vec::<String>::new());
}

#[test]
fn error_arms_display_like_the_bridge_wire_shape() {
    assert_eq!(
        TopologyEnvelopeError::Invalid("nope".into()).to_string(),
        "invalid request: nope"
    );
    assert_eq!(
        TopologyEnvelopeError::Internal("boom".into()).to_string(),
        "internal error: boom"
    );
    let validation = validation("some-code", Some("n1"), Some("w1"), Some("p1"), "boom");
    assert_eq!(validation.to_string(), "topology validation error: boom");
    match validation {
        TopologyEnvelopeError::Validation(v) => {
            assert_eq!(v.code, "some-code");
            assert_eq!(v.node_id.as_deref(), Some("n1"));
            assert_eq!(v.wire_id.as_deref(), Some("w1"));
            assert_eq!(v.port_id.as_deref(), Some("p1"));
            assert_eq!(v.message, "boom");
        }
        other => panic!("expected Validation, got {other:?}"),
    }
}
