//! Pure topology envelope, settings-key and template-name logic.
//!
//! Moved from kasirmu-bridge (`topology/semantics.rs` and
//! `topology/persistence.rs`, which keep re-exports and error-converting
//! wrappers at the old paths) in the bridge-size extraction: everything
//! here is value-level JSON/string logic with no database, bridge-context
//! or shell types. Refusals keep their three arms distinct in
//! [`TopologyEnvelopeError`] — `Invalid` for a caller-named key or name
//! the policy refuses, `Internal` for a corrupt stored payload or a
//! serialisation fault, and `Validation` for the structured topology
//! validation shape — and the bridge maps each arm onto the same-named
//! `BridgeError` variant, so the wire shape is unchanged.

use serde::Serialize;
use serde_json::Value;

use crate::identity::{classify_identity_allowing_whitespace, trimmed_identity_ref};
use crate::topology::{TopologyValidationError, semantic_branch_profile_id, value_string};
use crate::topology_model::{
    MAX_TEMPLATE_NAME_CHARS, TOPOLOGY_APPLY_REQUEST_PREFIX, TOPOLOGY_RUNTIME_SETTING_KEY,
    TOPOLOGY_SCHEMA_VERSION, TOPOLOGY_SETTING_KEY, TOPOLOGY_TEMPLATE_SEGMENT,
};

/// A topology envelope/key refusal, in the three arms the bridge wire
/// shape distinguishes. Collapsing these into one validation error would
/// reclassify corrupt stored payloads (`Internal`) and caller-named
/// refusals (`Invalid`) as structured validation failures, so the arms
/// travel with the moved helpers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TopologyEnvelopeError {
    /// Invalid request/argument: the named key or template name is refused.
    #[error("invalid request: {0}")]
    Invalid(String),
    /// Internal fault: a corrupt stored payload or serialisation failure.
    #[error("internal error: {0}")]
    Internal(String),
    /// Structured topology validation failure (unsupported schema version,
    /// over-long change note), field-for-field the foundation shape.
    #[error(transparent)]
    Validation(#[from] TopologyValidationError),
}

/// Build a structured validation refusal in the envelope error shape.
pub(crate) fn validation(
    code: &str,
    node_id: Option<&str>,
    wire_id: Option<&str>,
    port_id: Option<&str>,
    message: impl Into<String>,
) -> TopologyEnvelopeError {
    TopologyEnvelopeError::Validation(TopologyValidationError {
        code: code.into(),
        node_id: node_id.map(str::to_owned),
        wire_id: wire_id.map(str::to_owned),
        port_id: port_id.map(str::to_owned),
        message: message.into(),
    })
}

/// Serialise a topology payload to JSON text, naming a failure with
/// the caller's context as the Internal fault it is. Every payload
/// these doors build is plain JSON data (values, strings, numbers)
/// and cannot fail to serialise today, so the three call sites' own
/// copies of this mapping were unreachable; one generic body keeps
/// the refusal identical on all of them and pinnable with a
/// serializer that does fail.
pub fn topology_json_string<T: serde::Serialize>(
    value: &T,
    context: &str,
) -> Result<String, TopologyEnvelopeError> {
    serde_json::to_string(value)
        .map_err(|e| TopologyEnvelopeError::Internal(format!("{context}: {e}")))
}

/// Resolve the settings key for one Apply request's revision ledger.
///
/// Validates the request id against the same control-char/slash length rules
/// as the topology branch keys; the ledger is stored under
/// `TOPOLOGY_APPLY_REQUEST_PREFIX`.
pub fn topology_apply_request_key(request_id: &str) -> Result<String, TopologyEnvelopeError> {
    // The seam judges blank/control (whitespace is part of the
    // spelled id, kept verbatim in the ledger key); the cap and the
    // separator rule are this wrapper's domain rules.
    if classify_identity_allowing_whitespace(request_id).is_err()
        || request_id.len() > 200
        || request_id.contains('/')
    {
        return Err(TopologyEnvelopeError::Invalid(
            "topology request id contains invalid characters".into(),
        ));
    }
    Ok(format!("{TOPOLOGY_APPLY_REQUEST_PREFIX}{request_id}"))
}

