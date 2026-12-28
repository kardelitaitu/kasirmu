//! Unit tests for the foundation semantic topology validation engine:
//! the vendored contract parity check, semantic ownership gates,
//! typed-connection gates, and cycle detection.
//!
//! Loaded as the `tests` module of `topology.rs` via `#[path]`; the
//! crate namespace resolves through `use super::*`.

use super::*;
use serde_json::json;

/// The semantic contract is vendored into foundation so server builds never
/// depend on the UI tree (the `include_str!` above resolves to the local
/// copy). The UI file remains the TypeScript side's source, and this test is
/// the in-suite twin of `scripts/verify/verify-topology-parity.py`: it requires the UI
/// canonical file to be present and then fails on any byte of drift.
///
/// It deliberately does NOT return early when the path is missing. The path
/// used to be spelled `ui/src/features/stores/`, that directory became
/// `locations/`, and the missing-file branch kept this test printing `ok`
/// while comparing zero bytes — a green that measured nothing, in a repo where
/// every test run is a full checkout (`dev-ci#cargo-nextest`), so the branch
/// was never a real server-only accommodation. A test whose premise is absent
/// is a failure: fix the path or restore the file, and do not put the silent
/// `return` back.
#[test]
fn vendored_contract_matches_ui_canonical() {
    let ui_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ui/src/features/locations/topologySemantics.json");
    assert!(
        ui_path.exists(),
        "topology parity: no UI canonical contract at {} — this test compares the \
         vendored foundation/src/topologySemantics.json against that file, so a \
         missing path means it has checked nothing. Either the UI file was deleted or \
         this path went stale again (stores/ -> locations/ has already happened once); \
         scripts/verify/verify-topology-parity.py names the same pair.",
        ui_path.display()
    );
    let ui_bytes =
        std::fs::read(&ui_path).unwrap_or_else(|e| panic!("read {}: {e}", ui_path.display()));
    assert_eq!(
        SHARED_TOPOLOGY_SEMANTICS_JSON.as_bytes(),
        ui_bytes.as_slice(),
        "vendored foundation/src/topologySemantics.json drifted from \
         ui/src/features/locations/topologySemantics.json — copy the file \
         across (scripts/verify/verify-topology-parity.py enforces this too)"
    );
}

fn semantic_node(id: &str, node_type: &str, store_profile_id: Option<&str>) -> Value {
    let mut node = json!({
        "id": id,
        "type": node_type,
        "name": id,
        "x": 0.0,
        "y": 0.0,
    });
    if let Some(store_profile_id) = store_profile_id {
        node["store_profile_id"] = Value::String(store_profile_id.into());
    }
    node
}

fn semantic_location_wire(id: &str, to_node_id: &str) -> Value {
    json!({
        "id": id,
        "from_node_id": "branch",
        "to_node_id": to_node_id,
        "direction": "one-way",
        "from_port_id": "location-out",
        "to_port_id": "location-in",
        "relationship_type": "location",
    })
}

fn validation_code(err: &TopologyValidationError) -> &str {
    &err.code
}

#[test]
fn missing_branch_location_is_reported() {
    // A semantic marker is required to reach the branch gate: a pure
    // legacy geometric graph is intentionally accepted (readable during
    // migration), so the workspace carries a store_profile_id.
    let nodes = vec![semantic_node("ws-1", "workspace", Some("default"))];
    let wires = vec![];
    let err = validate_semantic_json(&nodes, &wires).expect_err("must fail without a branch");
    assert_eq!(validation_code(&err), "missing-branch-location");
}

#[test]
fn valid_semantic_graph_passes() {
    let nodes = vec![
        semantic_node("branch", "branch-location", Some("default")),
        semantic_node("ws-1", "workspace", None),
    ];
    let wires = vec![semantic_location_wire("wire-1", "ws-1")];
    validate_semantic_json(&nodes, &wires).expect("valid graph must pass");
}

#[test]
fn invalid_purpose_key_is_reported() {
    let mut ws = semantic_node("ws-1", "workspace", None);
    ws["metadata"] = json!({ "purposeKey": "dining-room", "typeKey": "store-pos" });
    let nodes = vec![
        semantic_node("branch", "branch-location", Some("default")),
        ws,
    ];
    let wires = vec![semantic_location_wire("wire-1", "ws-1")];
    let err = validate_semantic_json(&nodes, &wires).expect_err("dining-room needs restaurant-pos");
    assert_eq!(validation_code(&err), "invalid-purpose");
}

#[test]
fn directed_cycle_is_detected() {
    let nodes = vec![
        semantic_node("branch", "branch-location", Some("default")),
        semantic_node("ws-1", "workspace", None),
        semantic_node("ws-2", "workspace", None),
    ];
    let mut wires = vec![
        semantic_location_wire("loc-1", "ws-1"),
        semantic_location_wire("loc-2", "ws-2"),
    ];
    let route = |id: &str, from: &str, to: &str| {
        json!({
            "id": id,
            "from_node_id": from,
            "to_node_id": to,
            "direction": "one-way",
            "from_port_id": "stock-out",
            "to_port_id": "stock-in",
            "relationship_type": "stock-routing",
        })
    };
    wires.push(route("r-1", "ws-1", "ws-2"));
    wires.push(route("r-2", "ws-2", "ws-1"));
    let err = validate_semantic_json(&nodes, &wires).expect_err("cycle must be rejected");
    assert_eq!(validation_code(&err), "cycle-detected");
}

#[test]
fn an_unregistered_workspace_type_has_no_stock_endpoint_in_the_contract() {
    // Round 11 drew the wrong conclusion from the wrong fixture. Its third
    // argument came from `semantic_node`, whose third parameter is
    // `store_profile_id`, not `type_key` — so both of its workspace nodes were
    // built with NO type key at all. A type-less workspace canonicalizes to
    // `workspace:store-pos` by design (see node_kind_token), which the contract
    // does declare a stock endpoint for. Both graphs were therefore the same
    // legal wire, and neither ever tested `admin`. The retraction that followed
    // was itself unsupported.
    //
    // Rebuilt with `typed_node`, which does take a type key.
    let mut root = semantic_node("branch", "branch-location", Some("default"));
    root["name"] = json!("branch");
    let adm = typed_node("adm", "workspace", Some("admin"));
    let wh = typed_node("wh", "warehouse", None);
    let wires = vec![
        semantic_location_wire("loc-1", "adm"),
        semantic_location_wire("loc-2", "wh"),
        json!({
            "id": "s-1",
            "from_node_id": "adm",
            "to_node_id": "wh",
            "direction": "one-way",
            "from_port_id": "stock-out",
            "to_port_id": "stock-in",
            "relationship_type": "stock-routing",
        }),
    ];
    let nodes = vec![root, adm.clone(), wh.clone()];

    // First prove the fixture says what it looks like it says: this is the
    // unregistered case, not a store-pos wire wearing a different name.
    assert_eq!(node_kind_token(&adm), "workspace:admin");
    assert_eq!(node_kind_token(&wh), "warehouse");
    assert!(
        !pairing_admits_kinds("stock-out", "stock-in", "workspace:admin", "warehouse"),
        "the contract must not declare a stock endpoint for an unregistered type, \
         or this test is proving nothing about persistence"
    );

    let err = validate_semantic_json(&nodes, &wires)
        .expect_err("a wire the contract declares no endpoint for must not be persistable");
    assert_eq!(
        validation_code(&err),
        "invalid-semantic-connection",
        "the contract gate must be what refuses this wire"
    );
}

#[test]
fn a_stock_wire_from_a_registered_workspace_type_is_accepted() {
    // Positive control for the test above, and a guard against the same fixture
    // trap: built with `typed_node` so the source really is `workspace:store-pos`
    // rather than a type-less workspace that merely canonicalizes to it.
    let root = semantic_node("branch", "branch-location", Some("default"));
    let pos = typed_node("pos", "workspace", Some("store-pos"));
    let wh = typed_node("wh", "warehouse", None);
    assert_eq!(node_kind_token(&pos), "workspace:store-pos");
    assert!(pairing_admits_kinds(
        "stock-out",
        "stock-in",
        "workspace:store-pos",
        "warehouse"
    ));
    let nodes = vec![root, pos, wh];
    let wires = vec![
        semantic_location_wire("loc-1", "pos"),
        semantic_location_wire("loc-2", "wh"),
        json!({
            "id": "s-1",
            "from_node_id": "pos",
            "to_node_id": "wh",
            "direction": "one-way",
            "from_port_id": "stock-out",
            "to_port_id": "stock-in",
            "relationship_type": "stock-routing",
        }),
    ];
    validate_semantic_json(&nodes, &wires)
        .expect("store-pos -> warehouse is a declared stock endpoint");
}

#[test]
fn shared_semantics_contract_parses() {
    let contract = shared_topology_semantics();
    assert!(
        contract
            .pointer("/warehouse/primaryInputs")
            .and_then(Value::as_array)
            .is_some(),
        "contract must expose /warehouse/primaryInputs"
    );
}

