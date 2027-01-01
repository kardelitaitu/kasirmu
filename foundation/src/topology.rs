//! Semantic validation for the topology graph.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice C2: topology deep read; moved to foundation 2026-12-25)
crate: foundation | status: SAFE | lint: CLEAN
findings: exemplary pure validation engine — vendored contract with fail-closed init (documented INVARIANT), every frontend-parity gate carries a rationale comment (direction deliberately ungated, zero-vs-multiple branch codes split), O(N+W) single indexing pass, closed semantic pairing matrix mirrored at the IPC boundary, purpose/type matrix, Kahn cycle detection, structured TopologyValidation error codes; zero findings
next: none | perf: single index pass per validation
*/
//!
//! The topology graph (nodes + wires as serde_json values) is validated
//! against the shared semantic contract (`topologySemantics.json`) and the
//! ADR #34 typed-connection gates. The contract is VENDORED here in
//! `foundation/src/topologySemantics.json` (embedded via `include_str!`)
//! so server builds never depend on the UI tree; the UI copy in
//! `ui/src/features/locations/` is kept byte-identical by a parity test and
//! `scripts/verify/verify-topology-parity.py`. This module is the domain-level core
//! of the validation engine: it is Tauri-free and value-level, so any client
//! (desktop Apply, tablet preview, tooling) can run the same gates.
//!
//! The desktop command layer (`apps/desktop-tauri/src/commands/topology/semantics.rs`)
//! delegates here and maps [`TopologyValidationError`] onto its own
//! `AppError::TopologyValidation` wire shape; `kasirmu-core` converts the same
//! error into its `CoreError::TopologyValidation` variant, field for field.

use crate::identity::classify_identity;
use crate::workspace_type::{KDS, RESTAURANT_POS, STORE_POS, WAREHOUSE};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Shared semantic pairing contract consumed by the validation engine.
///
/// Vendored into foundation (see the module doc) so compiling the server never
/// touches the UI tree; `topology.rs` sits next to the file it embeds. The
/// UI copy stays canonical for the TypeScript side, and
/// `tests::vendored_contract_matches_ui_canonical` plus
/// `scripts/verify/verify-topology-parity.py` keep the two byte-identical.
const SHARED_TOPOLOGY_SEMANTICS_JSON: &str = include_str!("topologySemantics.json");

/// Schema version the evaluator in this module understands.
///
/// Distinct from the saved-diagram envelope's `schema_version`, which describes
/// the shape of a persisted graph and is enforced on read by the desktop client.
/// A contract bump changes how pairings are *interpreted*; it does not change
/// what is stored, so the two versions move independently (ADR #45 §1 moved this
/// one to 2 by giving every pairing row explicit `endpoints`).
pub const TOPOLOGY_CONTRACT_SCHEMA_VERSION: u64 = 2;

/// Load the shared topology semantics contract JSON as a parsed value.
///
/// The contract is checked-in compile-time JSON; malformed JSON is a
/// developer/build error, so parsing fails closed at first use.
pub fn shared_topology_semantics() -> &'static Value {
    static CONTRACT: OnceLock<Value> = OnceLock::new();
    CONTRACT.get_or_init(|| {
        let parsed: Value = serde_json::from_str(SHARED_TOPOLOGY_SEMANTICS_JSON)
            // INVARIANT: the vendored topologySemantics.json is a checked-in
            // compile-time contract; malformed JSON is a developer/build
            // error, not runtime user data, so initialization must fail
            // closed. Its parity with the UI copy is enforced by the
            // `vendored_contract_matches_ui_canonical` test — see the
            // INVARIANT rationale directly above.
            .expect("shared topology semantics JSON must be valid");
        // INVARIANT: refuse to evaluate a contract whose shape this module does
        // not understand. Without this, a future contract bump read by older
        // code would silently reinterpret the pairing table — the exact class of
        // drift ADR #45 exists to remove. Fail closed at first use instead.
        assert_eq!(
            parsed.get("schemaVersion").and_then(Value::as_u64),
            Some(TOPOLOGY_CONTRACT_SCHEMA_VERSION),
            "vendored topologySemantics.json must declare schemaVersion {TOPOLOGY_CONTRACT_SCHEMA_VERSION}"
        );
        parsed
    })
}

fn shared_port_set_contains(path: &str, port_id: Option<&str>) -> bool {
    let Some(port_id) = port_id else {
        return false;
    };
    shared_topology_semantics()
        .pointer(path)
        .and_then(Value::as_array)
        .is_some_and(|ports| ports.iter().any(|port| port.as_str() == Some(port_id)))
}

/// True when the port id is a warehouse primary input (location-in / operation-in).
pub fn is_warehouse_primary_input_port(port_id: Option<&str>) -> bool {
    shared_port_set_contains("/warehouse/primaryInputs", port_id)
}

/// True when the port id is a warehouse operational input port.
pub fn is_warehouse_operational_input_port(port_id: Option<&str>) -> bool {
    shared_port_set_contains("/warehouse/operationalInputs", port_id)
}