/// Read the `revision` field from a stored topology envelope (`0` when absent).
pub fn topology_revision_from_json(value: &Value) -> u64 {
    value.get("revision").and_then(Value::as_u64).unwrap_or(0)
}

/// Serialise the request ledger entry (revision + fingerprint) for storage.
pub fn topology_apply_ledger_json(
    revision: u64,
    fingerprint: &str,
) -> Result<String, TopologyEnvelopeError> {
    topology_json_string(
        &serde_json::json!({
            "revision": revision,
            "fingerprint": fingerprint,
        }),
        "serialize topology request ledger",
    )
}

/// Serialise the versioned graph envelope, defaulting missing wire ports.
///
/// Mirrors the save-side port normalization (`from_port ?? right`, `to_port
/// ?? left`) so the stored envelope matches what the frontend loader
/// expects.
pub fn topology_envelope_json(
    nodes: &[Value],
    wires: &[Value],
    revision: u64,
    resolved_issue_keys: &[String],
) -> Result<String, TopologyEnvelopeError> {
    let wires: Vec<Value> = wires
        .iter()
        .cloned()
        .map(|mut wire| {
            if let Some(object) = wire.as_object_mut() {
                object
                    .entry("from_port")
                    .or_insert_with(|| Value::String("right".into()));
                object
                    .entry("to_port")
                    .or_insert_with(|| Value::String("left".into()));
            }
            wire
        })
        .collect();
    topology_json_string(
        &serde_json::json!({
            "schema_version": TOPOLOGY_SCHEMA_VERSION,
            "revision": revision,
            "nodes": nodes,
            "wires": wires,
            "resolved_issue_keys": resolved_issue_keys,
        }),
        "serialize topology",
    )
}

/// Allow a canonical legacy diagram to be read once by its matching branch.
///
/// Unscoped diagrams without a stable `store_profile_id` are intentionally
/// not guessed into a branch: doing so would recreate the cross-branch leak
/// this key split is meant to prevent.
pub fn legacy_topology_belongs_to_branch(
    value: &Value,
    branch_id: &str,
) -> Result<bool, TopologyEnvelopeError> {
    let (nodes, wires) = if value.get("schema_version").is_some() {
        validate_topology_envelope(value)?
    } else {
        let object = value.as_object().ok_or_else(|| {
            TopologyEnvelopeError::Internal("topology payload must be an object".into())
        })?;
        let nodes = object
            .get("nodes")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let wires = object
            .get("wires")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        (nodes, wires)
    };
    Ok(semantic_branch_profile_id(nodes, wires) == Some(branch_id))
}

/// Persist the exact command payload in a versioned graph envelope.
pub fn validate_topology_envelope(
    value: &Value,
) -> Result<(&[Value], &[Value]), TopologyEnvelopeError> {
    let object = value.as_object().ok_or_else(|| {
        TopologyEnvelopeError::Internal("topology payload must be an object".into())
    })?;
    if let Some(version) = object.get("schema_version")
        && version.as_u64() != Some(TOPOLOGY_SCHEMA_VERSION)
    {
        return Err(validation(
            "unsupported-schema-version",
            None,
            None,
            None,
            format!("unsupported topology schema version: {version}"),
        ));
    }
    let nodes = object
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            TopologyEnvelopeError::Internal("topology payload is missing nodes".into())
        })?;
    let wires = object
        .get("wires")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            TopologyEnvelopeError::Internal("topology payload is missing wires".into())
        })?;
    Ok((nodes.as_slice(), wires.as_slice()))
}