#[test]
fn ambiguous_legacy_wire_is_detected() {
    let nodes = [
        semantic_node("ws-1", "workspace", None),
        semantic_node("ws-2", "workspace", None),
    ];
    let wire = json!({
        "id": "g-1",
        "from_node_id": "ws-1",
        "to_node_id": "ws-2",
        "direction": "one-way",
    });
    let node_by_id: std::collections::HashMap<&str, &Value> = nodes
        .iter()
        .filter_map(|node| value_string(node, "id").map(|id| (id, node)))
        .collect();
    assert!(
        ambiguous_legacy_wire(&node_by_id, &wire),
        "workspace-to-workspace geometric wire has no deterministic semantic migration"
    );
}

// ── shared_topology_semantics ─────────────────────────────────────

#[test]
fn shared_topology_semantics_loads_and_has_expected_keys() {
    let sem = shared_topology_semantics();
    assert!(sem.get("warehouse").is_some(), "must have warehouse key");
    assert!(
        sem.get("semanticPairings").is_some(),
        "must have semanticPairings key"
    );
    assert!(
        sem.get("schemaVersion").is_some(),
        "must have schemaVersion key"
    );
}

// ── value_string ──────────────────────────────────────────────────

#[test]
fn value_string_present_string() {
    let val = serde_json::json!({"key": "hello"});
    assert_eq!(value_string(&val, "key"), Some("hello"));
}

#[test]
fn value_string_missing_key() {
    let val = serde_json::json!({"key": "hello"});
    assert_eq!(value_string(&val, "missing"), None);
}

#[test]
fn value_string_non_string_value() {
    let val = serde_json::json!({"key": 42});
    assert_eq!(value_string(&val, "key"), None);
}

#[test]
fn value_string_null_value() {
    let val = serde_json::json!({"key": null});
    assert_eq!(value_string(&val, "key"), None);
}

// ── is_warehouse_primary_input_port ───────────────────────────────

#[test]
fn warehouse_primary_inputs_match_contract() {
    assert!(is_warehouse_primary_input_port(Some("location-in")));
    assert!(is_warehouse_primary_input_port(Some("operation-in")));
}

#[test]
fn warehouse_primary_inputs_reject_operational() {
    assert!(!is_warehouse_primary_input_port(Some("stock-in")));
    assert!(!is_warehouse_primary_input_port(Some("transfer-in")));
}

#[test]
fn warehouse_primary_inputs_reject_none() {
    assert!(!is_warehouse_primary_input_port(None));
}

#[test]
fn warehouse_primary_inputs_reject_unknown() {
    assert!(!is_warehouse_primary_input_port(Some("unknown-port")));
}

// ── is_warehouse_operational_input_port ───────────────────────────

#[test]
fn warehouse_operational_inputs_match_contract() {
    assert!(is_warehouse_operational_input_port(Some("stock-in")));
    assert!(is_warehouse_operational_input_port(Some("transfer-in")));
}

#[test]
fn warehouse_operational_inputs_reject_primary() {
    assert!(!is_warehouse_operational_input_port(Some("location-in")));
    assert!(!is_warehouse_operational_input_port(Some("operation-in")));
}

#[test]
fn warehouse_operational_inputs_reject_none() {
    assert!(!is_warehouse_operational_input_port(None));
}

// ── shared_semantic_pairing_contains ───────────────────────────────

#[test]
fn semantic_pairing_location_match() {
    assert!(shared_semantic_pairing_contains(
        Some("location-out"),
        Some("location-in"),
        Some("location")
    ));
}

#[test]
fn semantic_pairing_stock_routing_match() {
    assert!(shared_semantic_pairing_contains(
        Some("stock-out"),
        Some("stock-in"),
        Some("stock-routing")
    ));
}

#[test]
fn semantic_pairing_ticket_routing_match() {
    assert!(shared_semantic_pairing_contains(
        Some("ticket-out"),
        Some("ticket-in"),
        Some("ticket-routing")
    ));
}

#[test]
fn semantic_pairing_wrong_port_rejected() {
    assert!(!shared_semantic_pairing_contains(
        Some("stock-out"),
        Some("location-in"),
        Some("location")
    ));
}

#[test]
fn semantic_pairing_none_args() {
    assert!(!shared_semantic_pairing_contains(None, None, None));
}

#[test]
fn semantic_pairing_unknown_triple() {
    assert!(!shared_semantic_pairing_contains(
        Some("unknown-out"),
        Some("unknown-in"),
        Some("unknown-rel")
    ));
}

// ── has_semantic_fields ───────────────────────────────────────────

#[test]
fn has_semantic_fields_with_store_profile_id() {
    let nodes = vec![serde_json::json!({"store_profile_id": "sp-1"})];
    assert!(has_semantic_fields(&nodes, &[]));
}

#[test]
fn has_semantic_fields_with_metadata_store_profile_id() {
    let nodes = vec![serde_json::json!({"metadata": {"storeProfileId": "sp-1"}})];
    assert!(has_semantic_fields(&nodes, &[]));
}

#[test]
fn has_semantic_fields_with_wire_ports() {
    let wires = vec![serde_json::json!({"from_port_id": "location-out"})];
    assert!(has_semantic_fields(&[], &wires));
}

#[test]
fn has_semantic_fields_with_wire_relationship_type() {
    let wires = vec![serde_json::json!({"relationship_type": "location"})];
    assert!(has_semantic_fields(&[], &wires));
}

#[test]
fn has_semantic_fields_empty_graph() {
    assert!(!has_semantic_fields(&[], &[]));
}

#[test]
fn has_semantic_fields_legacy_geometric_only() {
    let nodes = vec![serde_json::json!({"id": "n1", "x": 100, "y": 200, "type": "workspace"})];
    let wires = vec![serde_json::json!({"from_node_id": "n1", "to_node_id": "n2"})];
    assert!(!has_semantic_fields(&nodes, &wires));
}

// ── semantic_branch_profile_id ────────────────────────────────────

#[test]
fn semantic_branch_profile_id_from_store_type() {
    let nodes = vec![serde_json::json!({
        "id": "b1", "type": "store", "store_profile_id": "sp-42"
    })];
    assert_eq!(semantic_branch_profile_id(&nodes, &[]), Some("sp-42"));
}

#[test]
fn semantic_branch_profile_id_from_branch_location_type() {
    let nodes = vec![serde_json::json!({
        "id": "b1", "type": "branch-location", "store_profile_id": "sp-99"
    })];
    assert_eq!(semantic_branch_profile_id(&nodes, &[]), Some("sp-99"));
}

#[test]
fn semantic_branch_profile_id_from_metadata() {
    let nodes = vec![serde_json::json!({
        "id": "b1", "type": "store",
        "metadata": {"storeProfileId": "sp-meta"}
    })];
    assert_eq!(semantic_branch_profile_id(&nodes, &[]), Some("sp-meta"));
}

#[test]
fn semantic_branch_profile_id_none_for_workspace() {
    let nodes = vec![serde_json::json!({"id": "w1", "type": "workspace"})];
    assert_eq!(semantic_branch_profile_id(&nodes, &[]), None);
}

#[test]
fn semantic_branch_profile_id_none_for_legacy_graph() {
    // Legacy graph has no semantic fields → has_semantic_fields returns false
    let nodes = vec![serde_json::json!({"id": "n1", "type": "workspace", "x": 0, "y": 0})];
    assert_eq!(semantic_branch_profile_id(&nodes, &[]), None);
}

// ── semantic_node_type ────────────────────────────────────────────

#[test]
fn semantic_node_type_present() {
    let node = serde_json::json!({"type": "warehouse"});
    assert_eq!(semantic_node_type(&node), Some("warehouse"));
}

#[test]
fn semantic_node_type_missing() {
    let node = serde_json::json!({"id": "n1"});
    assert_eq!(semantic_node_type(&node), None);
}

#[test]
fn semantic_node_type_non_string() {
    let node = serde_json::json!({"type": 42});
    assert_eq!(semantic_node_type(&node), None);
}

// ── ADR #45: endpoint predicates come from the contract ───────────
//
// Before ADR #45 the pairing table was shared but the endpoint rules — which
// node kinds may sit on each end of a row — were re-written by hand in four
// places: a Rust `match`, a Rust target-only pre-filter, and two TypeScript
// copies. These tests pin the evaluator that replaced them, which is now the
// only home for those rules.

fn typed_node(id: &str, node_type: &str, type_key: Option<&str>) -> Value {
    let mut node = json!({ "id": id, "type": node_type, "name": id });
    if let Some(type_key) = type_key {
        node["metadata"] = json!({ "typeKey": type_key });
    }
    node
}

