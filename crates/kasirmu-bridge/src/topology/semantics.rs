//! Semantic validation engine for the topology graph (pure JSON/Value logic).
//!
//! Validates nodes/wires as serde_json values against the shared semantics
//! contract (topologySemantics.json) and the ADR #34 typed-connection gates.
//! Includes the apply-key/revision/fingerprint/ledger JSON helpers, which are
//! value-level and deliberately Tauri-free. Extracted from
//! commands/topology.rs.
//!
//! Ported verbatim from
//! `apps/desktop-tauri/src/commands/topology/semantics.rs` (Wave E step E9c) as
//! the second leaf of the `kasirmu_bridge::topology` mirror: `super::model::*` and
//! every relative path stay exactly as written. The desktop module re-exports
//! this surface and keeps the `kasirmu_core::topology` re-export blocks locally,
//! because their consumers are sibling desktop modules (two call sites pass
//! `value_string(..)` straight into `topology_validation`) and the topology
//! root cfg(test) globs. Only the name these bodies actually use is
//! re-imported here.
//!
//! The pure envelope/apply-key/ledger/load-shape helpers live in
//! `foundation::topology_envelope`; this module keeps error-converting
//! wrappers and re-exports at the old paths, plus the parts that name
//! bridge/core types: the semantic-validation error mapping, the Apply
//! fingerprint (over the bridge workspace request shape) and the
//! settings-backed current-revision read.

use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};

use foundation::topology::TopologyValidationError;

use crate::error::BridgeError;
use crate::workspaces::CreateInstanceRequest;

use super::model::*;

// The pure semantic-validation core lives in foundation::topology (shared
// domain contract; re-exported as kasirmu_core::topology); this module
// re-exports the value-level helpers the desktop layers consume and adapts
// validate_semantic_json's TopologyValidationError onto the
// AppError::TopologyValidation wire shape, which the shim mapper rebuilds
// field-for-field from BridgeError::TopologyValidation.
pub(crate) use kasirmu_core::topology::semantic_branch_profile_id;

/// Validate the semantic ownership contract, mapping foundation failures onto the
/// desktop AppError surface (same variant and fields as before the move).
pub fn validate_semantic_json(nodes: &[Value], wires: &[Value]) -> Result<(), BridgeError> {
    kasirmu_core::topology::validate_semantic_json(nodes, wires).map_err(map_topology_error)
}

/// Map a foundation topology validation failure onto the desktop wire shape.
fn map_topology_error(err: TopologyValidationError) -> BridgeError {
    let TopologyValidationError {
        code,
        node_id,
        wire_id,
        port_id,
        message,
    } = err;
    BridgeError::TopologyValidation {
        code,
        node_id,
        wire_id,
        port_id,
        message,
    }
}

/// Serialise a topology payload to JSON bytes for the fingerprint
/// hash input, naming a failure with the caller's context as the
/// Internal fault it is (the text twin lives in
/// `foundation::topology_envelope`).
fn topology_json_bytes<T: serde::Serialize>(
    value: &T,
    context: &str,
) -> Result<Vec<u8>, BridgeError> {
    serde_json::to_vec(value).map_err(|e| BridgeError::Internal(format!("{context}: {e}")))
}

/// Resolve the settings key for one Apply request's revision ledger;
/// pure body in `foundation::topology_envelope`.
pub fn topology_apply_request_key(request_id: &str) -> Result<String, BridgeError> {
    foundation::topology_envelope::topology_apply_request_key(request_id).map_err(Into::into)
}

/// Read the `revision` field from a stored topology envelope (`0` when absent).
pub(crate) use foundation::topology_envelope::topology_revision_from_json;