/// Minimal load-time shape gate.
///
/// The load boundary stays raw: stored nodes and wires must carry only the
/// field the editor cannot operate without — a non-empty `id` (the editor
/// keys every node and wire by id). Display/geometry fields (`name`,
/// `subtitle`, `x`, `y`), directions, ports, and unknown node types are all
/// healed or folded by the frontend load path (normalizeWireDirection,
/// nodeKind's unknown-type fold, port defaults, ghost-wire filtering). Wire
/// endpoints are deliberately NOT required here: the editor's ghost-wire
/// filter drops an endpoint-less wire exactly like a wire with unknown
/// endpoints (already served raw), so requiring endpoint presence would
/// brick a whole topology over one legacy wire. Requiring any of these
/// fields would brick a whole topology over a single legacy row — the same
/// failure the raw-load fixes for corrupt directions and semantic
/// violations were about. The strict typed parse (name/x/y required) still
/// runs at the save/Apply boundary, where the healed value must hold.
pub fn validate_load_shape(nodes: &[Value], wires: &[Value]) -> Result<(), TopologyEnvelopeError> {
    for node in nodes {
        require_load_id(node, "node")?;
    }
    for wire in wires {
        require_load_id(wire, "wire")?;
    }
    Ok(())
}

/// A loadable node or wire must be an object with a non-empty id.
pub fn require_load_id(value: &Value, what: &str) -> Result<(), TopologyEnvelopeError> {
    let object = value.as_object().ok_or_else(|| {
        TopologyEnvelopeError::Internal(format!("topology {what} must be an object"))
    })?;
    let id = object.get("id").and_then(Value::as_str);
    if trimmed_identity_ref(id).is_none() {
        return Err(TopologyEnvelopeError::Internal(format!(
            "topology {what} is missing a valid id"
        )));
    }
    Ok(())
}

/// Resolve the branch-scoped runtime plan key paired with a topology key.
pub fn topology_runtime_setting_key(topology_key: &str) -> Result<String, TopologyEnvelopeError> {
    if topology_key == TOPOLOGY_SETTING_KEY {
        return Ok(TOPOLOGY_RUNTIME_SETTING_KEY.to_owned());
    }
    let prefix = format!("{TOPOLOGY_SETTING_KEY}/");
    let branch_id = topology_key
        .strip_prefix(&prefix)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| TopologyEnvelopeError::Internal("invalid topology setting key".into()))?;
    Ok(format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/{branch_id}"))
}

/// Compile operational semantic wires into the runtime routing artifact.
///
/// Location ownership edges stay in the diagram contract; operational edges
/// are copied into a branch-scoped manifest consumed by runtime adapters. The
/// manifest deliberately keeps stable instance IDs and semantic port fields,
/// never display names or canvas coordinates.
pub fn compile_topology_runtime_plan(
    nodes: &[Value],
    wires: &[Value],
    branch_id: Option<String>,
) -> Value {
    let node_ids: std::collections::HashSet<&str> = nodes
        .iter()
        .filter_map(|node| value_string(node, "id"))
        .collect();
    let node_by_id: std::collections::HashMap<&str, &Value> = nodes
        .iter()
        .filter_map(|node| value_string(node, "id").map(|id| (id, node)))
        .collect();
    let routes: Vec<Value> = wires
        .iter()
        .filter(|wire| value_string(wire, "relationship_type") != Some("location"))
        .filter(|wire| {
            node_ids.contains(value_string(wire, "from_node_id").unwrap_or_default())
                && node_ids.contains(value_string(wire, "to_node_id").unwrap_or_default())
        })
        .map(|wire| {
            serde_json::json!({
                "wire_id": value_string(wire, "id").unwrap_or_default(),
                "source_instance_id": value_string(wire, "from_node_id").unwrap_or_default(),
                "target_instance_id": value_string(wire, "to_node_id").unwrap_or_default(),
                "from_port_id": value_string(wire, "from_port_id").unwrap_or_default(),
                "to_port_id": value_string(wire, "to_port_id").unwrap_or_default(),
                "relationship_type": value_string(wire, "relationship_type").unwrap_or_default(),
                "target_node_kind": value_string(
                    node_by_id
                        .get(value_string(wire, "to_node_id").unwrap_or_default())
                        .copied()
                        .unwrap_or(&Value::Null),
                    "type",
                ).unwrap_or_default(),
            })
        })
        .collect();
    serde_json::json!({
        "schema_version": TOPOLOGY_SCHEMA_VERSION,
        "branch_id": branch_id,
        "routes": routes,
    })
}

