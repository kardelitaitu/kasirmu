//! Topology semantics bridge wrappers.
//!
//! The bodies live in `modules_topology::semantics` (2026-12-28); this
//! module keeps the old `kasirmu_bridge::topology::semantics::*` paths
//! and rebuilds the exact `BridgeError` arms from `TopologyError`, so
//! command doors, desktop adapters and the mounted tests resolve
//! unchanged. The pure helpers remain in `foundation::topology_envelope`.

use rusqlite::Connection;
use serde_json::Value;

use crate::error::BridgeError;
#[cfg(test)]
use crate::workspaces::CreateInstanceRequest;

use super::model::*;

#[cfg(test)]
pub(crate) use modules_topology::semantics::topology_revision_from_json;

/// Serialise a topology payload to JSON bytes for the fingerprint hash
/// input; body in the topology module semantics.
#[cfg(test)]
fn topology_json_bytes<T: serde::Serialize>(
    value: &T,
    context: &str,
) -> Result<Vec<u8>, BridgeError> {
    modules_topology::semantics::topology_json_bytes(value, context).map_err(Into::into)
}

/// Validate the semantic ownership contract; body in
/// `modules_topology::semantics`, wire arm rebuilt here.
pub fn validate_semantic_json(nodes: &[Value], wires: &[Value]) -> Result<(), BridgeError> {
    modules_topology::semantics::validate_semantic_json(nodes, wires).map_err(Into::into)
}

/// Resolve the settings key for one Apply request's revision ledger.
pub fn topology_apply_request_key(request_id: &str) -> Result<String, BridgeError> {
    modules_topology::semantics::topology_apply_request_key(request_id).map_err(Into::into)
}

/// Hash the full Apply request into a stable idempotency fingerprint.
#[allow(clippy::too_many_arguments)]
pub fn topology_apply_fingerprint(
    store_id: &str,
    branch_id: Option<&str>,
    base_revision: u64,
    workspace_creations: &[crate::workspaces::CreateInstanceRequest],
    workspace_updates: &[UpdateInstanceRequest],
    workspace_archives: &[String],
    diagram_nodes: &[Value],
    diagram_wires: &[Value],
    resolved_issue_keys: &[String],
) -> Result<String, BridgeError> {
    modules_topology::semantics::topology_apply_fingerprint(
        store_id,
        branch_id,
        base_revision,
        workspace_creations,
        workspace_updates,
        workspace_archives,
        diagram_nodes,
        diagram_wires,
        resolved_issue_keys,
    )
    .map_err(Into::into)
}

/// Serialise the request ledger entry (revision + fingerprint) for storage.
pub fn topology_apply_ledger_json(revision: u64, fingerprint: &str) -> Result<String, BridgeError> {
    modules_topology::semantics::topology_apply_ledger_json(revision, fingerprint)
        .map_err(Into::into)
}

/// Read the current revision of a stored topology envelope (`0` when absent).
pub fn current_topology_revision(conn: &Connection, setting_key: &str) -> Result<u64, BridgeError> {
    modules_topology::semantics::current_topology_revision(conn, setting_key).map_err(Into::into)
}

/// Serialise the versioned graph envelope, defaulting missing wire ports.
pub fn topology_envelope_json(
    nodes: &[Value],
    wires: &[Value],
    revision: u64,
    resolved_issue_keys: &[String],
) -> Result<String, BridgeError> {
    modules_topology::semantics::topology_envelope_json(nodes, wires, revision, resolved_issue_keys)
        .map_err(Into::into)
}

/// Allow a canonical legacy diagram to be read once by its matching branch.
pub fn legacy_topology_belongs_to_branch(
    value: &Value,
    branch_id: &str,
) -> Result<bool, BridgeError> {
    modules_topology::semantics::legacy_topology_belongs_to_branch(value, branch_id)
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
    modules_topology::semantics::topology_validation(code, node_id, wire_id, port_id, message)
        .into()
}

/// Validate a stored topology envelope's shape.
pub fn validate_topology_envelope(value: &Value) -> Result<(&[Value], &[Value]), BridgeError> {
    modules_topology::semantics::validate_topology_envelope(value).map_err(Into::into)
}

/// Minimal load-time shape gate.
pub fn validate_load_shape(nodes: &[Value], wires: &[Value]) -> Result<(), BridgeError> {
    modules_topology::semantics::validate_load_shape(nodes, wires).map_err(Into::into)
}

#[cfg(test)]
#[path = "semantics_tests.rs"]
mod semantics_tests;
