//! Topology semantics: semantic-validation mapping, Apply fingerprint and
//! ledger/envelope helpers, and the settings-backed current-revision read.
//!
//! The pure envelope/apply-key/ledger/load-shape helpers live in
//! `foundation::topology_envelope`; this module keeps error-converting
//! wrappers at the module surface, plus the parts that name module/core
//! types: the semantic-validation error mapping, the Apply fingerprint
//! (over the workspace creation request shape) and the current-revision
//! read. Moved from `kasirmu_bridge::topology::semantics` (2026-12-28);
//! the bridge keeps session/permission doors and rebuilds the exact
//! `BridgeError` wire arms from [`crate::TopologyError`].

use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};

use foundation::topology::TopologyValidationError;

use crate::error::TopologyError;
use crate::model::CreateInstanceRequest;

use foundation::topology_model::*;

// The pure semantic-validation core lives in foundation::topology (shared
// domain contract; re-exported as kasirmu_core::topology); this module
// re-exports the value-level helpers and adapts validate_semantic_json's
// TopologyValidationError onto TopologyError::TopologyValidation, which the
// bridge wrapper rebuilds field-for-field onto the wire shape.
pub use kasirmu_core::topology::semantic_branch_profile_id;

/// Validate the semantic ownership contract, mapping foundation failures onto the
/// module error surface (same variant and fields the bridge wrapper rebuilds).
pub fn validate_semantic_json(nodes: &[Value], wires: &[Value]) -> Result<(), TopologyError> {
    kasirmu_core::topology::validate_semantic_json(nodes, wires).map_err(map_topology_error)
}

/// Map a foundation topology validation failure onto the module error shape.
fn map_topology_error(err: TopologyValidationError) -> TopologyError {
    let TopologyValidationError {
        code,
        node_id,
        wire_id,
        port_id,
        message,
    } = err;
    TopologyError::TopologyValidation {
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
pub fn topology_json_bytes<T: serde::Serialize>(
    value: &T,
    context: &str,
) -> Result<Vec<u8>, TopologyError> {
    serde_json::to_vec(value).map_err(|e| TopologyError::Internal(format!("{context}: {e}")))
}

/// Resolve the settings key for one Apply request's revision ledger;
/// pure body in `foundation::topology_envelope`.
pub fn topology_apply_request_key(request_id: &str) -> Result<String, TopologyError> {
    foundation::topology_envelope::topology_apply_request_key(request_id).map_err(Into::into)
}

/// Read the `revision` field from a stored topology envelope (`0` when absent).
pub use foundation::topology_envelope::topology_revision_from_json;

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
) -> Result<String, TopologyError> {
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
pub fn topology_apply_ledger_json(
    revision: u64,
    fingerprint: &str,
) -> Result<String, TopologyError> {
    foundation::topology_envelope::topology_apply_ledger_json(revision, fingerprint)
        .map_err(Into::into)
}

/// Read the current revision of a stored topology envelope (`0` when
/// the setting or the field is absent: the legacy envelope).
///
/// A PRESENT `revision` no producer mints (string, negative,
/// fractional, null, beyond `u64`), or a non-object envelope, is a
/// corrupt stored payload and refuses as Internal -- the same
/// verdict as unparseable JSON. Defaulting it to 0 would silently
/// reset the counter, and the next save would re-mint revision 1
/// over a live graph, desyncing the envelope from the revision-row
/// watermark replication trusts.
pub fn current_topology_revision(
    conn: &Connection,
    setting_key: &str,
) -> Result<u64, TopologyError> {
    let Some(raw) = kasirmu_core::Settings::get(conn, setting_key)? else {
        return Ok(0);
    };
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| TopologyError::Internal(format!("invalid topology JSON: {e}")))?;
    let Some(object) = value.as_object() else {
        return Err(TopologyError::Internal(
            "stored topology envelope is not a JSON object".into(),
        ));
    };
    match object.get("revision") {
        None => Ok(0),
        Some(revision) => revision.as_u64().ok_or_else(|| {
            TopologyError::Internal(
                "stored topology envelope revision is not an unsigned integer".into(),
            )
        }),
    }
}

/// Serialise the versioned graph envelope, defaulting missing wire ports;
/// pure body in `foundation::topology_envelope`.
pub fn topology_envelope_json(
    nodes: &[Value],
    wires: &[Value],
    revision: u64,
    resolved_issue_keys: &[String],
) -> Result<String, TopologyError> {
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
) -> Result<bool, TopologyError> {
    foundation::topology_envelope::legacy_topology_belongs_to_branch(value, branch_id)
        .map_err(Into::into)
}

/// Build a `TopologyError::TopologyValidation` failure with optional ids.
pub fn topology_validation(
    code: &str,
    node_id: Option<&str>,
    wire_id: Option<&str>,
    port_id: Option<&str>,
    message: impl Into<String>,
) -> TopologyError {
    TopologyError::TopologyValidation {
        code: code.into(),
        node_id: node_id.map(str::to_owned),
        wire_id: wire_id.map(str::to_owned),
        port_id: port_id.map(str::to_owned),
        message: message.into(),
    }
}

/// Validate a stored topology envelope's shape; pure body in
/// `foundation::topology_envelope`.
pub fn validate_topology_envelope(value: &Value) -> Result<(&[Value], &[Value]), TopologyError> {
    foundation::topology_envelope::validate_topology_envelope(value).map_err(Into::into)
}

/// Minimal load-time shape gate; pure body in
/// `foundation::topology_envelope` (the rationale for how little it
/// requires lives with the moved body).
pub fn validate_load_shape(nodes: &[Value], wires: &[Value]) -> Result<(), TopologyError> {
    foundation::topology_envelope::validate_load_shape(nodes, wires).map_err(Into::into)
}

#[cfg(test)]
#[path = "semantics_tests.rs"]
mod semantics_tests;
