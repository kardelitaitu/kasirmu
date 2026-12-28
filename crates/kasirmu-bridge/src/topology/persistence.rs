//! Topology persistence bridge wrappers.
//!
//! The database-backed bodies live in `modules_topology::persistence`
//! (2026-12-28); this module keeps the old
//! `kasirmu_bridge::topology::persistence::*` paths and rebuilds the
//! exact `BridgeError` arms from `TopologyError`. Session/permission
//! doors and gate order stay in `super::commands`; nothing here
//! authorizes a caller.

use rusqlite::Connection;
#[cfg(test)]
use serde::Serialize;
use serde_json::Value;

use crate::error::BridgeError;
use crate::workspaces::CreateInstanceRequest;

use platform_core::StoreDatabaseManager;

#[allow(unused_imports)]
use super::model::*;
#[allow(unused_imports)]
use super::revisions::*;
#[allow(unused_imports)]
use super::semantics::*;

pub use modules_topology::persistence::{TopologyApplyRecovery, WorkspaceApplySnapshot};

/// Resolve the branch-scoped runtime plan key paired with a topology key.
pub fn topology_runtime_setting_key(topology_key: &str) -> Result<String, BridgeError> {
    modules_topology::persistence::topology_runtime_setting_key(topology_key).map_err(Into::into)
}

/// Compile operational semantic wires into the runtime routing artifact.
pub use foundation::topology_envelope::compile_topology_runtime_plan;

/// Resolve the settings key for one branch topology.
pub fn topology_setting_key(branch_id: Option<&str>) -> Result<String, BridgeError> {
    modules_topology::persistence::topology_setting_key(branch_id).map_err(Into::into)
}

/// Validate a merchant-supplied template name and return its stored form.
pub fn normalize_template_name(raw: &str) -> Result<String, BridgeError> {
    modules_topology::persistence::normalize_template_name(raw).map_err(Into::into)
}

/// Sort template names for the list.
pub use foundation::topology_envelope::sort_template_names;
/// Shared prefix of every template under one branch's topology key.
pub use foundation::topology_envelope::template_key_prefix;
/// Settings key for one template under one branch's topology key.
pub use foundation::topology_envelope::template_setting_key;

/// Serialize one persistence payload, naming a fault as the Internal
/// error it is.
#[cfg(test)]
pub(super) fn serialize_json<T: Serialize>(value: &T, what: &str) -> Result<String, BridgeError> {
    modules_topology::persistence::serialize_json(value, what).map_err(Into::into)
}

/// Save a diagram template (no diagram gates; authorization is the
/// caller's, in `super::commands`).
pub fn template_save(
    conn: &Connection,
    topology_key: &str,
    raw_name: &str,
    payload: &Value,
) -> Result<(), BridgeError> {
    modules_topology::persistence::template_save(conn, topology_key, raw_name, payload)
        .map_err(Into::into)
}

/// Load one diagram template, or `None` when absent or unreadable.
pub fn template_load(
    conn: &Connection,
    topology_key: &str,
    raw_name: &str,
) -> Result<Option<Value>, BridgeError> {
    modules_topology::persistence::template_load(conn, topology_key, raw_name).map_err(Into::into)
}

/// Names of a branch's templates, sorted for a stable list.
pub fn template_list(conn: &Connection, topology_key: &str) -> Result<Vec<String>, BridgeError> {
    modules_topology::persistence::template_list(conn, topology_key).map_err(Into::into)
}

/// Delete one template. Returns `false` when it did not exist.
pub fn template_delete(
    conn: &Connection,
    topology_key: &str,
    raw_name: &str,
) -> Result<bool, BridgeError> {
    modules_topology::persistence::template_delete(conn, topology_key, raw_name).map_err(Into::into)
}

/// Save a versioned topology envelope under a settings key.
/// CONTRACT — callers must gate; see `modules_topology::persistence`.
#[allow(clippy::too_many_arguments)]
pub fn save_topology_json_at_key_with_revision(
    conn: &Connection,
    nodes: Vec<Value>,
    wires: Vec<Value>,
    setting_key: &str,
    resolved_issue_keys: &[String],
    expected_revision: Option<u64>,
    request: Option<(&str, &str)>,
    branch_registry: Option<&Connection>,
    revision_ctx: Option<&TopologyRevisionContext<'_>>,
) -> Result<u64, BridgeError> {
    modules_topology::persistence::save_topology_json_at_key_with_revision(
        conn,
        nodes,
        wires,
        setting_key,
        resolved_issue_keys,
        expected_revision,
        request,
        branch_registry,
        revision_ctx,
    )
    .map_err(Into::into)
}

/// The registries form of the versioned envelope save.
/// CONTRACT — callers must gate; see `modules_topology::persistence`.
#[allow(clippy::too_many_arguments)]
pub fn save_topology_json_at_key_with_registries(
    conn: &Connection,
    nodes: Vec<Value>,
    wires: Vec<Value>,
    setting_key: &str,
    resolved_issue_keys: &[String],
    expected_revision: Option<u64>,
    request: Option<(&str, &str)>,
    ownership_registries: &[&Connection],
    revision_ctx: Option<&TopologyRevisionContext<'_>>,
) -> Result<u64, BridgeError> {
    modules_topology::persistence::save_topology_json_at_key_with_registries(
        conn,
        nodes,
        wires,
        setting_key,
        resolved_issue_keys,
        expected_revision,
        request,
        ownership_registries,
        revision_ctx,
    )
    .map_err(Into::into)
}