fn wire_between(
    from: &Value,
    to: &Value,
    from_port: &str,
    to_port: &str,
    relationship: &str,
) -> Value {
    json!({
        "id": "w1",
        "from_node_id": from["id"],
        "to_node_id": to["id"],
        "from_port_id": from_port,
        "to_port_id": to_port,
        "relationship_type": relationship,
        "direction": "one-way",
    })
}

#[test]
fn a_non_workspace_node_wearing_the_restaurant_pos_key_is_refused_upstream_of_the_kds_check() {
    // ADR #45 follow-up #2. The KDS feed check used to test the source node's
    // type_key ALONE, so in principle a warehouse carrying "restaurant-pos"
    // could satisfy it. Building that graph to prove it turned up something
    // better: the wire-level contract gate added in section 1 rejects the
    // warehouse→KDS operation feed FIRST, so the weak predicate was never
    // reachable for this input. It was defence in depth that could not fire,
    // not a live hole — and this slice's change makes it consistent with the
    // adjacent retail_pos_ids set rather than fixing a shippable bug.
    //
    // Pinned here because the ORDER is the guarantee: if the wire gate is ever
    // loosened, this test tells us what the KDS check now has to catch.
    let mut root = typed_node("root", "branch-location", None);
    root["store_profile_id"] = json!("branch-1");
    let fake = typed_node("fake-wh", "warehouse", Some("restaurant-pos"));
    let kds = typed_node("kds-1", "workspace", Some("kds"));
    let wire = wire_between(&fake, &kds, "operation-out", "operation-in", "generic");

    let err = validate_semantic_json(&[root, fake, kds], &[wire])
        .expect_err("a warehouse is not a Restaurant POS, whatever type key it carries");
    let message = err.to_string();
    assert!(
        message.contains("incompatible semantic connection"),
        "the wire-level contract gate must be the one that refuses this feed, got {message}"
    );
    assert!(
        !message.contains("invalid-operation-source"),
        "if the KDS check is now reporting this, the wire gate has stopped catching it — \
         re-examine both rather than accepting this message"
    );
}

#[test]
fn node_kind_token_canonicalizes_the_branch_alias_and_workspace_family() {
    assert_eq!(
        node_kind_token(&typed_node("b", "store", None)),
        "branch-location",
        "`store` is the serialized alias; the contract speaks the canonical name"
    );
    assert_eq!(
        node_kind_token(&typed_node("w", "warehouse", None)),
        "warehouse"
    );
    assert_eq!(
        node_kind_token(&typed_node("h", "hardware", None)),
        "hardware"
    );
    assert_eq!(
        node_kind_token(&typed_node("k", "workspace", Some("kds"))),
        "workspace:kds"
    );
    // A workspace with no recorded type key is the Store POS baseline — the
    // same default `semantic_type_key` applies, so the two can never disagree.
    assert_eq!(
        node_kind_token(&typed_node("p", "workspace", None)),
        "workspace:store-pos"
    );
}

#[test]
fn endpoints_admit_declared_pairs_and_the_family_form() {
    // An exact declared pair.
    assert!(pairing_admits_kinds(
        "operation-out",
        "operation-in",
        "workspace:restaurant-pos",
        "workspace:kds"
    ));
    // A token written without a `:` suffix covers the family: the Location row
    // means "any workspace", not an enumeration of every type key.
    assert!(pairing_admits_kinds(
        "location-out",
        "location-in",
        "@branch-root",
        "workspace:store-pos"
    ));
    assert!(pairing_admits_kinds(
        "location-out",
        "location-in",
        "@branch-root",
        "warehouse"
    ));
    // The future-facing generic row carries the wildcard.
    assert!(pairing_admits_kinds(
        "generic-out",
        "generic-in",
        "hardware",
        "warehouse"
    ));
}

#[test]
fn endpoints_refuse_undeclared_pairs_and_unknown_kinds() {
    // The operation row's two admitted pairs are deliberately NOT the cross
    // product of its endpoints: a Store POS operational feed into a KDS is
    // undeclared, and this is why the contract lists pairs instead of sets.
    assert!(!pairing_admits_kinds(
        "operation-out",
        "operation-in",
        "workspace:store-pos",
        "workspace:kds"
    ));
    // A workspace may not originate a ticket feed; only a KDS may.
    assert!(!pairing_admits_kinds(
        "ticket-out",
        "ticket-in",
        "workspace:store-pos",
        "hardware"
    ));
    // Only the Branch Location owns location-out.
    assert!(!pairing_admits_kinds(
        "location-out",
        "location-in",
        "workspace:store-pos",
        "warehouse"
    ));
    // An unregistered workspace type is not authorable until the contract
    // declares it. That is the discipline ADR #45 buys: adding a POS type is a
    // contract edit, and both gates pick it up at once.
    assert!(!pairing_admits_kinds(
        "stock-out",
        "stock-in",
        "workspace:pharmacy-pos",
        "warehouse"
    ));
    // Unknown semantics fail closed, exactly as unknown port ids always have.
    assert!(!pairing_admits_kinds(
        "made-up-out",
        "stock-in",
        "warehouse",
        "warehouse"
    ));
}

#[test]
fn contract_gate_refuses_an_operation_feed_from_a_non_workspace_source() {
    // Regression for ADR #45 §1. The wire loop used to skip the contract check
    // for any operation-in wire whose TARGET was a KDS or a warehouse, without
    // ever inspecting the source — so this wire bypassed semantic validation
    // completely, while the frontend gate refused to offer it. The pre-filter
    // now requires a workspace source, so the gate runs.
    let hardware = typed_node("hw-1", "hardware", None);
    let kds = typed_node("kds-1", "workspace", Some("kds"));
    let wire = wire_between(&hardware, &kds, "operation-out", "operation-in", "generic");
    assert!(
        !semantic_wire_matches_contract(&wire, &hardware, &kds),
        "a hardware-sourced operational feed must not pass the contract gate"
    );
}

#[test]
fn contract_gate_still_admits_both_declared_operation_feeds() {
    let resto = typed_node("resto", "workspace", Some("restaurant-pos"));
    let kds = typed_node("kds", "workspace", Some("kds"));
    let store = typed_node("pos", "workspace", Some("store-pos"));
    let warehouse = typed_node("wh", "warehouse", None);
    assert!(semantic_wire_matches_contract(
        &wire_between(&resto, &kds, "operation-out", "operation-in", "generic"),
        &resto,
        &kds
    ));
    assert!(semantic_wire_matches_contract(
        &wire_between(
            &store,
            &warehouse,
            "operation-out",
            "operation-in",
            "generic"
        ),
        &store,
        &warehouse
    ));
}

// ── ADR #45 §2: the generated cross-language corpus ───────────────
//
// The corpus is every (pairing row × source kind × target kind) combination,
// and `topologySemantics.matrix.json` records the verdicts the Rust evaluator
// produced when it was last regenerated. BOTH gates assert against that file,
// so changing either evaluator without regenerating the matrix fails a test.
// That is the mechanism: a contract change has to become a deliberate,
// reviewable act whose blast radius shows up as a matrix diff, rather than a
// silent disagreement between two languages that a merchant discovers by
// pressing Apply.
//
// Regenerate with:
//   TOPOLOGY_MATRIX_UPDATE=1 cargo test -p foundation --lib topology_matrix
//
// The golden is Rust-generated on purpose: the backend is the persistence
// authority, so it defines what a wire that survives means. The TypeScript side
// (ui/src/__tests__/topologyMatrix.test.ts) is the one that catches the canvas
// drifting away from it.

/// Kinds the corpus probes. The first six come from the contract's own
/// `nodeKinds` plus `endpointWorkspaceTypeKeys`; the rest are deliberately undeclared,
/// so fail-closed behaviour is pinned in the golden rather than assumed.
fn corpus_kinds() -> Vec<&'static str> {
    vec![
        "branch-location",
        "warehouse",
        "hardware",
        "workspace:store-pos",
        "workspace:restaurant-pos",
        "workspace:kds",
        // An unregistered POS type, a purpose_key that is not a type_key, and
        // plain nonsense. None of the three may author a wire.
        "workspace:pharmacy-pos",
        "workspace:general",
        "not-a-kind",
    ]
}

fn matrix_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/topologySemantics.matrix.json")
}