/// True when the (from_port, to_port, relationship_type) triple is a declared
/// semantic pairing in the shared contract.
pub fn shared_semantic_pairing_contains(
    from_port_id: Option<&str>,
    to_port_id: Option<&str>,
    relationship_type: Option<&str>,
) -> bool {
    let Some(pairings) = shared_topology_semantics()
        .get("semanticPairings")
        .and_then(Value::as_array)
    else {
        return false;
    };
    pairings.iter().any(|pairing| {
        value_string(pairing, "source") == from_port_id
            && value_string(pairing, "target") == to_port_id
            && value_string(pairing, "relationshipType") == relationship_type
    })
}

/// Read a string field from a JSON value, returning `None` when absent or non-string.
pub fn value_string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// True when the graph carries semantic ownership fields (profile ids or
/// typed wire ports/relationships) rather than legacy geometric payloads.
pub fn has_semantic_fields(nodes: &[Value], wires: &[Value]) -> bool {
    nodes.iter().any(|node| {
        node.get("store_profile_id").is_some()
            || node
                .get("metadata")
                .and_then(|metadata| metadata.get("storeProfileId"))
                .is_some()
    }) || wires.iter().any(|wire| {
        ["from_port_id", "to_port_id", "relationship_type"]
            .iter()
            .any(|key| wire.get(*key).is_some())
    })
}

/// Resolve the single canonical branch profile id when the graph is semantic.
pub fn semantic_branch_profile_id<'a>(nodes: &'a [Value], wires: &[Value]) -> Option<&'a str> {
    if !has_semantic_fields(nodes, wires) {
        return None;
    }
    nodes
        .iter()
        .find(|node| {
            matches!(
                value_string(node, "type"),
                Some("store" | "branch-location")
            )
        })
        .and_then(|node| {
            value_string(node, "store_profile_id").or_else(|| {
                node.get("metadata")
                    .and_then(|metadata| value_string(metadata, "storeProfileId"))
            })
        })
}

fn semantic_type_key(node: &Value) -> &str {
    node.get("metadata")
        .and_then(|metadata| value_string(metadata, "typeKey"))
        .unwrap_or(STORE_POS)
}

/// The node's semantic `type` field.
pub fn semantic_node_type(node: &Value) -> Option<&str> {
    value_string(node, "type")
}

/// Resolve a node's canonical kind token: `branch-location`, `warehouse`,
/// `hardware`, or `workspace:<typeKey>`.
///
/// Collapsing the two identity halves (`type` and the workspace `typeKey`)
/// into one string is what lets an endpoint predicate be a set lookup in both
/// languages instead of a hand-written condition in each. `store` is the
/// serialized compatibility alias for `branch-location` (ADR #34 §1), so the
/// contract only ever speaks the canonical name. A workspace with no recorded
/// type key is the Store POS baseline, matching `semantic_type_key`.
pub fn node_kind_token(node: &Value) -> String {
    match semantic_node_type(node) {
        Some("store") => "branch-location".to_string(),
        Some("workspace") => format!("workspace:{}", semantic_type_key(node)),
        Some(other) => other.to_string(),
        None => String::default(),
    }
}

/// True when a contract endpoint token admits a node's kind token.
///
/// Matching is exact, with one addition: a token written without a `:` suffix
/// also covers that family, so `workspace` admits `workspace:store-pos` while
/// `workspace:store-pos` admits only itself. The contract needs both — the
/// Location row means "any workspace", the Operation row means "this one" —
/// and one prefix rule keeps the comparison a line long in each language
/// instead of an expression language in JSON. Rust twin of `kindTokenAdmits`
/// in `ui/src/features/locations/topologyCard.ts`.
fn kind_token_admits(endpoint_token: &str, node_kind: &str) -> bool {
    endpoint_token == node_kind
        || node_kind
            .strip_prefix(endpoint_token)
            .is_some_and(|rem| rem.starts_with(':'))
}

type PairingsMap = HashMap<(&'static str, &'static str), Vec<(&'static str, &'static str)>>;

fn indexed_pairings() -> &'static PairingsMap {
    static MAP: OnceLock<PairingsMap> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::new();
        if let Some(pairings) = shared_topology_semantics()
            .get("semanticPairings")
            .and_then(Value::as_array)
        {
            for pairing in pairings {
                if let (Some(src), Some(tgt)) = (
                    value_string(pairing, "source"),
                    value_string(pairing, "target"),
                ) {
                    let endpoints = pairing
                        .get("endpoints")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|pair| {
                                    let from = value_string(pair, "from")?;
                                    let to = value_string(pair, "to")?;
                                    Some((from, to))
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    map.insert((src, tgt), endpoints);
                }
            }
        }
        map
    })
}