/// Restore the topology setting after a compensating Apply failure.
pub fn restore_topology_setting(
    conn: &Connection,
    setting_key: &str,
    previous: Option<&str>,
) -> Result<(), BridgeError> {
    modules_topology::persistence::restore_topology_setting(conn, setting_key, previous)
        .map_err(Into::into)
}

/// Persist the Apply compensation journal for crash-recovery replay.
pub fn persist_topology_recovery(
    conn: &Connection,
    recovery: &TopologyApplyRecovery,
) -> Result<(), BridgeError> {
    modules_topology::persistence::persist_topology_recovery(conn, recovery).map_err(Into::into)
}

/// Remove the Apply compensation journal once both databases are settled.
pub fn clear_topology_recovery(conn: &Connection) -> Result<(), BridgeError> {
    modules_topology::persistence::clear_topology_recovery(conn).map_err(Into::into)
}

/// Complete a previously interrupted cross-database Apply before
/// accepting a new mutation.
pub async fn recover_pending_topology_apply_at_startup(
    db: &tokio::sync::Mutex<Connection>,
    db_manager: &StoreDatabaseManager,
    apply_lock: &tokio::sync::Mutex<()>,
) -> Result<(), BridgeError> {
    modules_topology::persistence::recover_pending_topology_apply_at_startup(
        db, db_manager, apply_lock,
    )
    .await
    .map_err(Into::into)
}

/// Replay or compensate a pending cross-database Apply for one store.
pub async fn recover_pending_topology_apply(
    db: &tokio::sync::Mutex<Connection>,
    db_manager: &StoreDatabaseManager,
    expected_store_id: &str,
) -> Result<(), BridgeError> {
    modules_topology::persistence::recover_pending_topology_apply(db, db_manager, expected_store_id)
        .await
        .map_err(Into::into)
}

/// Snapshot workspace rows an Apply will touch, for compensation.
pub async fn snapshot_workspace_rows(
    db_manager: &StoreDatabaseManager,
    store_id: &str,
    updates: &[UpdateInstanceRequest],
    archives: &[String],
) -> Result<Vec<WorkspaceApplySnapshot>, BridgeError> {
    modules_topology::persistence::snapshot_workspace_rows(db_manager, store_id, updates, archives)
        .await
        .map_err(Into::into)
}

/// Compensate a workspace diff after a failed Apply.
pub async fn compensate_workspace_diff(
    db_manager: &StoreDatabaseManager,
    store_id: &str,
    creations: &[CreateInstanceRequest],
    snapshots: &[WorkspaceApplySnapshot],
) -> Result<(), BridgeError> {
    modules_topology::persistence::compensate_workspace_diff(
        db_manager, store_id, creations, snapshots,
    )
    .await
    .map_err(Into::into)
}

/// Verify the canonical Branch Location exists in the registry database.
pub fn validate_semantic_ownership(
    conn: &Connection,
    nodes: &[Value],
    wires: &[Value],
) -> Result<(), BridgeError> {
    modules_topology::persistence::validate_semantic_ownership(conn, nodes, wires)
        .map_err(Into::into)
}

/// Verify the canonical Branch Location exists in at least one registry.
pub fn validate_semantic_ownership_in(
    registries: &[&Connection],
    nodes: &[Value],
    wires: &[Value],
) -> Result<(), BridgeError> {
    modules_topology::persistence::validate_semantic_ownership_in(registries, nodes, wires)
        .map_err(Into::into)
}

/// The strict Apply gate: canonical-semantic and structural checks.
pub(crate) fn validate_apply_gate(
    registries: &[&Connection],
    nodes: &[Value],
    wires: &[Value],
) -> Result<(), BridgeError> {
    modules_topology::persistence::validate_apply_gate(registries, nodes, wires).map_err(Into::into)
}

/// Refuse a diagram whose warehouse count exceeds the tier quota.
pub(crate) fn validate_warehouse_quota(
    nodes: &[Value],
    tier: &kasirmu_core::subscription::SubscriptionTier,
) -> Result<(), BridgeError> {
    modules_topology::persistence::validate_warehouse_quota(nodes, tier).map_err(Into::into)
}

/// Refuse capacity-aware routing into a full warehouse.
pub fn validate_warehouse_capacity(
    nodes: &[Value],
    wires: &[Value],
    tier: &kasirmu_core::subscription::SubscriptionTier,
    resolved_issue_keys: &[String],
) -> Result<(), BridgeError> {
    modules_topology::persistence::validate_warehouse_capacity(
        nodes,
        wires,
        tier,
        resolved_issue_keys,
    )
    .map_err(Into::into)
}

/// Validate diagram node/wire payloads without persisting.
pub fn validate_diagram_payloads(nodes: &[Value], wires: &[Value]) -> Result<(), BridgeError> {
    modules_topology::persistence::validate_diagram_payloads(nodes, wires).map_err(Into::into)
}

/// Validate typed node and wire structure without persisting it.
pub fn validate_topology_structure(
    nodes: &[TopologyNodePayload],
    wires: &[TopologyWirePayload],
) -> Result<(), BridgeError> {
    modules_topology::persistence::validate_topology_structure(nodes, wires).map_err(Into::into)
}

#[cfg(test)]
#[path = "persistence_tests.rs"]
mod persistence_tests;

#[cfg(test)]
#[path = "topology_persistence_tests.rs"]
mod topology_persistence_tests;