/// Build the full verdict matrix by asking the live evaluator, never by
/// restating a rule — so the golden can only ever record what the code decides.
fn build_matrix() -> Value {
    let contract = shared_topology_semantics();
    let pairings = contract
        .get("semanticPairings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let kinds: Vec<Value> = corpus_kinds()
        .iter()
        .map(|kind| Value::String((*kind).to_string()))
        .collect();
    let rows: Vec<Value> = pairings
        .iter()
        .map(|row| {
            let source = value_string(row, "source").unwrap_or_default();
            let target = value_string(row, "target").unwrap_or_default();
            let mut verdicts = serde_json::Map::new();
            for from in corpus_kinds() {
                for to in corpus_kinds() {
                    verdicts.insert(
                        format!("{from}|{to}"),
                        Value::Bool(pairing_admits_kinds(source, target, from, to)),
                    );
                }
            }
            json!({
                "source": source,
                "target": target,
                "relationshipType": value_string(row, "relationshipType").unwrap_or_default(),
                "verdicts": Value::Object(verdicts),
            })
        })
        .collect();
    json!({
        "generatedBy": "oz-core pairing_admits_kinds (ADR #45 §2)",
        "contractSchemaVersion": contract.get("schemaVersion").cloned().unwrap_or(Value::Null),
        "kinds": kinds,
        "rows": rows,
    })
}

#[test]
fn topology_matrix_golden_matches_the_rust_evaluator() {
    let path = matrix_path();
    let expected = build_matrix();
    if std::env::var("TOPOLOGY_MATRIX_UPDATE").is_ok() {
        let rendered = serde_json::to_string_pretty(&expected).expect("matrix must serialize");
        std::fs::write(&path, format!("{rendered}\n")).expect("matrix must be writable");
        return;
    }
    assert!(
        path.exists(),
        "topology matrix golden missing at {} — regenerate with \
         TOPOLOGY_MATRIX_UPDATE=1 cargo test -p foundation --lib topology_matrix",
        path.display()
    );
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let golden: Value = serde_json::from_slice(&bytes).expect("matrix golden must be valid JSON");
    assert_eq!(
        golden, expected,
        "the Rust topology evaluator no longer matches \
         foundation/src/topologySemantics.matrix.json — either restore the \
         evaluator, or regenerate the golden deliberately and review the matrix \
         diff (ADR #45 §2)"
    );
}

#[test]
fn topology_matrix_covers_every_contract_row_and_declared_kind() {
    // Guards the golden against going stale in the quiet direction: a new
    // pairing row or a newly declared workspace type must land in the corpus,
    // so the matrix cannot silently stop covering part of the contract.
    let golden = build_matrix();
    let pairings = shared_topology_semantics()
        .get("semanticPairings")
        .and_then(Value::as_array)
        .expect("contract must declare semanticPairings");
    let rows = golden["rows"].as_array().expect("matrix rows");
    assert_eq!(
        rows.len(),
        pairings.len(),
        "the matrix must hold exactly one row per contract pairing"
    );
    let kinds = golden["kinds"].as_array().expect("matrix kinds");
    let declared = shared_topology_semantics()
        .get("endpointWorkspaceTypeKeys")
        .and_then(Value::as_array)
        .expect("contract must declare endpointWorkspaceTypeKeys");
    for key in declared {
        let token = format!("workspace:{}", key.as_str().expect("type keys are strings"));
        assert!(
            kinds.iter().any(|k| k.as_str() == Some(token.as_str())),
            "declared workspace type {token} is missing from the corpus kinds"
        );
    }
    for kind in ["branch-location", "warehouse", "hardware"] {
        assert!(
            kinds.iter().any(|k| k.as_str() == Some(kind)),
            "node kind {kind} is missing from the corpus kinds"
        );
    }
}

#[test]
fn a_duplicate_node_id_now_outranks_the_structural_checks() {
    // ADR #45 §4.3 follow-up. This began life as a characterization test pinning
    // a DIVERGENCE: the backend reported `missing-branch-location` for a graph
    // that also had two nodes sharing an id, while the TypeScript tier table
    // names `duplicate-node` first. Its own comment said to rewrite it if the
    // backend ever ordered properly - and it now does, because the duplicate is
    // refused at index-build time before any structural gate runs.
    //
    // Kept rather than deleted: it is the regression test for the case that
    // motivated the fix, and it records that the two surfaces agree here.
    let warehouse_a = typed_node("wh", "warehouse", None);
    let warehouse_b = typed_node("wh", "warehouse", None);
    let admin = typed_node("adm", "workspace", Some("admin"));
    let wire = wire_between(&warehouse_a, &admin, "stock-out", "stock-in", "stock");

    let err = validate_semantic_json(&[warehouse_a, warehouse_b, admin], &[wire])
        .expect_err("a graph with no branch location must not validate");
    assert_eq!(validation_code(&err), "duplicate-node");
}

#[test]
fn the_backend_and_the_tier_order_agree_on_an_illegal_wire_before_a_missing_input() {
    // The other half of the record: for at least one two-defect graph the two
    // implementations do agree, so the divergence above is a specific gap rather
    // than a blanket incompatibility. Recording agreement matters as much -
    // otherwise the follow-up reads as though nothing lines up.
    //
    // Here a warehouse feeds an unregistered workspace type (invalid-semantic-
    // connection, tier 3) and the graph also has no branch location (tier 2).
    // Both surfaces name the tier-2 problem first.
    let warehouse = typed_node("wh", "warehouse", None);
    let admin = typed_node("adm", "workspace", Some("admin"));
    let wire = wire_between(&warehouse, &admin, "stock-out", "stock-in", "stock");

    let err = validate_semantic_json(&[warehouse, admin], &[wire])
        .expect_err("an unregistered workspace type must not validate");
    assert_eq!(validation_code(&err), "missing-branch-location");
}

#[test]
fn two_nodes_sharing_an_id_are_refused_before_anything_reads_the_index() {
    // ADR #45 §4.3 follow-up. The backend had no duplicate-node check at all:
    // the graph index used `entry(id).or_insert(node)`, which silently dropped
    // the second node and then validated the collapsed graph. `Ok(())` was the
    // real answer before this commit - confirmed by probe, not inferred.
    //
    // This is the one defect the tier ordering cannot express as a preference:
    // with two nodes claiming one id, every later lookup by id resolves to an
    // arbitrary one of them, so a graph the UI calls unreadable passed the
    // core validator. (The Apply gate had its own check, so this was not
    let mut root = typed_node("root", "branch-location", None);
    root["store_profile_id"] = json!("branch-1");
    let warehouse = typed_node("wh", "warehouse", None);
    let impostor = typed_node("wh", "workspace", Some("kds"));
    let wire = wire_between(&root, &warehouse, "location-out", "location-in", "location");

    let err = validate_semantic_json(&[root, warehouse, impostor], &[wire])
        .expect_err("two nodes must not share one id");
    assert_eq!(validation_code(&err), "duplicate-node");
}

#[test]
fn distinct_ids_still_validate_after_the_duplicate_guard_lands() {
    // Guards the fix itself: `insert` replaces rather than `or_insert`-skips, so
    // a mis-placed early return here would reject ordinary graphs.
    let mut root = typed_node("root", "branch-location", None);
    root["store_profile_id"] = json!("branch-1");
    let warehouse = typed_node("wh", "warehouse", None);
    let wire = wire_between(&root, &warehouse, "location-out", "location-in", "location");
    assert!(validate_semantic_json(&[root, warehouse], &[wire]).is_ok());
}

#[test]
fn a_device_wired_to_two_ticket_sources_is_refused() {
    // ADR #45 §4.3 follow-up, and the last item of the validation-code coverage
    // audit. This rule lived only in the TypeScript validator: two ticket feeds
    // into one device leave routing undefined, so which queue a ticket reaches
    // depends on wire order. The backend cannot accept that graph.
    // The contract admits ticket-routing only as
    // `workspace:kds --ticket-out--> hardware`, so the feed must come from a KDS
    // workspace. The first version of this test wired it from a branch-location on
    // `location-out` — a pairing the contract itself rejects — so it proved the
    // rule fires on a graph the wire gate would have refused regardless. That is a
    // weaker claim than the test appeared to make.
    let mut root = typed_node("root", "branch-location", None);
    root["store_profile_id"] = json!("branch-1");
    let kds = typed_node("kds-1", "workspace", Some("kds"));
    let printer = typed_node("printer", "hardware", None);
    let feed_a = wire_between(&kds, &printer, "ticket-out", "ticket-in", "ticket-routing");
    let mut feed_b = feed_a.clone();
    feed_b["id"] = json!("w2");

    let err = validate_semantic_json(&[root, kds, printer], &[feed_a, feed_b])
        .expect_err("one device must not take two ticket sources");
    assert_eq!(validation_code(&err), "multiple-ticket-inputs");
}

#[test]
fn a_single_ticket_source_does_not_trip_the_cardinality_rule() {
    // The other direction. A check written as `>= 1` instead of `> 1` would
    // reject every legal diagram, and the test above would still pass.
    //
    // Asserted as "not THIS code" rather than `is_ok()`, because a bare hardware
    // node with one feed is rejected by an unrelated rule further down (it has no
    // location input). Requiring `is_ok()` here would have made the guard depend
    // on rules it is not testing, and the first honest version of this test duly
    // failed for exactly that reason.
    let mut root = typed_node("root", "branch-location", None);
    root["store_profile_id"] = json!("branch-1");
    let kds = typed_node("kds-1", "workspace", Some("kds"));
    let printer = typed_node("printer", "hardware", None);
    let feed = wire_between(&kds, &printer, "ticket-out", "ticket-in", "ticket-routing");

    let outcome = validate_semantic_json(&[root, kds, printer], &[feed]);
    if let Err(err) = &outcome {
        assert_ne!(
            validation_code(err),
            "multiple-ticket-inputs",
            "one ticket source must not be read as two"
        );
    }
}

// ── Coverage-floor repair (2026-12-25): refusal paths of the semantic gates ──
//
// The topology engine moved from kasirmu-core into foundation, and its
// happy paths plus a handful of refusals came with it — but most
// `validate_semantic_json` error branches had no test at this tier, which
// is what dropped foundation below its 97% floor. Each test below pins a
// refusal (code + the ids a caller surfaces) or an accepted shape the
// gates deliberately allow, through the public validator wherever the
// branch is reachable that way. The two direct-gate tests say why they
// cannot go through the validator.

fn branch_with_profile() -> Value {
    semantic_node("branch", "branch-location", Some("default"))
}

fn workspace_with_purpose(id: &str, type_key: &str, purpose_key: &str) -> Value {
    let mut node = typed_node(id, "workspace", Some(type_key));
    node["metadata"]["purposeKey"] = json!(purpose_key);
    node
}

fn operation_wire(id: &str, from_node_id: &str, to_node_id: &str) -> Value {
    json!({
        "id": id,
        "from_node_id": from_node_id,
        "to_node_id": to_node_id,
        "direction": "one-way",
        "from_port_id": "operation-out",
        "to_port_id": "operation-in",
        "relationship_type": "generic",
    })
}

#[test]
fn multiple_branch_locations_are_refused_with_the_count() {
    // The `store` alias counts as a Branch Location too: a graph carrying
    // one of each spelling still has two branch roots, and location wires
    // would have no single owner.
    let nodes = vec![
        branch_with_profile(),
        semantic_node("branch-2", "store", Some("other")),
        semantic_node("ws-1", "workspace", None),
    ];
    let wires = vec![semantic_location_wire("loc-1", "ws-1")];
    let err =
        validate_semantic_json(&nodes, &wires).expect_err("two branch roots must not validate");
    assert_eq!(validation_code(&err), "multiple-branch-locations");
    assert!(
        err.message.contains("found 2"),
        "the count is the guidance the UI shows, got: {}",
        err.message
    );
    assert_eq!(err.node_id, None);
}

#[test]
fn branch_location_without_a_profile_identity_is_refused() {
    for branch in [
        semantic_node("branch", "branch-location", None),
        semantic_node("branch", "branch-location", Some("")),
    ] {
        let nodes = vec![branch, semantic_node("ws-1", "workspace", None)];
        let wires = vec![semantic_location_wire("loc-1", "ws-1")];
        let err = validate_semantic_json(&nodes, &wires)
            .expect_err("a branch with no store_profile_id has no identity to own wires");
        assert_eq!(validation_code(&err), "branch-location-missing-identity");
        assert_eq!(err.node_id.as_deref(), Some("branch"));
    }

    // No id at all is the same refusal, not a panic or a silent pass: the
    // branch cannot be the target of any location wire.
    let id_less = json!({ "type": "branch-location", "store_profile_id": "default" });
    let nodes = vec![id_less, semantic_node("ws-1", "workspace", None)];
    let err =
        validate_semantic_json(&nodes, &[]).expect_err("a branch with no id must not validate");
    assert_eq!(validation_code(&err), "branch-location-missing-identity");
}

#[test]
fn branch_profile_id_may_come_from_metadata() {
    // The canvas writes `metadata.storeProfileId`; the validator must
    // accept that spelling as the branch identity, not only the
    // top-level `store_profile_id` the desktop Apply path writes.
    let mut branch = typed_node("branch", "branch-location", None);
    branch["metadata"] = json!({ "storeProfileId": "default" });
    let nodes = vec![branch, semantic_node("ws-1", "workspace", None)];
    let wires = vec![semantic_location_wire("loc-1", "ws-1")];
    validate_semantic_json(&nodes, &wires).expect("metadata storeProfileId is a branch identity");
}

#[test]
fn duplicate_location_wire_is_refused() {
    let nodes = vec![
        branch_with_profile(),
        semantic_node("ws-1", "workspace", None),
    ];
    let wires = vec![
        semantic_location_wire("loc-1", "ws-1"),
        semantic_location_wire("loc-2", "ws-1"),
    ];
    let err = validate_semantic_json(&nodes, &wires)
        .expect_err("the same location edge twice is a duplicate, not two inputs");
    assert_eq!(validation_code(&err), "duplicate-wire");
    assert_eq!(err.wire_id.as_deref(), Some("loc-2"));
}

#[test]
fn invalid_location_connections_are_refused() {
    let nodes = vec![
        branch_with_profile(),
        semantic_node("ws-1", "workspace", None),
        typed_node("printer", "hardware", None),
    ];
    let variant = |id: &str, from: &str, from_port: &str, to: &str, to_port: &str| {
        json!({
            "id": id,
            "from_node_id": from,
            "to_node_id": to,
            "direction": "one-way",
            "from_port_id": from_port,
            "to_port_id": to_port,
            "relationship_type": "location",
        })
    };
    // Each variant breaks exactly one clause of the location gate: source
    // is not the branch, wrong source port, wrong target port, target is
    // hardware. (A target that does not exist is refused earlier by the
    // endpoint gate — see below.)
    for wire in [
        variant("bad-source", "ws-1", "location-out", "ws-1", "location-in"),
        variant(
            "bad-from-port",
            "branch",
            "generic-out",
            "ws-1",
            "location-in",
        ),
        variant(
            "bad-to-port",
            "branch",
            "location-out",
            "ws-1",
            "operation-in",
        ),
        variant(
            "bad-target-kind",
            "branch",
            "location-out",
            "printer",
            "location-in",
        ),
    ] {
        let wire_id = wire["id"].as_str().unwrap().to_owned();
        let err = validate_semantic_json(&nodes, &[wire])
            .expect_err("an invalid location wire must not validate");
        assert_eq!(
            validation_code(&err),
            "invalid-location-connection",
            "{wire_id}"
        );
        assert_eq!(err.wire_id.as_deref(), Some(wire_id.as_str()));
    }

    // A location wire to a missing target surfaces the endpoint gate
    // first, matching the frontend contract's precedence: a missing node
    // is more fundamental than a wrong connection.
    let wire = variant(
        "bad-target-missing",
        "branch",
        "location-out",
        "ghost",
        "location-in",
    );
    let err = validate_semantic_json(&nodes, &[wire])
        .expect_err("a location wire to nowhere must not validate");
    assert_eq!(validation_code(&err), "unknown-wire-endpoint");
    assert_eq!(err.wire_id.as_deref(), Some("bad-target-missing"));
    assert_eq!(err.node_id.as_deref(), Some("ghost"));
}

#[test]
fn location_wire_direction_is_presentation_only() {
    // Direction is deliberately not gated (frontend contract): cycling a
    // location wire's direction in the editor must not make a valid graph
    // unpersistable.
    for direction in ["one-way", "reverse", "two-way"] {
        let nodes = vec![
            branch_with_profile(),
            semantic_node("ws-1", "workspace", None),
        ];
        let mut wire = semantic_location_wire("loc-1", "ws-1");
        wire["direction"] = json!(direction);
        validate_semantic_json(&nodes, &[wire])
            .unwrap_or_else(|err| panic!("direction {direction} must pass: {err}"));
    }
}

#[test]
fn ambiguous_legacy_wire_is_refused_by_the_validator() {
    let nodes = vec![
        typed_node("ws-1", "workspace", Some("store-pos")),
        typed_node("ws-2", "workspace", Some("store-pos")),
    ];
    let wire = json!({
        "id": "g-1",
        "from_node_id": "ws-1",
        "to_node_id": "ws-2",
        "direction": "one-way",
    });
    let err = validate_semantic_json(&nodes, &[wire])
        .expect_err("a geometric workspace-to-workspace wire has no semantic migration");
    assert_eq!(validation_code(&err), "ambiguous-legacy-wire");
    assert_eq!(err.wire_id.as_deref(), Some("g-1"));
    assert!(err.message.contains("g-1"), "got: {}", err.message);

    // An id-less legacy wire is refused the same way, reported as
    // `<unknown>` rather than panicking on the missing id.
    let anonymous = json!({
        "from_node_id": "ws-1",
        "to_node_id": "ws-2",
        "direction": "one-way",
    });
    let err = validate_semantic_json(&nodes, &[anonymous])
        .expect_err("an anonymous ambiguous wire must not validate");
    assert_eq!(validation_code(&err), "ambiguous-legacy-wire");
    assert_eq!(err.wire_id, None);
    assert!(err.message.contains("<unknown>"), "got: {}", err.message);
}

#[test]
fn known_legacy_identities_are_not_ambiguous() {
    // The deterministic legacy migrations: each of these geometric wires
    // has exactly one semantic reading, so the migration path must keep
    // accepting them.
    let pairs: Vec<(Value, Value)> = vec![
        (
            typed_node("a", "branch-location", None),
            typed_node("b", "workspace", Some("store-pos")),
        ),
        (
            typed_node("a", "store", None),
            typed_node("b", "warehouse", None),
        ),
        (
            typed_node("a", "workspace", Some("store-pos")),
            typed_node("b", "warehouse", None),
        ),
        (
            typed_node("a", "workspace", Some("restaurant-pos")),
            typed_node("b", "workspace", Some("kds")),
        ),
        (
            typed_node("a", "workspace", Some("kds")),
            typed_node("b", "hardware", None),
        ),
    ];
    for (from, to) in &pairs {
        let nodes = [from.clone(), to.clone()];
        let node_by_id: std::collections::HashMap<&str, &Value> = nodes
            .iter()
            .filter_map(|node| value_string(node, "id").map(|id| (id, node)))
            .collect();
        let wire = json!({ "id": "g-1", "from_node_id": "a", "to_node_id": "b" });
        assert!(
            !ambiguous_legacy_wire(&node_by_id, &wire),
            "{} -> {} is a known legacy identity",
            node_kind_token(from),
            node_kind_token(to)
        );
    }

    // A wire whose endpoint is not in the graph is not "ambiguous" — this
    // predicate only judges wires between two known nodes. (Whether a
    // dangling wire should validate at all is a separate question; this
    // pins only that the ambiguity gate does not claim it.)
    let ws = typed_node("ws-1", "workspace", Some("store-pos"));
    let node_by_id: std::collections::HashMap<&str, &Value> = [("ws-1", &ws)].into_iter().collect();
    for wire in [
        json!({ "id": "g-2", "from_node_id": "ghost", "to_node_id": "ws-1" }),
        json!({ "id": "g-3", "from_node_id": "ws-1", "to_node_id": "ghost" }),
    ] {
        assert!(!ambiguous_legacy_wire(&node_by_id, &wire));
    }

    // And a purely legacy geometric graph remains readable end to end.
    let nodes = vec![
        typed_node("branch", "branch-location", None),
        typed_node("ws-1", "workspace", Some("store-pos")),
    ];
    let wire = json!({ "id": "g-4", "from_node_id": "branch", "to_node_id": "ws-1" });
    validate_semantic_json(&nodes, &[wire])
        .expect("legacy geometric payloads remain readable during migration");
}

#[test]
fn cycle_finder_ignores_dangling_and_id_less_wires() {
    let nodes = vec![json!({ "id": "a" }), json!({ "id": "b" })];
    let wires = vec![
        json!({ "id": "w1" }),
        json!({ "id": "w2", "from_node_id": "a" }),
        json!({ "id": "w3", "from_node_id": "ghost", "to_node_id": "a" }),
        json!({ "id": "w4", "from_node_id": "a", "to_node_id": "ghost" }),
        json!({ "id": "w5", "from_node_id": "a", "to_node_id": "b" }),
    ];
    assert_eq!(find_directed_cycle_node(&nodes, &wires), None);

    // A self-loop is a cycle of length one.
    let self_loop = vec![json!({ "id": "w6", "from_node_id": "a", "to_node_id": "a" })];
    assert_eq!(
        find_directed_cycle_node(&nodes, &self_loop).as_deref(),
        Some("a")
    );
}

#[test]
fn semantic_wire_gate_refuses_missing_fields_and_unknown_triples() {
    let resto = typed_node("resto", "workspace", Some("restaurant-pos"));
    let kds = typed_node("kds", "workspace", Some("kds"));
    // Missing relationship_type: the triple cannot be looked up, so the
    // wire fails closed instead of being waved through as legacy.
    let incomplete = json!({
        "id": "w1",
        "from_node_id": "resto",
        "to_node_id": "kds",
        "from_port_id": "operation-out",
        "to_port_id": "operation-in",
    });
    assert!(!semantic_wire_matches_contract(&incomplete, &resto, &kds));
    // A triple the contract does not declare at all.
    let unknown = wire_between(&resto, &kds, "made-up-out", "made-up-in", "generic");
    assert!(!semantic_wire_matches_contract(&unknown, &resto, &kds));
}

#[test]
fn node_kind_token_for_untyped_and_unknown_nodes() {
    // No `type` at all: the empty token, which no endpoint admits.
    assert_eq!(node_kind_token(&json!({ "id": "x" })), "");
    assert!(!pairing_admits_kinds(
        "location-out",
        "location-in",
        "",
        "warehouse"
    ));
    // An undeclared type passes through verbatim and is refused by the
    // endpoint table, not silently mapped to a known kind.
    assert_eq!(node_kind_token(&typed_node("x", "kiosk", None)), "kiosk");
    assert!(!pairing_admits_kinds(
        "location-out",
        "location-in",
        "kiosk",
        "warehouse"
    ));
}

#[test]
fn hardware_node_without_an_id_is_not_ticket_checked() {
    // The split-input index skips id-less hardware (it cannot be the
    // target of a ticket wire) instead of refusing the whole graph at
    // index time; identified hardware is still indexed.
    let nodes = vec![
        json!({ "type": "hardware" }),
        typed_node("printer", "hardware", None),
    ];
    let index = index_nodes_and_reject_split_inputs(&nodes, &[])
        .expect("id-less hardware must not fail indexing");
    assert_eq!(index.len(), 1);
    assert!(index.contains_key("printer"));
}

#[test]
fn restaurant_pos_operation_feed_satisfies_a_kds() {
    // The canonical restaurant graph: the KDS takes its one primary
    // input from the Restaurant POS operation feed, not from a location
    // wire. Both KDS purposes are accepted.
    for purpose in ["general", "kitchen-hot-line"] {
        let nodes = vec![
            branch_with_profile(),
            workspace_with_purpose("resto", "restaurant-pos", "dining-room"),
            workspace_with_purpose("kds-1", "kds", purpose),
        ];
        let wires = vec![
            semantic_location_wire("loc-1", "resto"),
            operation_wire("op-1", "resto", "kds-1"),
        ];
        validate_semantic_json(&nodes, &wires)
            .unwrap_or_else(|err| panic!("KDS purpose {purpose} must pass: {err}"));
    }
}

#[test]
fn kds_fed_by_a_store_pos_is_refused_as_invalid_operation_source() {
    // A Store POS operation feed reaches the KDS-specific gate (the wire
    // loop defers workspace-sourced operation feeds to it) and is refused
    // there with the specific code, not the broad semantic one.
    let nodes = vec![
        branch_with_profile(),
        typed_node("pos", "workspace", Some("store-pos")),
        typed_node("kds-1", "workspace", Some("kds")),
    ];
    let wires = vec![
        semantic_location_wire("loc-1", "pos"),
        operation_wire("op-1", "pos", "kds-1"),
    ];
    let err =
        validate_semantic_json(&nodes, &wires).expect_err("a KDS must be fed by a Restaurant POS");
    assert_eq!(validation_code(&err), "invalid-operation-source");
    assert_eq!(err.node_id.as_deref(), Some("kds-1"));
    assert_eq!(err.wire_id.as_deref(), Some("op-1"));
    assert_eq!(err.port_id.as_deref(), Some("operation-in"));
    assert!(
        err.message.contains("Restaurant POS"),
        "got: {}",
        err.message
    );

    // A feed from a node that is not in the graph is refused earlier, by
    // the endpoint gate: a missing node is more fundamental than a wrong
    // source (the frontend tier table ranks unknown-wire-endpoint above
    // invalid-operation-source).
    let nodes = vec![
        branch_with_profile(),
        typed_node("kds-1", "workspace", Some("kds")),
    ];
    let wires = vec![operation_wire("op-1", "ghost", "kds-1")];
    let err = validate_semantic_json(&nodes, &wires)
        .expect_err("a KDS fed from nowhere must not validate");
    assert_eq!(validation_code(&err), "unknown-wire-endpoint");
}

#[test]
fn workspace_input_cardinality_refusals_name_the_missing_or_extra_input() {
    // Non-KDS workspace with no location wire.
    let nodes = vec![
        branch_with_profile(),
        typed_node("ws-1", "workspace", Some("store-pos")),
    ];
    let err = validate_semantic_json(&nodes, &[])
        .expect_err("a workspace needs exactly one location input");
    assert_eq!(validation_code(&err), "missing-location-input");
    assert_eq!(err.node_id.as_deref(), Some("ws-1"));
    assert_eq!(err.port_id.as_deref(), Some("location-in"));
    assert!(err.message.contains("Location In"), "got: {}", err.message);
    assert!(err.message.contains("found 0"), "got: {}", err.message);

    // KDS with no operation feed.
    let nodes = vec![
        branch_with_profile(),
        typed_node("kds-1", "workspace", Some("kds")),
    ];
    let err =
        validate_semantic_json(&nodes, &[]).expect_err("a KDS needs exactly one operation input");
    assert_eq!(validation_code(&err), "missing-operation-input");
    assert_eq!(err.port_id.as_deref(), Some("operation-in"));
    assert!(err.message.contains("Operation In"), "got: {}", err.message);

    // KDS with two operation feeds: routing would depend on wire order.
    let nodes = vec![
        branch_with_profile(),
        typed_node("resto-1", "workspace", Some("restaurant-pos")),
        typed_node("resto-2", "workspace", Some("restaurant-pos")),
        typed_node("kds-1", "workspace", Some("kds")),
    ];
    let wires = vec![
        semantic_location_wire("loc-1", "resto-1"),
        semantic_location_wire("loc-2", "resto-2"),
        operation_wire("op-1", "resto-1", "kds-1"),
        operation_wire("op-2", "resto-2", "kds-1"),
    ];
    let err =
        validate_semantic_json(&nodes, &wires).expect_err("a KDS takes exactly one operation feed");
    assert_eq!(validation_code(&err), "multiple-operation-inputs");
    assert!(err.message.contains("found 2"), "got: {}", err.message);
}

#[test]
fn workspace_gate_refuses_two_location_inputs() {
    // Direct-gate test: through `validate_semantic_json` the duplicate-
    // wire gate fires first on two identical location edges, so this
    // branch is defence in depth. Pin the gate's own contract anyway —
    // if the upstream gate is ever loosened, a workspace with two
    // location inputs must still be refused here.
    let branch = branch_with_profile();
    let ws = typed_node("ws-1", "workspace", Some("store-pos"));
    let nodes = vec![branch, ws];
    let node_by_id: std::collections::HashMap<&str, &Value> = nodes
        .iter()
        .filter_map(|node| value_string(node, "id").map(|id| (id, node)))
        .collect();
    let loc_a = semantic_location_wire("loc-1", "ws-1");
    let loc_b = semantic_location_wire("loc-2", "ws-1");
    let incoming: std::collections::HashMap<&str, Vec<&Value>> =
        [("ws-1", vec![&loc_a, &loc_b])].into_iter().collect();
    let err = check_workspaces(&nodes, &node_by_id, &incoming, &["ws-1"])
        .expect_err("two location inputs must be refused");
    assert_eq!(validation_code(&err), "multiple-location-inputs");
    assert_eq!(err.port_id.as_deref(), Some("location-in"));
}

#[test]
fn declared_purpose_type_pairs_are_accepted() {
    // Every (purpose, type) pair the matrix declares for a location-fed
    // workspace. KDS pairs are covered by the restaurant graph test,
    // which is the only shape a KDS validates in.
    for (type_key, purpose) in [
        ("store-pos", "general"),
        ("store-pos", "checkout"),
        ("store-pos", "returns"),
        ("restaurant-pos", "general"),
        ("restaurant-pos", "dining-room"),
        ("warehouse", "general"),
        ("warehouse", "stock-control"),
        ("warehouse", "receiving"),
    ] {
        let nodes = vec![
            branch_with_profile(),
            workspace_with_purpose("ws-1", type_key, purpose),
        ];
        let wires = vec![semantic_location_wire("loc-1", "ws-1")];
        validate_semantic_json(&nodes, &wires)
            .unwrap_or_else(|err| panic!("{purpose} for {type_key} must pass: {err}"));
    }
}

#[test]
fn undeclared_purpose_type_pairs_are_refused() {
    for (type_key, purpose) in [
        ("kds", "checkout"),
        ("warehouse", "dining-room"),
        ("store-pos", "stock-control"),
        ("restaurant-pos", "receiving"),
        ("admin", "general"),
        ("inventory", "general"),
        ("store-pos", "bogus-purpose"),
    ] {
        let nodes = vec![
            branch_with_profile(),
            workspace_with_purpose("ws-1", type_key, purpose),
        ];
        let err = validate_semantic_json(&nodes, &[])
            .expect_err("an undeclared purpose/type pair must not validate");
        assert_eq!(
            validation_code(&err),
            "invalid-purpose",
            "{purpose}/{type_key}"
        );
        assert!(
            err.message.contains(purpose) && err.message.contains(type_key),
            "the message must name both keys, got: {}",
            err.message
        );
    }
}

#[test]
fn warehouse_without_a_primary_input_is_refused() {
    let nodes = vec![branch_with_profile(), typed_node("wh", "warehouse", None)];
    let err = validate_semantic_json(&nodes, &[]).expect_err("a warehouse needs one primary input");
    assert_eq!(validation_code(&err), "missing-warehouse-input");
    assert_eq!(err.node_id.as_deref(), Some("wh"));
    assert_eq!(err.port_id.as_deref(), Some("location-in"));
}

#[test]
fn warehouse_operation_feed_from_store_pos_is_accepted() {
    // The Retail POS operation feed is a warehouse's primary input in
    // place of a location wire — no location edge to the warehouse.
    let nodes = vec![
        branch_with_profile(),
        typed_node("pos", "workspace", Some("store-pos")),
        typed_node("wh", "warehouse", None),
    ];
    let wires = vec![
        semantic_location_wire("loc-1", "pos"),
        operation_wire("op-1", "pos", "wh"),
    ];
    validate_semantic_json(&nodes, &wires)
        .expect("store-pos operation feed is a declared warehouse primary input");
}

#[test]
fn warehouse_with_two_primary_inputs_is_refused() {
    // Location plus operation: two primary scopes for one stock room.
    // The operation wire is the one reported as the extra input.
    let nodes = vec![
        branch_with_profile(),
        typed_node("pos", "workspace", Some("store-pos")),
        typed_node("wh", "warehouse", None),
    ];
    let wires = vec![
        semantic_location_wire("loc-1", "pos"),
        semantic_location_wire("loc-2", "wh"),
        operation_wire("op-1", "pos", "wh"),
    ];
    let err = validate_semantic_json(&nodes, &wires)
        .expect_err("a warehouse accepts only one primary input");
    assert_eq!(validation_code(&err), "multiple-warehouse-inputs");
    assert_eq!(err.node_id.as_deref(), Some("wh"));
    assert_eq!(err.wire_id.as_deref(), Some("op-1"));
    assert_eq!(err.port_id.as_deref(), Some("operation-in"));

    // Two operation feeds are refused the same way, reporting the first.
    let nodes = vec![
        branch_with_profile(),
        typed_node("pos-1", "workspace", Some("store-pos")),
        typed_node("pos-2", "workspace", Some("store-pos")),
        typed_node("wh", "warehouse", None),
    ];
    let wires = vec![
        semantic_location_wire("loc-1", "pos-1"),
        semantic_location_wire("loc-2", "pos-2"),
        operation_wire("op-1", "pos-1", "wh"),
        operation_wire("op-2", "pos-2", "wh"),
    ];
    let err =
        validate_semantic_json(&nodes, &wires).expect_err("two operation feeds must not validate");
    assert_eq!(validation_code(&err), "multiple-warehouse-inputs");
    assert_eq!(err.wire_id.as_deref(), Some("op-1"));
}

#[test]
fn warehouse_gate_refuses_two_location_inputs() {
    // Direct-gate test, same reasoning as the workspace twin: two
    // identical location edges trip `duplicate-wire` first through the
    // validator, so the location-only arm of this gate is defence in
    // depth. It must still refuse, reporting the second wire.
    let warehouse = typed_node("wh", "warehouse", None);
    let nodes = vec![warehouse];
    let node_by_id: std::collections::HashMap<&str, &Value> = nodes
        .iter()
        .filter_map(|node| value_string(node, "id").map(|id| (id, node)))
        .collect();
    let loc_a = semantic_location_wire("loc-1", "wh");
    let loc_b = semantic_location_wire("loc-2", "wh");
    let incoming: std::collections::HashMap<&str, Vec<&Value>> =
        [("wh", vec![&loc_a, &loc_b])].into_iter().collect();
    let err = check_warehouses(&nodes, &node_by_id, &incoming)
        .expect_err("two location inputs must be refused");
    assert_eq!(validation_code(&err), "multiple-warehouse-inputs");
    assert_eq!(err.wire_id.as_deref(), Some("loc-2"));
    assert_eq!(err.port_id.as_deref(), Some("location-in"));
}

#[test]
fn warehouse_operation_feed_from_restaurant_pos_is_refused() {
    // Only the Retail (store) POS may feed a warehouse operation-in; a
    // Restaurant POS feed reaches this gate and is refused specifically.
    let nodes = vec![
        branch_with_profile(),
        typed_node("resto", "workspace", Some("restaurant-pos")),
        typed_node("wh", "warehouse", None),
    ];
    let wires = vec![
        semantic_location_wire("loc-1", "resto"),
        operation_wire("op-1", "resto", "wh"),
    ];
    let err = validate_semantic_json(&nodes, &wires)
        .expect_err("a warehouse operation feed must come from Retail POS");
    assert_eq!(validation_code(&err), "invalid-warehouse-operation-source");
    assert_eq!(err.node_id.as_deref(), Some("wh"));
    assert_eq!(err.wire_id.as_deref(), Some("op-1"));
    assert_eq!(err.port_id.as_deref(), Some("operation-in"));
    assert!(err.message.contains("Retail POS"), "got: {}", err.message);

    // A feed from a node outside the graph is refused earlier, by the
    // endpoint gate (unknown-wire-endpoint outranks the source codes).
    let nodes = vec![branch_with_profile(), typed_node("wh", "warehouse", None)];
    let wires = vec![operation_wire("op-1", "ghost", "wh")];
    let err = validate_semantic_json(&nodes, &wires)
        .expect_err("a warehouse fed from nowhere must not validate");
    assert_eq!(validation_code(&err), "unknown-wire-endpoint");
}

#[test]
fn validation_error_display_carries_the_message_verbatim() {
    // Callers above this tier map the error field-for-field and surface
    // `Display` as the fallback message; pin its exact shape.
    let nodes = vec![semantic_node("ws-1", "workspace", Some("default"))];
    let err = validate_semantic_json(&nodes, &[]).expect_err("must fail without a branch");
    assert_eq!(
        err.to_string(),
        "topology validation error: semantic topology requires a Branch Location node"
    );
    assert_eq!(err.clone(), err);
}

#[test]
fn semantic_wire_to_or_from_a_ghost_node_is_refused() {
    // Parity with the frontend contract (topologyContract.ts): a
    // non-location wire referencing a node outside the graph must not
    // round-trip to Apply. The semantic-connection gate skips wires whose
    // endpoints do not resolve, so without an endpoint gate a ghost-target
    // wire validated silently whenever the rest of the graph was sound.
    let nodes = vec![
        branch_with_profile(),
        typed_node("ws-1", "workspace", Some("store-pos")),
    ];
    for (wire_id, from, to, ghost) in [
        ("op-ghost-target", "ws-1", "ghost", "ghost"),
        ("op-ghost-source", "ghost", "ws-1", "ghost"),
    ] {
        let wires = vec![
            semantic_location_wire("loc-1", "ws-1"),
            operation_wire(wire_id, from, to),
        ];
        let err = validate_semantic_json(&nodes, &wires)
            .expect_err("a wire referencing a missing node must not validate");
        assert_eq!(validation_code(&err), "unknown-wire-endpoint", "{wire_id}");
        assert_eq!(err.wire_id.as_deref(), Some(wire_id));
        assert_eq!(err.node_id.as_deref(), Some(ghost));
    }
}

#[test]
fn present_node_wire_and_endpoint_identities_must_classify() {
    // A present identity is an exact-match key, never a spelling to
    // repair: padding, blanks, controls and non-strings refuse as
    // `invalid-identity` before duplicate/endpoint/semantic gates can
    // treat the value as a distinct (or ghost) row.
    for bad_id in [" ws-1", "ws-1 ", "ws 1", "", "   ", "ws\u{7}1"] {
        let nodes = vec![
            branch_with_profile(),
            semantic_node(bad_id, "workspace", None),
        ];
        let wires = vec![semantic_location_wire("loc-1", bad_id)];
        let err = validate_semantic_json(&nodes, &wires)
            .expect_err("a present node id must classify verbatim");
        assert_eq!(validation_code(&err), "invalid-identity", "{bad_id:?}");
        assert_eq!(err.node_id.as_deref(), Some(bad_id), "{bad_id:?}");
        assert_eq!(err.wire_id, None, "{bad_id:?}");
    }

    let mut numeric = semantic_node("ws-1", "workspace", None);
    numeric["id"] = json!(7);
    let nodes = vec![branch_with_profile(), numeric];
    let err = validate_semantic_json(&nodes, &[])
        .expect_err("a present non-string node id is malformed, not missing");
    assert_eq!(validation_code(&err), "invalid-identity");
    assert_eq!(err.node_id, None);

    for bad_wire_id in [" loc-1", "", "loc\u{7}1"] {
        let nodes = vec![
            branch_with_profile(),
            semantic_node("ws-1", "workspace", None),
        ];
        let wires = vec![semantic_location_wire(bad_wire_id, "ws-1")];
        let err = validate_semantic_json(&nodes, &wires)
            .expect_err("a present wire id must classify verbatim");
        assert_eq!(validation_code(&err), "invalid-identity", "{bad_wire_id:?}");
        assert_eq!(err.wire_id.as_deref(), Some(bad_wire_id), "{bad_wire_id:?}");
        assert_eq!(err.node_id, None, "{bad_wire_id:?}");
    }

    for (from, to, bad_endpoint) in [
        (" branch", "ws-1", " branch"),
        ("branch", "ws-1 ", "ws-1 "),
        ("branch", "", ""),
        ("branch", "ws\u{7}1", "ws\u{7}1"),
    ] {
        let nodes = vec![
            branch_with_profile(),
            semantic_node("ws-1", "workspace", None),
        ];
        let mut wire = semantic_location_wire("loc-1", to);
        wire["from_node_id"] = json!(from);
        let err = validate_semantic_json(&nodes, &[wire])
            .expect_err("a present wire endpoint must classify verbatim");
        assert_eq!(
            validation_code(&err),
            "invalid-identity",
            "{bad_endpoint:?}"
        );
        assert_eq!(
            err.node_id.as_deref(),
            Some(bad_endpoint),
            "{bad_endpoint:?}"
        );
        assert_eq!(err.wire_id.as_deref(), Some("loc-1"), "{bad_endpoint:?}");
    }

    // Missing legacy ids keep their current readable behaviour: no
    // semantic fields, no identity material to classify.
    let nodes = vec![
        json!({ "type": "branch-location", "name": "Branch" }),
        json!({ "type": "workspace", "name": "Till" }),
    ];
    let wires = vec![json!({ "direction": "one-way" })];
    validate_semantic_json(&nodes, &wires).expect("missing legacy ids stay readable");
}

#[test]
fn branch_profile_identities_must_classify_not_merely_be_non_empty() {
    // Both spellings of the branch identity are exact-match keys.
    // Whichever field carries it — and a second field carrying a
    // different spelling beside a valid one — must classify; a padded
    // profile must not own wires beside the real branch row.
    for bad_profile in [" default", "default ", "   ", "def\u{7}ault"] {
        let nodes = vec![
            semantic_node("branch", "branch-location", Some(bad_profile)),
            semantic_node("ws-1", "workspace", None),
        ];
        let wires = vec![semantic_location_wire("loc-1", "ws-1")];
        let err = validate_semantic_json(&nodes, &wires)
            .expect_err("a padded branch store_profile_id must refuse");
        assert_eq!(validation_code(&err), "invalid-identity", "{bad_profile:?}");
        assert_eq!(err.node_id.as_deref(), Some("branch"), "{bad_profile:?}");

        let mut branch = typed_node("branch", "branch-location", None);
        branch["metadata"] = json!({ "storeProfileId": bad_profile });
        let nodes = vec![branch, semantic_node("ws-1", "workspace", None)];
        let err = validate_semantic_json(&nodes, &wires)
            .expect_err("a padded metadata storeProfileId must refuse");
        assert_eq!(validation_code(&err), "invalid-identity", "{bad_profile:?}");
        assert_eq!(err.node_id.as_deref(), Some("branch"), "{bad_profile:?}");
    }

    // A valid field does not launder a malformed twin: the graph
    // carries two spellings of the branch identity and neither may
    // silently win.
    for (top_level, metadata) in [("default", " default"), (" default", "default")] {
        let mut branch = semantic_node("branch", "branch-location", Some(top_level));
        branch["metadata"] = json!({ "storeProfileId": metadata });
        let nodes = vec![branch, semantic_node("ws-1", "workspace", None)];
        let wires = vec![semantic_location_wire("loc-1", "ws-1")];
        let err = validate_semantic_json(&nodes, &wires)
            .expect_err("a malformed twin branch profile must refuse");
        assert_eq!(validation_code(&err), "invalid-identity");
        assert_eq!(err.node_id.as_deref(), Some("branch"));
    }

    // Present but non-string is malformed identity material, not an
    // absent profile the other spelling can replace.
    let mut branch = branch_with_profile();
    branch["metadata"] = json!({ "storeProfileId": 7 });
    let nodes = vec![branch, semantic_node("ws-1", "workspace", None)];
    let wires = vec![semantic_location_wire("loc-1", "ws-1")];
    let err = validate_semantic_json(&nodes, &wires)
        .expect_err("a non-string branch profile must refuse");
    assert_eq!(validation_code(&err), "invalid-identity");
    assert_eq!(err.node_id.as_deref(), Some("branch"));
}