/// Hash the full Apply request into a stable idempotency fingerprint.
///
/// SHA-256 over the canonical JSON of every Apply input; the same logical
/// request always yields the same fingerprint, so the request ledger can
/// detect and reject replay after a crash or retry.
#[allow(clippy::too_many_arguments)]
pub fn topology_apply_fingerprint(
    store_id: &str,
    branch_id: Option<&str>,
    base_revision: u64,
    workspace_creations: &[CreateInstanceRequest],
    workspace_updates: &[UpdateInstanceRequest],
    workspace_archives: &[String],
    diagram_nodes: &[Value],
    diagram_wires: &[Value],
    resolved_issue_keys: &[String],
) -> Result<String, BridgeError> {
    let payload = serde_json::json!({
        "store_id": store_id,
        "branch_id": branch_id,
        "base_revision": base_revision,
        "workspace_creations": workspace_creations,
        "workspace_updates": workspace_updates,
        "workspace_archives": workspace_archives,
        "diagram_nodes": diagram_nodes,
        "diagram_wires": diagram_wires,
        "resolved_issue_keys": resolved_issue_keys,
    });
    topology_json_bytes(&payload, "serialize topology request").map(|bytes| {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        hex::encode(hasher.finalize())
    })
}

/// Serialise the request ledger entry (revision + fingerprint) for storage;
/// pure body in `foundation::topology_envelope`.
pub fn topology_apply_ledger_json(revision: u64, fingerprint: &str) -> Result<String, BridgeError> {
    foundation::topology_envelope::topology_apply_ledger_json(revision, fingerprint)
        .map_err(Into::into)
}

/// Read the current revision of a stored topology envelope (`0` when absent).
pub fn current_topology_revision(conn: &Connection, setting_key: &str) -> Result<u64, BridgeError> {
    let Some(raw) = kasirmu_core::Settings::get(conn, setting_key)? else {
        return Ok(0);
    };
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| BridgeError::Internal(format!("invalid topology JSON: {e}")))?;
    Ok(topology_revision_from_json(&value))
}

/// Serialise the versioned graph envelope, defaulting missing wire ports;
/// pure body in `foundation::topology_envelope`.
pub fn topology_envelope_json(
    nodes: &[Value],
    wires: &[Value],
    revision: u64,
    resolved_issue_keys: &[String],
) -> Result<String, BridgeError> {
    foundation::topology_envelope::topology_envelope_json(
        nodes,
        wires,
        revision,
        resolved_issue_keys,
    )
    .map_err(Into::into)
}

/// Allow a canonical legacy diagram to be read once by its matching branch;
/// pure body in `foundation::topology_envelope`.
pub fn legacy_topology_belongs_to_branch(
    value: &Value,
    branch_id: &str,
) -> Result<bool, BridgeError> {
    foundation::topology_envelope::legacy_topology_belongs_to_branch(value, branch_id)
        .map_err(Into::into)
}

/// Build a desktop `BridgeError::TopologyValidation` failure with optional ids.
pub fn topology_validation(
    code: &str,
    node_id: Option<&str>,
    wire_id: Option<&str>,
    port_id: Option<&str>,
    message: impl Into<String>,
) -> BridgeError {
    BridgeError::TopologyValidation {
        code: code.into(),
        node_id: node_id.map(str::to_owned),
        wire_id: wire_id.map(str::to_owned),
        port_id: port_id.map(str::to_owned),
        message: message.into(),
    }
}

/// Validate a stored topology envelope's shape; pure body in
/// `foundation::topology_envelope`.
pub fn validate_topology_envelope(value: &Value) -> Result<(&[Value], &[Value]), BridgeError> {
    foundation::topology_envelope::validate_topology_envelope(value).map_err(Into::into)
}

/// Minimal load-time shape gate; pure body in
/// `foundation::topology_envelope` (the rationale for how little it
/// requires lives with the moved body).
pub fn validate_load_shape(nodes: &[Value], wires: &[Value]) -> Result<(), BridgeError> {
    foundation::topology_envelope::validate_load_shape(nodes, wires).map_err(Into::into)
}

#[cfg(test)]
#[path = "semantics_tests.rs"]
mod semantics_tests;