/// Resolve the settings key for one branch topology.
///
/// The unscoped key remains the compatibility path for legacy callers. New
/// branch-aware callers always use a separate key, so one branch can never
/// overwrite another branch's diagram. A padded branch id is refused, not
/// trimmed: storing it verbatim would scope the diagram to a branch no
/// other door names, and trimming would silently re-scope the caller's
/// request to a different branch than the one it spelled.
pub fn topology_setting_key(branch_id: Option<&str>) -> Result<String, TopologyEnvelopeError> {
    let Some(branch_id) = branch_id else {
        return Ok(TOPOLOGY_SETTING_KEY.to_owned());
    };
    // The seam judges blank/control with interior whitespace kept
    // as spelled; padding is refused by comparing the trimmed form
    // against the spelling (see the doc above), and the cap and
    // separator rule are this wrapper's domain rules.
    if classify_identity_allowing_whitespace(branch_id).is_err()
        || trimmed_identity_ref(Some(branch_id)) != Some(branch_id)
        || branch_id.len() > 200
        || branch_id.contains('/')
    {
        return Err(TopologyEnvelopeError::Invalid(
            "topology branch id contains invalid characters".into(),
        ));
    }
    Ok(format!("{TOPOLOGY_SETTING_KEY}/{branch_id}"))
}

/// Validate a merchant-supplied template name and return its stored form.
///
/// The name becomes a segment of the settings key, so it is checked the way
/// [`topology_setting_key`] checks a branch id rather than the way a display
/// label is checked: trimmed, non-empty, bounded in length, and free of
/// separators that would let one template forge a key outside the template
/// namespace. Whitespace inside a name is kept — "Weekend Setup" is a fine
/// template name.
pub fn normalize_template_name(raw: &str) -> Result<String, TopologyEnvelopeError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(TopologyEnvelopeError::Invalid(
            "template name is empty".into(),
        ));
    }
    if name.chars().count() > MAX_TEMPLATE_NAME_CHARS {
        return Err(TopologyEnvelopeError::Invalid(format!(
            "template name exceeds {MAX_TEMPLATE_NAME_CHARS} characters"
        )));
    }
    if name
        .chars()
        .any(|ch| ch.is_control() || ch == '/' || ch == '\\')
    {
        return Err(TopologyEnvelopeError::Invalid(
            "template name contains invalid characters".into(),
        ));
    }
    Ok(name.to_owned())
}

/// Settings key for one template under one branch's topology key.
pub fn template_setting_key(topology_key: &str, name: &str) -> String {
    format!("{topology_key}/{TOPOLOGY_TEMPLATE_SEGMENT}/{name}")
}

/// Shared prefix of every template under one branch's topology key.
pub fn template_key_prefix(topology_key: &str) -> String {
    format!("{topology_key}/{TOPOLOGY_TEMPLATE_SEGMENT}/")
}

/// Serialize one persistence payload, naming a fault as the Internal
/// error it is. The three call sites serialize a `Value` or a plain
/// struct, which cannot fail in practice; one helper keeps the fault
/// arm real, identical, and pinnable with a serializer that does fail,
/// instead of three unreachable closures drifting apart.
pub fn serialize_json<T: Serialize>(
    value: &T,
    what: &str,
) -> Result<String, TopologyEnvelopeError> {
    serde_json::to_string(value)
        .map_err(|e| TopologyEnvelopeError::Internal(format!("serialize {what}: {e}")))
}

/// Sort template names for the list. Case-insensitive with a case-sensitive
/// tiebreak so "café", "Café" and "apple" land in the order a merchant reads
/// them, deterministically, on every platform.
pub fn sort_template_names(mut names: Vec<String>) -> Vec<String> {
    names.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    names
}

#[cfg(test)]
#[path = "topology_envelope_tests.rs"]
mod tests;
