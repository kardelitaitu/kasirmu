//! Topology persistence: branch-scoped settings keys, save/load, and the
//! cross-database Apply recovery journal.
//!
//! Extracted from commands/topology.rs. Depends on the semantic engine
//! (`super::semantics`) for the save/Apply-time gates.
//!
//! Wave E (step d): the bodies moved to `kasirmu_bridge::topology::persistence`;
//! this module re-exports them for the mounted tests and keeps one production
//! item of its own: the `&AppState` startup-recovery adapter, because
//! `app_setup` calls it through a shared state handle the bridge never sees,
//! handing over exactly the parts the moved body reaches (`db`,
//! `db_manager`, `topology_apply_lock`), so no lock is added, removed or
//! reordered. Everything else here is test-only and lives in the
//! `#[cfg(test)] test_adapters` module below: the scoped-recovery and value
//! adapters (the mounted tests consume their results where the
//! `From<BridgeError>` seam cannot apply) and the legacy save/load helpers,
//! which stay here on purpose because a dependency is compiled without
//! `cfg(test)`, so a test-only item in the bridge would not exist in its
//! artifact and no re-export could hand it back to the desktop test suite.
//! Adapters whose caller set collapsed to zero (the snapshot/compensate
//! pair, the template quartet, `validate_warehouse_capacity`) were deleted
//! 2026-12-29: production and the mounted tests call the bridge bodies
//! directly, and the glob re-export keeps those names resolving.

use crate::error::AppError;
use crate::state::AppState;

// The bridge glob only feeds the mounted tests through the root re-export
// now that the zero-caller adapters are gone; the test-only adapters and
// save/load helpers below live in a cfg(test) module, so they stay out of
// the production shell count instead of riding #[allow(dead_code)].
#[cfg(test)]
pub use kasirmu_bridge::topology::persistence::*;

/// Adapter over the bridge startup recovery. The bridge side still drops its
/// global guard before acquiring the apply lock, exactly as before the move.
pub async fn recover_pending_topology_apply_at_startup(state: &AppState) -> Result<(), AppError> {
    kasirmu_bridge::topology::persistence::recover_pending_topology_apply_at_startup(
        &state.db,
        &state.db_manager,
        &state.topology_apply_lock,
    )
    .await
    .map_err(Into::into)
}

// Test-only AppError adapters and legacy save/load helpers: the mounted
// topology tests (and the cfg(test) save_topology harness in commands.rs)
// are their only callers, so they live in a cfg(test) module instead of
// the production shell count. Names, parameter lists and
// `Result<_, AppError>` types are unchanged.
#[cfg(test)]
pub(crate) mod test_adapters {
    use super::super::model::*;
    use super::super::revisions::*;
    use super::super::semantics::*;
    use super::*;
    use rusqlite::Connection;
    use serde_json::Value;

    /// Adapter over [`kasirmu_bridge::topology::persistence::recover_pending_topology_apply`].
    pub(crate) async fn recover_pending_topology_apply(
        state: &AppState,
        expected_store_id: &str,
    ) -> Result<(), AppError> {
        kasirmu_bridge::topology::persistence::recover_pending_topology_apply(
            &state.db,
            &state.db_manager,
            expected_store_id,
        )
        .await
        .map_err(Into::into)
    }

    /// Adapter over [`kasirmu_bridge::topology::persistence::topology_setting_key`].
    pub(crate) fn topology_setting_key(branch_id: Option<&str>) -> Result<String, AppError> {
        kasirmu_bridge::topology::persistence::topology_setting_key(branch_id).map_err(Into::into)
    }