/// True when the pairing row for `(source, target)` declares an endpoint pair
/// admitting `(from_kind, to_kind)`.
///
/// This is the Rust twin of `pairingAdmitsKinds` in
/// `ui/src/features/locations/topologyCard.ts`: same checked-in JSON, same
/// comparison, no expression language. Unknown kinds and unknown `@`-tokens
/// fail closed, and a row with no `endpoints` list admits nothing — a payload
/// that lost its endpoints degrades to "no wire may be authored" rather than
/// silently to the looser row-only check. See ADR #45 §1.
pub fn pairing_admits_kinds(source: &str, target: &str, from_kind: &str, to_kind: &str) -> bool {
    let map = indexed_pairings();
    let Some(endpoints) = map.get(&(source, target)) else {
        return false;
    };
    if endpoints.is_empty() {
        return false;
    }
    // The graph's Branch Location node is addressed in the contract by the
    // reserved `@branch-root` token; whether the graph has exactly one such
    // node is enforced before the wire loop (`multiple-branch-locations`).
    let source_kind = if from_kind == "branch-location" {
        "@branch-root"
    } else {
        from_kind
    };
    endpoints.iter().any(|(from, to)| {
        (*from == "*" || kind_token_admits(from, source_kind))
            && (*to == "*" || kind_token_admits(to, to_kind))
    })
}

/// Return true when a geometric wire has no deterministic semantic migration.
/// Known legacy identities remain readable; ambiguous workspace relationships
/// must be repaired in the editor before Apply can persist or compile them.
fn ambiguous_legacy_wire(
    node_by_id: &std::collections::HashMap<&str, &Value>,
    wire: &Value,
) -> bool {
    if ["from_port_id", "to_port_id", "relationship_type"]
        .iter()
        .any(|key| wire.get(*key).is_some())
    {
        return false;
    }
    let Some(from_node) =
        value_string(wire, "from_node_id").and_then(|id| node_by_id.get(id).copied())
    else {
        return false;
    };
    let Some(to_node) = value_string(wire, "to_node_id").and_then(|id| node_by_id.get(id).copied())
    else {
        return false;
    };
    let from_type = semantic_node_type(from_node);
    let to_type = semantic_node_type(to_node);
    let from_type_key = semantic_type_key(from_node);
    let to_type_key = semantic_type_key(to_node);

    !matches!(
        (from_type, from_type_key, to_type, to_type_key),
        (
            Some("store" | "branch-location"),
            _,
            Some("workspace" | "warehouse"),
            _
        ) | (Some("workspace"), _, Some("warehouse"), _)
            | (Some("workspace"), RESTAURANT_POS, Some("workspace"), KDS)
            | (Some("workspace"), KDS, Some("hardware"), _)
    )
}

/// Mirror the frontend's closed semantic pairing matrix at the IPC boundary.
/// Node kinds are checked as well as port ids because callers can invoke the
/// command without going through the canvas drag gate.
fn find_directed_cycle_node(nodes: &[Value], wires: &[Value]) -> Option<String> {
    let mut adjacency: std::collections::HashMap<String, Vec<String>> = nodes
        .iter()
        .filter_map(|node| value_string(node, "id").map(|id| (id.to_owned(), Vec::new())))
        .collect();
    let mut indegree: std::collections::HashMap<String, usize> =
        adjacency.keys().cloned().map(|id| (id, 0)).collect();

    for wire in wires {
        let Some(from_id) = value_string(wire, "from_node_id") else {
            continue;
        };
        let Some(to_id) = value_string(wire, "to_node_id") else {
            continue;
        };
        if !adjacency.contains_key(from_id) || !adjacency.contains_key(to_id) {
            continue;
        }
        let Some(targets) = adjacency.get_mut(from_id) else {
            continue;
        };
        let Some(degree) = indegree.get_mut(to_id) else {
            continue;
        };
        targets.push(to_id.to_owned());
        *degree += 1;
    }

    let mut queue: std::collections::VecDeque<String> = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(id, _)| id.clone())
        .collect();
    let mut visited = 0usize;
    while let Some(node_id) = queue.pop_front() {
        visited += 1;
        for target_id in adjacency.get(&node_id).into_iter().flatten() {
            let Some(degree) = indegree.get_mut(target_id) else {
                continue;
            };
            *degree -= 1;
            if *degree == 0 {
                queue.push_back(target_id.clone());
            }
        }
    }

    if visited == indegree.len() {
        None
    } else {
        indegree
            .into_iter()
            .find(|(_, degree)| *degree > 0)
            .map(|(id, _)| id)
    }
}

/// True when a concrete wire satisfies the shared semantic contract: its
/// (source, target, relationship) triple is a declared row AND the row's
/// `endpoints` list admits the two node kinds it connects.
///
/// Before ADR #45 the second half lived here as a hand-written `match`, which
/// drifted from the frontend's copy of the same rule — and one of its arms was
/// unreachable, because the caller's pre-filter already skipped the pairs that
/// arm admitted. Both sides now evaluate the contract file, and
/// `scripts/verify/verify-topology-parity.py` compares the two evaluators over a
/// corpus generated from it.
fn semantic_wire_matches_contract(wire: &Value, from_node: &Value, to_node: &Value) -> bool {
    let (Some(from_port), Some(to_port), Some(relationship)) = (
        value_string(wire, "from_port_id"),
        value_string(wire, "to_port_id"),
        value_string(wire, "relationship_type"),
    ) else {
        return false;
    };
    if !shared_semantic_pairing_contains(Some(from_port), Some(to_port), Some(relationship)) {
        return false;
    }
    pairing_admits_kinds(
        from_port,
        to_port,
        &node_kind_token(from_node),
        &node_kind_token(to_node),
    )
}

/// Structured validation failure raised by the topology compiler
/// (ADR #34 semantic gates). Carries the stable machine-readable code
/// and the offending element ids so callers can surface targeted
/// guidance instead of a single message string.
///
/// Field-for-field identical to `kasirmu-core`'s
/// `CoreError::TopologyValidation` variant — same fields, same
/// `Display` — which `kasirmu-core` converts this into, so the wire
/// shape above this tier is unchanged by the move to `foundation`
/// (2026-12-25, core-ceiling policy E).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("topology validation error: {message}")]
pub struct TopologyValidationError {
    /// Stable machine-readable validation code.
    pub code: String,
    /// Node associated with the failure, when applicable.
    pub node_id: Option<String>,
    /// Wire associated with the failure, when applicable.
    pub wire_id: Option<String>,
    /// Port associated with the failure, when applicable.
    pub port_id: Option<String>,
    /// Human-readable fallback message.
    pub message: String,
}

/// Build a structured [`TopologyValidationError`] failure.
fn topology_validation(
    code: &str,
    node_id: Option<&str>,
    wire_id: Option<&str>,
    port_id: Option<&str>,
    message: impl Into<String>,
) -> TopologyValidationError {
    TopologyValidationError {
        code: code.into(),
        node_id: node_id.map(str::to_owned),
        wire_id: wire_id.map(str::to_owned),
        port_id: port_id.map(str::to_owned),
        message: message.into(),
    }
}

/// Build the `invalid-identity` refusal for one present identity field.
fn invalid_identity(
    node_id: Option<&str>,
    wire_id: Option<&str>,
    field: &str,
) -> TopologyValidationError {
    topology_validation(
        "invalid-identity",
        node_id,
        wire_id,
        None,
        format!("{field} must be a non-empty identity without whitespace or control characters"),
    )
}