    /// Adapter over [`kasirmu_bridge::topology::persistence::save_topology_json_at_key_with_revision`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn save_topology_json_at_key_with_revision(
        conn: &Connection,
        nodes: Vec<Value>,
        wires: Vec<Value>,
        setting_key: &str,
        resolved_issue_keys: &[String],
        expected_revision: Option<u64>,
        request: Option<(&str, &str)>,
        branch_registry: Option<&Connection>,
        revision_ctx: Option<&TopologyRevisionContext<'_>>,
    ) -> Result<u64, AppError> {
        kasirmu_bridge::topology::persistence::save_topology_json_at_key_with_revision(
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

    /// Test convenience wrapper: save a topology envelope under an explicit key.
    pub(crate) fn save_topology_json_at_key(
        conn: &Connection,
        nodes: Vec<Value>,
        wires: Vec<Value>,
        setting_key: &str,
    ) -> Result<u64, AppError> {
        save_topology_json_at_key_with_revision(
            conn,
            nodes,
            wires,
            setting_key,
            &[],
            None,
            None,
            None,
            None,
        )
    }

    /// Test-only legacy compat: serialise typed topology payloads to the
    /// settings store under the unscoped `oz-pos/topology` key.
    ///
    /// Writes the nodes + wires payloads as JSON under the
    /// `oz-pos/topology` key. Any previous topology is overwritten.
    /// The write is wrapped in a transaction to satisfy the project
    /// rule that all database writes must occur inside a transaction.
    ///
    /// Kept under `cfg(test)`: production topology persistence is exclusively
    /// `apply_topology_diff` (revision-guarded, semantic-gated, journaled).
    /// This helper round-trips the legacy typed payloads for the unit tests
    /// without exposing a second production write path.
    ///
    /// # Validation
    ///
    /// Structural validation is delegated to [`validate_topology_structure`]
    /// after the null-port normalization, so the validator sees the exact
    /// values that will be stored: node and wire IDs must be unique, node
    /// types/directions/ports must be known, and wire endpoints must
    /// reference existing nodes.
    pub(crate) fn save_topology_data(
        conn: &Connection,
        nodes: Vec<TopologyNodePayload>,
        wires: Vec<TopologyWirePayload>,
    ) -> Result<(), AppError> {
        // Normalize null ports to the editor's renderer defaults so the DB
        // never stores a wire with null from/to ports — the frontend loader
        // maps null -> undefined, forcing every consumer (e.g. the frontend
        // duplicate-wire detector) to re-apply these same defaults
        // (fromPort ?? 'right', toPort ?? 'left'). Done BEFORE validation so
        // the port checks below see the values that will actually be stored.
        let wires: Vec<TopologyWirePayload> = wires
            .into_iter()
            .map(|mut w| {
                // get_or_insert fills ONLY None — explicitly-set ports (e.g. a
                // bottom/top anchor chosen in the editor) survive untouched.
                w.from_port.get_or_insert(PortName::Right);
                w.to_port.get_or_insert(PortName::Left);
                w
            })
            .collect();

        // Reuse the shared structural validator (duplicate ids, unknown node
        // types/directions/ports, ghost endpoints) instead of maintaining a
        // second inline copy whose error text drifted from
        // validate_topology_structure. The node-id uniqueness check matters
        // beyond the duplicate-id error itself: without it the validator's
        // `node_ids` set would silently collapse duplicate node ids, making
        // wire endpoint resolution ambiguous (a wire pointing at "n1" could
        // resolve to either duplicate). The null-port normalization above ran
        // first, so these checks see the exact values that will be stored.
        validate_topology_structure(&nodes, &wires)?;

        let data = TopologyData { nodes, wires };
        let json = serde_json::to_string(&serde_json::json!({
            "schema_version": TOPOLOGY_SCHEMA_VERSION,
            "nodes": data.nodes,
            "wires": data.wires,
        }))
        .map_err(|e| AppError::Internal(e.to_string()))?;
        let tx = conn.unchecked_transaction()?;
        kasirmu_core::Settings::set(&tx, TOPOLOGY_SETTING_KEY, &json)?;
        tx.commit()?;
        Ok(())
    }

    /// Test-only legacy compat: load and deserialise persisted topology data.
    ///
    /// Returns `None` when no topology has been saved yet.
    ///
    /// Kept under `cfg(test)` with [`save_topology_data`]: production loads go
    /// through the `load_topology` command, which serves the raw JSON so the
    /// frontend's documented load-time healing can run.
    ///
    /// # Why ports stay raw on the load side
    ///
    /// This function deliberately does **not** normalize legacy null wire ports
    /// (rows written before `save_topology_data` gained its `get_or_insert`
    /// defaults). The loader is a faithful reflection of what is stored —
    /// normalizing here would mask rows that still need healing, and the
    /// frontend applies the renderer defaults (`fromPort ?? 'right'`, `toPort ??
    /// 'left'`) at every consumption point anyway. A load -> save cycle heals a
    /// legacy row via the save-side normalization; the load boundary stays raw.
    /// Pinned by the `..._preserves_raw_legacy_null_ports` test below.
    pub(crate) fn load_topology_data(conn: &Connection) -> Result<Option<TopologyData>, AppError> {
        let raw = kasirmu_core::Settings::get(conn, TOPOLOGY_SETTING_KEY)?;
        match raw {
            Some(json) => {
                let value: Value =
                    serde_json::from_str(&json).map_err(|e| AppError::Internal(e.to_string()))?;
                let data_value = if value.get("schema_version").is_some() {
                    validate_topology_envelope(&value)?;
                    serde_json::json!({
                        "nodes": value.get("nodes").cloned().unwrap_or(Value::Array(vec![])),
                        "wires": value.get("wires").cloned().unwrap_or(Value::Array(vec![])),
                    })
                } else {
                    value
                };
                let data: TopologyData = serde_json::from_value(data_value)
                    .map_err(|e| AppError::Internal(e.to_string()))?;
                Ok(Some(data))
            }
            None => Ok(None),
        }
    }
}

#[cfg(test)]
#[path = "persistence_tests.rs"]
mod tests;