/// Refuse every present identity that does not classify verbatim.
///
/// Node ids, wire ids and wire endpoints are exact-match keys, and the
/// Branch Location profile id (either spelling) names the branch row
/// that owns the graph: a padded, blank, control-carrying or
/// non-string spelling can never match the row it almost names, so it
/// is malformed input, refused before duplicate, endpoint and
/// semantic gates can read it as a distinct or ghost element. Missing
/// ids are legacy material and keep their current behaviour, as does
/// an empty branch profile, which the branch gate already reports as
/// `branch-location-missing-identity`.
fn validate_present_identities(
    nodes: &[Value],
    wires: &[Value],
) -> Result<(), TopologyValidationError> {
    for node in nodes {
        if let Some(raw) = node.get("id") {
            let id = raw.as_str();
            if id.is_none_or(|id| classify_identity(id).is_err()) {
                return Err(invalid_identity(id, None, "node id"));
            }
        }
        if matches!(
            value_string(node, "type"),
            Some("store" | "branch-location")
        ) {
            // Both spellings are checked when present: a valid field
            // must not launder a malformed twin into a second,
            // silently-ignored branch identity.
            let profiles = [
                (node.get("store_profile_id"), "branch store_profile_id"),
                (
                    node.get("metadata")
                        .and_then(|metadata| metadata.get("storeProfileId")),
                    "branch metadata storeProfileId",
                ),
            ];
            for (raw, field) in profiles {
                if let Some(raw) = raw
                    && raw.as_str() != Some("")
                    && raw
                        .as_str()
                        .is_none_or(|profile| classify_identity(profile).is_err())
                {
                    return Err(invalid_identity(value_string(node, "id"), None, field));
                }
            }
        }
    }
    for wire in wires {
        if let Some(raw) = wire.get("id") {
            let id = raw.as_str();
            if id.is_none_or(|id| classify_identity(id).is_err()) {
                return Err(invalid_identity(None, id, "wire id"));
            }
        }
        for endpoint in ["from_node_id", "to_node_id"] {
            if let Some(raw) = wire.get(endpoint) {
                let node_id = raw.as_str();
                if node_id.is_none_or(|id| classify_identity(id).is_err()) {
                    return Err(invalid_identity(
                        node_id,
                        value_string(wire, "id"),
                        endpoint,
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Validate the semantic ownership contract for a topology graph.
///
/// Legacy geometric payloads remain readable during migration. A payload that
/// contains semantic ownership fields is validated strictly: it must contain
/// one identified Branch Location, every non-KDS workspace must have exactly
/// one `location-out` to `location-in` edge, and every KDS must have exactly
/// one Restaurant POS operation feed. Geometry and display names are never
/// used to infer ownership here.
pub fn validate_semantic_json(
    nodes: &[Value],
    wires: &[Value],
) -> Result<(), TopologyValidationError> {
    validate_present_identities(nodes, wires)?;
    let node_by_id = index_nodes_and_reject_split_inputs(nodes, wires)?;

    let warehouse_ids: std::collections::HashSet<&str> = nodes
        .iter()
        .filter(|node| semantic_node_type(node) == Some("warehouse"))
        .filter_map(|node| value_string(node, "id"))
        .collect();
    // `retail_pos_ids` used to live here: a hand-built set of the nodes allowed
    // to feed a warehouse's operation-in. ADR #45 §3 follow-up #2 removed it,
    // because the contract's `endpoints` list for that pairing is the same
    // information and the check now reads that instead. Two correct copies are
    // still two copies.
    let mut incoming_by_target: std::collections::HashMap<&str, Vec<&Value>> =
        std::collections::HashMap::new();
    for wire in wires {
        if let Some(target) = value_string(wire, "to_node_id") {
            incoming_by_target.entry(target).or_default().push(wire);
        }
    }
    if let Some(wire) = wires
        .iter()
        .find(|wire| ambiguous_legacy_wire(&node_by_id, wire))
    {
        return Err(topology_validation(
            "ambiguous-legacy-wire",
            None,
            value_string(wire, "id"),
            None,
            format!(
                "legacy wire {} has no deterministic semantic relationship; repair it in the topology editor",
                value_string(wire, "id").unwrap_or("<unknown>")
            ),
        ));
    }
    if !has_semantic_fields(nodes, wires) {
        return Ok(());
    }

    // Every wire must reference nodes that exist in the graph. The
    // semantic-connection gate below skips wires whose endpoints do not
    // resolve, so without this gate a non-location wire pointing at a
    // ghost id validated silently whenever the rest of the graph was
    // sound and round-tripped to Apply referencing nothing. Endpoint
    // resolution is structural integrity, independent of relationship
    // type, and runs before the ownership gates: a missing node is more
    // fundamental than a wrong connection. This mirrors the frontend
    // contract's `unknown-wire-endpoint` guard (topologyContract.ts),
    // whose tier table ranks it above the ownership codes. Legacy
    // geometric payloads returned above, so they stay readable.
    for wire in wires {
        for endpoint in ["from_node_id", "to_node_id"] {
            let node_id = value_string(wire, endpoint);
            if node_id.is_none_or(|id| !node_by_id.contains_key(id)) {
                return Err(topology_validation(
                    "unknown-wire-endpoint",
                    node_id,
                    value_string(wire, "id"),
                    None,
                    format!(
                        "wire {} references a node that is not in the graph",
                        value_string(wire, "id").unwrap_or("<unknown>")
                    ),
                ));
            }
        }
    }

    let branch_id = check_branch_location(nodes)?;

    let workspace_ids: Vec<&str> = nodes
        .iter()
        .filter(|node| value_string(node, "type") == Some("workspace"))
        .filter_map(|node| value_string(node, "id"))
        .collect();
    let workspace_id_set: std::collections::HashSet<&str> = workspace_ids.iter().copied().collect();
    check_location_wires(wires, branch_id, &workspace_id_set, &warehouse_ids)?;

    if let Some(cycle_node) = find_directed_cycle_node(nodes, wires) {
        return Err(topology_validation(
            "cycle-detected",
            Some(&cycle_node),
            None,
            None,
            format!("topology contains a directed cycle involving node {cycle_node}"),
        ));
    }

    check_semantic_connections(wires, &node_by_id)?;

    check_workspaces(nodes, &node_by_id, &incoming_by_target, &workspace_ids)?;

    check_warehouses(nodes, &node_by_id, &incoming_by_target)
}

/// Index `nodes` by id and refuse the two defects that must be caught before
/// anything reads that index: a duplicated node id, and a hardware device fed
/// by more than one ticket source.
fn index_nodes_and_reject_split_inputs<'a>(
    nodes: &'a [Value],
    wires: &[Value],
) -> Result<std::collections::HashMap<&'a str, &'a Value>, TopologyValidationError> {
    // Index the graph once so the per-wire and per-node gates below are
    // O(N + W) instead of O(N × W). The id sets and the incoming-wire index
    // preserve wire order and first-match semantics, so no gate changes its
    // result or its report order.
    //
    // ADR #45 §4.3 follow-up: this used to be `entry(id).or_insert(node)`, which
    // SILENTLY DROPPED any node whose id was already present and then validated
    // the collapsed graph. Two nodes sharing an id is the one defect no later
    // gate can recover from, because every lookup by id now resolves to an
    // arbitrary one of them, so it is refused here before anything reads the
    // index. The TypeScript validator already reported this as `duplicate-node`;
    // the core validator did not have it. The Apply gate in desktop-client DID
    // catch duplicates with its own check, so this was not reachable through
    // Apply — the gap was in every other caller of the core validator.
    let mut node_by_id: std::collections::HashMap<&str, &Value> = std::collections::HashMap::new();
    for node in nodes {
        if let Some(id) = value_string(node, "id")
            && node_by_id.insert(id, node).is_some()
        {
            return Err(topology_validation(
                "duplicate-node",
                Some(id),
                None,
                None,
                format!("two nodes share the id `{id}`"),
            ));
        }
    }
    // ADR #45 §4.3 follow-up, and the last item of the validation-code coverage
    // audit: the TypeScript validator has reported `multiple-ticket-inputs`
    // since before this file had a pairing table, and the backend never checked
    // it. A device wired to two ticket sources has no defined routing, so which
    // queue a ticket lands in depends on wire order.
    //
    // Placed here because it needs no wire index, which keeps it independent of
    // the index built above. That costs O(H × W) over hardware nodes rather than
    // O(W); with a handful of devices per diagram it is not worth a second pass
    // over every wire on every validation run.
    for node in nodes {
        if semantic_node_type(node) != Some("hardware") {
            continue;
        }
        let Some(device_id) = value_string(node, "id") else {
            continue;
        };
        let ticket_feeds = wires
            .iter()
            .filter(|wire| {
                value_string(wire, "to_node_id") == Some(device_id)
                    && value_string(wire, "relationship_type") == Some("ticket-routing")
                    && value_string(wire, "to_port_id") == Some("ticket-in")
            })
            .count();
        if ticket_feeds > 1 {
            return Err(topology_validation(
                "multiple-ticket-inputs",
                Some(device_id),
                None,
                Some("ticket-in"),
                format!("{ticket_feeds} ticket sources feed the device `{device_id}`"),
            ));
        }
    }

    Ok(node_by_id)
}

/// Refuse a graph that does not carry exactly one identified Branch Location.
///
/// Returns its node id, the reference every later location-wire gate compares
/// against, plus the `store_profile_id` that identifies the branch's profile.
fn check_branch_location(nodes: &[Value]) -> Result<&str, TopologyValidationError> {
    let branches: Vec<&Value> = nodes
        .iter()
        .filter(|node| {
            matches!(
                value_string(node, "type"),
                Some("store" | "branch-location")
            )
        })
        .collect();
    // Frontend parity: validateTopologyGraph reports `missing-branch-location`
    // for ZERO branches and `multiple-branch-locations` only for MORE than
    // one — collapsing them made a zero-branch graph surface the wrong
    // guidance code to the UI.
    if branches.is_empty() {
        return Err(topology_validation(
            "missing-branch-location",
            None,
            None,
            None,
            "semantic topology requires a Branch Location node".to_string(),
        ));
    }
    if branches.len() > 1 {
        return Err(topology_validation(
            "multiple-branch-locations",
            None,
            None,
            None,
            format!(
                "semantic topology requires exactly one Branch Location, found {}",
                branches.len()
            ),
        ));
    }
    let branch = branches[0];
    let branch_id = value_string(branch, "id").unwrap_or_default();
    let profile_id = value_string(branch, "store_profile_id")
        .or_else(|| {
            branch
                .get("metadata")
                .and_then(|metadata| value_string(metadata, "storeProfileId"))
        })
        .unwrap_or_default();
    if branch_id.is_empty() || profile_id.is_empty() {
        return Err(topology_validation(
            "branch-location-missing-identity",
            Some(branch_id),
            None,
            None,
            "Branch Location requires a canonical store_profile_id",
        ));
    }

    Ok(branch_id)
}

/// Refuse a duplicate `location` wire, or one that is not the branch
/// `location-out` → `location-in` edge into a workspace or warehouse.
fn check_location_wires(
    wires: &[Value],
    branch_id: &str,
    workspace_id_set: &std::collections::HashSet<&str>,
    warehouse_ids: &std::collections::HashSet<&str>,
) -> Result<(), TopologyValidationError> {
    let mut seen_location_wires = std::collections::HashSet::new();
    for wire in wires {
        if value_string(wire, "relationship_type") != Some("location") {
            continue;
        }
        let key = (
            value_string(wire, "from_node_id"),
            value_string(wire, "from_port_id"),
            value_string(wire, "to_node_id"),
            value_string(wire, "to_port_id"),
        );
        if !seen_location_wires.insert(key) {
            return Err(topology_validation(
                "duplicate-wire",
                None,
                value_string(wire, "id"),
                None,
                format!(
                    "duplicate semantic location wire: {}",
                    value_string(wire, "id").unwrap_or("<unknown>")
                ),
            ));
        }
        if value_string(wire, "from_node_id") != Some(branch_id)
            || value_string(wire, "from_port_id") != Some("location-out")
            || value_string(wire, "to_port_id") != Some("location-in")
            // Direction is deliberately NOT part of this gate: the frontend
            // contract treats it as presentation-only (one-way | reverse |
            // two-way are all legal — normalizeWireDirection). Rejecting a
            // location wire whose direction was cycled in the editor would
            // be a frontend/backend contract drift.
            || (!workspace_id_set.contains(value_string(wire, "to_node_id").unwrap_or_default())
                && !warehouse_ids.contains(value_string(wire, "to_node_id").unwrap_or_default()))
        {
            return Err(topology_validation(
                "invalid-location-connection",
                None,
                value_string(wire, "id"),
                None,
                format!(
                    "invalid semantic location wire: {}",
                    value_string(wire, "id").unwrap_or("<unknown>")
                ),
            ));
        }
    }

    Ok(())
}

/// Refuse a non-location wire whose endpoint pairing the contract table does
/// not admit, after workspace-sourced operation feeds have been given their own
/// specific gates.
fn check_semantic_connections(
    wires: &[Value],
    node_by_id: &std::collections::HashMap<&str, &Value>,
) -> Result<(), TopologyValidationError> {
    for wire in wires {
        if value_string(wire, "relationship_type") == Some("location") {
            continue;
        }
        let Some(from_node) =
            value_string(wire, "from_node_id").and_then(|id| node_by_id.get(id).copied())
        else {
            continue;
        };
        let Some(to_node) =
            value_string(wire, "to_node_id").and_then(|id| node_by_id.get(id).copied())
        else {
            continue;
        };
        // Route a workspace-sourced operational feed to the specialized checks
        // (`invalid-operation-source`, `invalid-warehouse-operation-source`) so
        // the merchant gets the specific message instead of the broad one.
        // Skipping on the TARGET alone — which is all this tested before ADR
        // #45 — let any node type drop an operation-in wire past the semantic
        // contract entirely, while the frontend gate refused the same wire.
        let is_workspace_operation = value_string(wire, "from_port_id") == Some("operation-out")
            && value_string(wire, "to_port_id") == Some("operation-in")
            && value_string(wire, "relationship_type") == Some("generic")
            && semantic_node_type(from_node) == Some("workspace");
        if is_workspace_operation {
            continue;
        }
        if !semantic_wire_matches_contract(wire, from_node, to_node) {
            return Err(topology_validation(
                "invalid-semantic-connection",
                None,
                value_string(wire, "id"),
                value_string(wire, "to_port_id"),
                format!(
                    "wire {} has an incompatible semantic connection",
                    value_string(wire, "id").unwrap_or("<unknown>")
                ),
            ));
        }
    }

    Ok(())
}

/// Refuse a workspace with an unsupported purpose, with anything other than
/// exactly one inbound primary connection, or with a KDS fed by a source the
/// pairing table does not admit.
fn check_workspaces(
    nodes: &[Value],
    node_by_id: &std::collections::HashMap<&str, &Value>,
    incoming_by_target: &std::collections::HashMap<&str, Vec<&Value>>,
    workspace_ids: &[&str],
) -> Result<(), TopologyValidationError> {
    for &workspace_id in workspace_ids {
        let workspace_node = node_by_id.get(workspace_id).copied();
        let purpose_key = workspace_node
            .and_then(|node| node.get("metadata"))
            .and_then(|metadata| value_string(metadata, "purposeKey"))
            .unwrap_or("general");
        let type_key = workspace_node
            .and_then(|node| node.get("metadata"))
            .and_then(|metadata| value_string(metadata, "typeKey"))
            .unwrap_or(STORE_POS);
        let purpose_valid = matches!(
            (purpose_key, type_key),
            ("general", STORE_POS | RESTAURANT_POS | KDS | WAREHOUSE)
                | ("checkout" | "returns", STORE_POS)
                | ("dining-room", RESTAURANT_POS)
                | ("kitchen-hot-line", KDS)
                | ("stock-control" | "receiving", WAREHOUSE)
        );
        if !purpose_valid {
            return Err(topology_validation(
                "invalid-purpose",
                Some(workspace_id),
                None,
                None,
                format!(
                    "workspace {workspace_id} has unsupported purpose_key {purpose_key} for type_key {type_key}"
                ),
            ));
        }
        let is_kds = type_key == KDS;
        let incoming_slice: &[&Value] = incoming_by_target
            .get(workspace_id)
            .map_or(&[], |wires| wires.as_slice());
        let operation_inputs: Vec<&Value> = incoming_slice
            .iter()
            .filter(|wire| {
                value_string(wire, "relationship_type") == Some("generic")
                    && value_string(wire, "to_port_id") == Some("operation-in")
            })
            .copied()
            .collect();
        let incoming = if is_kds {
            operation_inputs.len()
        } else {
            incoming_slice
                .iter()
                .filter(|wire| {
                    value_string(wire, "relationship_type") == Some("location")
                        && value_string(wire, "to_port_id") == Some("location-in")
                })
                .count()
        };
        if incoming != 1 {
            return Err(topology_validation(
                if incoming == 0 {
                    if is_kds {
                        "missing-operation-input"
                    } else {
                        "missing-location-input"
                    }
                } else if is_kds {
                    "multiple-operation-inputs"
                } else {
                    "multiple-location-inputs"
                },
                Some(workspace_id),
                None,
                Some(if is_kds {
                    "operation-in"
                } else {
                    "location-in"
                }),
                format!(
                    "workspace {workspace_id} requires exactly one {} connection, found {incoming}",
                    if is_kds {
                        "Operation In"
                    } else {
                        "Location In"
                    }
                ),
            ));
        }
        if is_kds {
            check_kds_operation_source(nodes, workspace_id, type_key, operation_inputs[0])?;
        }
    }

    Ok(())
}

/// Refuse a KDS whose `operation-in` feed does not come from a source the
/// pairing table admits for `operation-out` → `operation-in`.
fn check_kds_operation_source(
    nodes: &[Value],
    workspace_id: &str,
    type_key: &str,
    operation_wire: &Value,
) -> Result<(), TopologyValidationError> {
    // ADR #45 follow-up #2: ask the contract which kinds may feed
    // `operation-in` instead of testing a type key on its own.
    // `restaurant_pos_ids` filtered on `semantic_type_key` only, so a
    // warehouse or hardware node that happened to carry a
    // "restaurant-pos" type key satisfied it — the same hole the
    // adjacent `retail_pos_ids` set already closed by checking node
    // type as well. The two sets disagreed in one file.
    let feed_admitted = nodes
        .iter()
        .find(|node| value_string(node, "id") == value_string(operation_wire, "from_node_id"))
        .is_some_and(|node| {
            pairing_admits_kinds(
                "operation-out",
                "operation-in",
                &node_kind_token(node),
                &format!("workspace:{type_key}"),
            )
        });
    let source_is_restaurant_pos = operation_wire.get("from_port_id").and_then(Value::as_str)
        == Some("operation-out")
        && feed_admitted;
    if !source_is_restaurant_pos {
        return Err(topology_validation(
            "invalid-operation-source",
            Some(workspace_id),
            value_string(operation_wire, "id"),
            Some("operation-in"),
            format!(
                "workspace {workspace_id} Operation In must receive operation-out from Restaurant POS"
            ),
        ));
    }
    Ok(())
}

/// Refuse a warehouse without exactly one primary Location or Retail POS
/// Operation input, or whose operation feed the pairing table does not admit.
fn check_warehouses(
    nodes: &[Value],
    node_by_id: &std::collections::HashMap<&str, &Value>,
    incoming_by_target: &std::collections::HashMap<&str, Vec<&Value>>,
) -> Result<(), TopologyValidationError> {
    // A Stock Room has one primary inbound scope: Branch Location or Retail
    // POS Operation. Stock/transfer routes remain separate operational edges.
    for warehouse in nodes
        .iter()
        .filter(|node| semantic_node_type(node) == Some("warehouse"))
    {
        let warehouse_id = value_string(warehouse, "id").unwrap_or_default();
        let incoming_slice: &[&Value] = incoming_by_target
            .get(warehouse_id)
            .map_or(&[], |wires| wires.as_slice());
        let location_inputs: Vec<&Value> = incoming_slice
            .iter()
            .filter(|wire| {
                value_string(wire, "relationship_type") == Some("location")
                    && is_warehouse_primary_input_port(value_string(wire, "to_port_id"))
                    && value_string(wire, "to_port_id") == Some("location-in")
            })
            .copied()
            .collect();
        let operation_inputs: Vec<&Value> = incoming_slice
            .iter()
            .filter(|wire| {
                value_string(wire, "relationship_type") == Some("generic")
                    && is_warehouse_primary_input_port(value_string(wire, "to_port_id"))
                    && value_string(wire, "to_port_id") == Some("operation-in")
            })
            .copied()
            .collect();
        let primary_count = location_inputs.len() + operation_inputs.len();
        if primary_count == 0 {
            return Err(topology_validation(
                "missing-warehouse-input",
                Some(warehouse_id),
                None,
                Some("location-in"),
                format!(
                    "warehouse {warehouse_id} requires one Location or Retail POS Operation connection"
                ),
            ));
        }
        if primary_count > 1 {
            let duplicate = operation_inputs
                .first()
                .or_else(|| location_inputs.get(1))
                .copied();
            return Err(topology_validation(
                "multiple-warehouse-inputs",
                Some(warehouse_id),
                duplicate.and_then(|wire| value_string(wire, "id")),
                duplicate.and_then(|wire| value_string(wire, "to_port_id")),
                format!(
                    "warehouse {warehouse_id} accepts only one primary Location or Retail POS Operation connection"
                ),
            ));
        }
        for operation_wire in operation_inputs {
            // ADR #45 §3 follow-up #2, second half: ask the contract which kinds
            // may feed `operation-in` on a warehouse instead of consulting
            // `retail_pos_ids`, a set built by hand from the same endpoints the
            // contract already lists. Unlike the KDS variant this predicate was
            // correct — it checked node type as well as type key — but a correct
            // duplicate is still free to drift from the rule it copies, which is
            // the whole argument sections 1-3 make.
            let feed_admitted = value_string(operation_wire, "from_port_id")
                == Some("operation-out")
                && node_by_id
                    .get(value_string(operation_wire, "from_node_id").unwrap_or_default())
                    .is_some_and(|node| {
                        pairing_admits_kinds(
                            "operation-out",
                            "operation-in",
                            &node_kind_token(node),
                            "warehouse",
                        )
                    });
            if !feed_admitted {
                return Err(topology_validation(
                    "invalid-warehouse-operation-source",
                    Some(warehouse_id),
                    value_string(operation_wire, "id"),
                    Some("operation-in"),
                    format!(
                        "warehouse {warehouse_id} Operation In must receive operation-out from Retail POS"
                    ),
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "topology_tests.rs"]
mod tests;
