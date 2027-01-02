//! Topology persistence: branch-scoped settings keys, diagram template
//! save/load/list/delete, versioned envelope save, and the
//! cross-database Apply recovery journal with workspace compensation.
//!
//! Depends on the semantic engine (`crate::semantics`) for the
//! save/Apply-time gates and on `crate::revisions` for the revision row
//! written inside the save transaction. The pure settings-key,
//! runtime-plan and template-name helpers live in
//! `foundation::topology_envelope`; this module keeps re-exports and
//! error-converting wrappers, plus every database-backed
//! save/load/recovery body.
//!
//! CONTRACT — callers must gate: these helpers perform no session or
//! permission checks. The bridge command doors run authorization,
//! entitlement and quota gates before reaching this layer. Moved from
//! `kasirmu_bridge::topology::persistence` (2026-12-28).

use rusqlite::{Connection, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::TopologyError;
use crate::model::CreateInstanceRequest;

use kasirmu_core::topology::{
    has_semantic_fields, is_warehouse_operational_input_port, semantic_node_type, value_string,
};
use platform_core::StoreDatabaseManager;

use crate::revisions::*;
use crate::semantics::*;
use foundation::identity::classify_identity;
use foundation::topology_model::*;

/// Resolve the branch-scoped runtime plan key paired with a topology key;
/// pure body in `foundation::topology_envelope`.
pub fn topology_runtime_setting_key(topology_key: &str) -> Result<String, TopologyError> {
    foundation::topology_envelope::topology_runtime_setting_key(topology_key).map_err(Into::into)
}

/// Compile operational semantic wires into the runtime routing artifact;
/// pure body in `foundation::topology_envelope`.
pub use foundation::topology_envelope::compile_topology_runtime_plan;

/// Resolve the settings key for one branch topology; pure body in
/// `foundation::topology_envelope`, plus the reserved-segment refusal
/// below.
pub fn topology_setting_key(branch_id: Option<&str>) -> Result<String, TopologyError> {
    let key = foundation::topology_envelope::topology_setting_key(branch_id)
        .map_err(TopologyError::from)?;
    refuse_recovery_journal_key(&key)?;
    Ok(key)
}

/// Refuse the Apply recovery journal's settings key as a diagram key.
///
/// The journal lives at `oz-pos/topology/apply-recovery`, exactly the
/// key a branch named `apply-recovery` derives, so the two logical
/// records would share one settings row: persisting the journal
/// overwrites that branch's diagram, and a save carrying a request
/// ledger clears the recovery key inside its transaction, deleting
/// the envelope it just wrote and leaving the revision row to wedge
/// the next save's re-minted revision 1. No deployment can be using
/// the reserved segment successfully today, so refusing it converts
/// silent corruption into an explicit caller-named refusal. The
/// comparison is on the derived key, not the branch spelling, so the
/// guard follows the constants if either key ever moves. The diagram
/// write doors (`save_topology_json_at_key_with_registries`,
/// `restore_topology_setting`) run the same check on their direct
/// `setting_key`, which a caller could otherwise hand the journal
/// key without deriving it here.
fn refuse_recovery_journal_key(setting_key: &str) -> Result<(), TopologyError> {
    if setting_key == TOPOLOGY_APPLY_RECOVERY_KEY {
        return Err(TopologyError::Invalid(
            "topology branch id is reserved for the Apply recovery journal".into(),
        ));
    }
    Ok(())
}

/// Validate a merchant-supplied template name and return its stored form;
/// pure body in `foundation::topology_envelope`.
pub fn normalize_template_name(raw: &str) -> Result<String, TopologyError> {
    foundation::topology_envelope::normalize_template_name(raw).map_err(Into::into)
}

/// Settings key for one template under one branch's topology key.
pub use foundation::topology_envelope::template_setting_key;

/// Shared prefix of every template under one branch's topology key.
pub use foundation::topology_envelope::template_key_prefix;

/// Serialize one persistence payload, naming a fault as the Internal
/// error it is; pure body in `foundation::topology_envelope`.
pub fn serialize_json<T: Serialize>(value: &T, what: &str) -> Result<String, TopologyError> {
    foundation::topology_envelope::serialize_json(value, what).map_err(Into::into)
}

/// Save a diagram template. `payload` is the serialized canvas, opaque to the
/// backend: a template is a starting point a merchant edits before Apply, so it
/// deliberately does NOT run the diagram gates that `apply_topology_diff` runs.
pub fn template_save(
    conn: &Connection,
    topology_key: &str,
    raw_name: &str,
    payload: &Value,
) -> Result<(), TopologyError> {
    let name = normalize_template_name(raw_name)?;
    let key = template_setting_key(topology_key, &name);
    let json = serialize_json(payload, "topology template")?;
    kasirmu_core::Settings::set(conn, &key, &json)?;
    Ok(())
}

/// Load one diagram template, or `None` when it was never saved or has become
/// unreadable. A corrupt template is reported as absent rather than as an error:
/// the list is built from keys, so one bad row must not brick the whole panel.
pub fn template_load(
    conn: &Connection,
    topology_key: &str,
    raw_name: &str,
) -> Result<Option<Value>, TopologyError> {
    let name = normalize_template_name(raw_name)?;
    let key = template_setting_key(topology_key, &name);
    let Some(raw) = kasirmu_core::Settings::get(conn, &key)? else {
        return Ok(None);
    };
    Ok(serde_json::from_str(&raw).ok())
}

/// Names of a branch's templates, sorted for a stable list.
///
/// Scoped to a key prefix in SQL instead of `Settings::load_all`, which would
/// deserialize every stored setting — including every branch's diagram envelope
/// and runtime plan — merely to list a handful of names. The `LIKE` is only an
/// index-friendly prefilter: `%` and `_` are legal in a branch id and would
/// over-match, so each candidate is still checked with `starts_with`.
pub fn template_list(conn: &Connection, topology_key: &str) -> Result<Vec<String>, TopologyError> {
    let prefix = template_key_prefix(topology_key);
    // namespace: cross-vertical read settings granted (template names live in the settings namespace the diagram envelope uses; the prefix-scoped key listing has no settings facade equivalent)
    let mut stmt = conn
        .prepare("SELECT CAST(key AS BLOB), typeof(key) FROM settings WHERE key LIKE ?1 || '%'")?;
    // `filter_map(|r| r.ok())` silently DROPPED a key it could not read as TEXT.
    // Reachable, and measured: a `TEXT` key holding invalid UTF-8 matches the SQL
    // `LIKE` prefilter above (SQLite TEXT is bytes, and the comparison does not
    // decode), so the row IS produced here -- and then failed this read and
    // vanished.
    //
    // The panel would then show a shorter list with no error, and every template
    // name comes from this list -- so the merchant sees templates as missing while
    // `template_load` still reads them fine by name. Same shape as the
    // `filter_map(|r| r.ok())` that `list_workspaces` had to stop doing
    // (db/workspaces_instances_tests.rs:33-41). Unlike `template_load`, which
    // deliberately reports a CORRUPT VALUE as absent so one bad row cannot brick
    // the panel (:172-174), an unreadable KEY is an error: the list is what the
    // panel is built from, and there is no value to be absent.
    //
    // The exact-prefix recheck therefore runs on the raw key bytes,
    // BEFORE any TEXT decode: the `LIKE` prefilter over-matches
    // (`%`/`_` in a branch id are wildcards, and `LIKE` is ASCII
    // case-insensitive), so decoding first would let another
    // branch's unreadable key fail this branch's list even though
    // the recheck would have filtered it out unread. Only a key
    // under THIS branch's exact prefix is decoded -- and one that
    // is not TEXT, or does not decode, still refuses as above.
    let keys = stmt
        .query_map(rusqlite::params![prefix], |row| {
            Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut names = Vec::new();
    for (key, key_type) in keys {
        let Some(name) = key.strip_prefix(prefix.as_bytes()) else {
            continue;
        };
        if key_type != "text" {
            let stored_type = match key_type.as_str() {
                "blob" => rusqlite::types::Type::Blob,
                "integer" => rusqlite::types::Type::Integer,
                "real" => rusqlite::types::Type::Real,
                _ => rusqlite::types::Type::Null,
            };
            return Err(TopologyError::Db(rusqlite::Error::InvalidColumnType(
                0,
                "key".to_string(),
                stored_type,
            )));
        }
        let name = std::str::from_utf8(name).map_err(|e| {
            TopologyError::Db(rusqlite::Error::ToSqlConversionFailure(
                std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()).into(),
            ))
        })?;
        if !name.is_empty() && !name.contains('/') {
            names.push(name.to_owned());
        }
    }
    Ok(sort_template_names(names))
}

/// Delete one template. Returns `false` when it did not exist.
pub fn template_delete(
    conn: &Connection,
    topology_key: &str,
    raw_name: &str,
) -> Result<bool, TopologyError> {
    let name = normalize_template_name(raw_name)?;
    let key = template_setting_key(topology_key, &name);
    Ok(kasirmu_core::Settings::remove(conn, &key)?)
}

/// Sort template names for the list; pure body in
/// `foundation::topology_envelope`.
pub use foundation::topology_envelope::sort_template_names;

/// Save a versioned topology envelope under a settings key.
///
/// Runs the semantic-ownership and diagram-payload gates, then writes the
/// diagram and its compiled runtime plan in one IMMEDIATE transaction,
/// bumping the revision. With `expected_revision`, a concurrent writer that
/// committed first aborts this save with a `topology-revision-conflict`.
/// When `request` is given, the request ledger is persisted and the Apply
/// recovery journal is cleared in the same transaction.
///
/// When `revision_ctx` is given, an immutable revision row is written to
/// `topology_revisions` in THIS transaction (ADR #46 §3). The caller must NOT
/// write it instead: outside this transaction, history can either survive a
/// compensated Apply or go missing after a committed one. `None` is for the
/// `#[cfg(test)]` save helper, which is not a publish.
///
/// `branch_registry` (ADR #7): when given, the canonical Branch Location
/// profile may live in EITHER `conn` (global registry) or this connection
/// (the session store's database, where the scoped profile family writes
/// branch profiles). Pass `None` for single-registry callers and tests.
///
/// CONTRACT — callers must gate; this is not safe to call directly. It re-runs
/// semantic OWNERSHIP only (`validate_semantic_ownership[_in]` above, its first
/// statements), and nothing else: `validate_apply_gate`'s canonical-semantic
/// and structural checks, `validate_warehouse_quota`, `validate_warehouse_capacity`
/// and the session/entitlement resolution are the CALLER's, all of which
/// `crates/kasirmu-bridge/src/topology/commands.rs:925` is where Apply
/// reaches the save. A client that saves through this helper without
/// them can publish a diagram the Apply command would reject — the
/// hazard M4 (`.agents/archived/done-todo/done-todo-topology-editor.md:408`) exists to close.
///
/// STAYS `pub`, and the reason is a LIVE caller, not a shim: the desktop
/// test build reaches it through a chain — the mounted tests call the
/// `#[cfg(test)]` harness `apps/desktop-tauri/src/commands/topology/commands.rs:271`
/// `save_topology`, which calls the `#[cfg(test)]` wrapper
/// `apps/desktop-tauri/src/commands/topology/persistence.rs:212`
/// `save_topology_json_at_key`, then the adapter at `:154` in that file,
/// then the bridge wrapper `crates/kasirmu-bridge/src/topology/persistence.rs:99`,
/// which calls THIS function. Its sibling `validate_warehouse_quota`
/// had no such chain — that adapter was unreferenced and is now deleted.
/// This one cannot narrow until the round-trip harness is rehomed,
/// which is an `apps/**` change with its own owner.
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
) -> Result<u64, TopologyError> {
    // Thin adapter over the registries form (R4 alignment): one optional
    // extra registry becomes the two-element slice Apply used before the
    // target store joined it; the 40-odd test callers keep this shape.
    let registries: Vec<&Connection> = match branch_registry {
        Some(b) => vec![conn, b],
        None => vec![conn],
    };
    save_topology_json_at_key_with_registries(
        conn,
        nodes,
        wires,
        setting_key,
        resolved_issue_keys,
        expected_revision,
        request,
        &registries,
        revision_ctx,
    )
}

/// The registries form of the save-boundary ownership re-check.
///
/// `ownership_registries` is the caller's FULL set — every database whose
/// `locations` table may vouch for the canonical Branch Location profile.
/// Production Apply passes `[global, session, effective]` (R4, ruled
/// 2026-09-16, mirroring `validate_apply_gate`'s slice at its call site:
/// the save boundary that did NOT consult the target registry was the second
/// site of the same class and is the reason the R4 referee test
/// (`self_describing_store_passes_the_ownership_gate`) failed here first).
/// `conn` (the settings database the envelope lands in) is not implicit —
/// pass it explicitly as the first element; the old single-`branch_registry`
/// adapter constructs exactly `[conn]` or `[conn, b]`.
///
/// CONTRACT — callers must gate; this is not safe to call directly. It re-runs
/// semantic OWNERSHIP only (`validate_semantic_ownership_in`, its first
/// statement), and nothing else: `validate_apply_gate`'s canonical-semantic
/// and structural checks, `validate_warehouse_quota`, `validate_warehouse_capacity`
/// and the session/entitlement resolution are the CALLER's. A client that
/// saves through this helper without them can publish a diagram the Apply
/// command would reject — the hazard M4 (`.agents/archived/done-todo/done-todo-topology-editor.md:408`) exists
/// to close.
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
) -> Result<u64, TopologyError> {
    refuse_recovery_journal_key(setting_key)?;
    validate_semantic_ownership_in(ownership_registries, &nodes, &wires)?;
    // The legacy typed structs validate geometry and known serialized node
    // kinds. `branch-location` is a semantic alias, so normalize only the
    // temporary validation copy; the raw command payload is persisted intact.
    validate_diagram_payloads(&nodes, &wires)?;
    // IMMEDIATE transaction: BEGIN takes the reserved write lock up front, so
    // the revision read + conflict check below are atomic against peer
    // writers. Previously the read ran outside any lock (TOCTOU) — a
    // concurrent writer could commit between this read and this save's
    // commit, and both saves would succeed, silently dropping the peer's
    // revision (lost update). Serializing writers at BEGIN means a save that
    // blocks on a peer re-reads the fresh revision after the peer commits and
    // is rejected with a conflict.
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let current_revision = current_topology_revision(&tx, setting_key)?;
    if let Some(expected) = expected_revision
        && expected != current_revision
    {
        return Err(topology_validation(
            "topology-revision-conflict",
            None,
            None,
            None,
            format!("topology revision conflict: expected {expected}, current {current_revision}"),
        ));
    }
    let revision = current_revision.saturating_add(1);
    // The envelope counter is `u64`, but the revision row, the
    // replication watermark, `base_revision`, and the restore lookup
    // are all `i64`. Minting past `i64::MAX` would wrap the row
    // negative (newest sorts oldest, watermark never sees it, the
    // retention sweep deflates it first), and saturating at
    // `u64::MAX` would re-mint the same number over a live graph.
    // Refuse whole at the ceiling; the transaction has written
    // nothing yet, so the live envelope stays exactly as found.
    if revision > i64::MAX as u64 {
        return Err(TopologyError::Invalid(format!(
            "topology revision counter is at the i64 ceiling ({current_revision}); refusing to mint {revision}"
        )));
    }
    let runtime_key = topology_runtime_setting_key(setting_key)?;
    let runtime_branch_id = setting_key
        .strip_prefix(&format!("{TOPOLOGY_SETTING_KEY}/"))
        .map(str::to_owned);
    // Owned copy taken before `runtime_branch_id` moves into the compiler
    // below. Cloned rather than re-derived so the settings-key prefix rule
    // stays defined in exactly one place; a branch id is short and this runs
    // once per Apply.
    //
    // `unwrap_or_default()` yields `""` for the unscoped legacy graph, and the
    // revision row stores `""` rather than NULL for the reason the migration
    // header gives: UNIQUE ignores NULLs in both engines, so a nullable branch
    // would let the unscoped graph reuse a revision number.
    let revision_branch_id = runtime_branch_id.clone().unwrap_or_default();
    let runtime_plan = compile_topology_runtime_plan(&nodes, &wires, runtime_branch_id);
    let runtime_json = serialize_json(&runtime_plan, "topology runtime plan")?;
    let json = topology_envelope_json(&nodes, &wires, revision, resolved_issue_keys)?;
    kasirmu_core::Settings::set(&tx, setting_key, &json)?;
    kasirmu_core::Settings::set(&tx, &runtime_key, &runtime_json)?;
    if let Some((request_key, fingerprint)) = request {
        let ledger = topology_apply_ledger_json(revision, fingerprint)?;
        kasirmu_core::Settings::set(&tx, request_key, &ledger)?;
        kasirmu_core::Settings::remove(&tx, TOPOLOGY_APPLY_RECOVERY_KEY)?;
    }
    // ADR #46 §3: the revision row commits or rolls back with the envelope.
    // Placed after the envelope write so `json` is recorded byte-identically
    // to what `settings` now holds — a revision must be self-contained and
    // needs no reconstruction (§2).
    if let Some(ctx) = revision_ctx {
        let graph = TopologyRevisionGraph {
            envelope: &json,
            node_count: nodes.len(),
            wire_count: wires.len(),
        };
        insert_topology_revision(&tx, &revision_branch_id, revision, &graph, ctx)?;
    }
    tx.commit()?;
    Ok(revision)
}

/// Snapshot of a workspace row touched by a topology Apply.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceApplySnapshot {
    /// Workspace instance id.
    pub id: String,
    /// Display name at snapshot time.
    pub name: String,
    /// Description at snapshot time.
    pub description: String,
    /// Colour at snapshot time.
    pub colour: Option<String>,
    /// Controlled business purpose key at snapshot time.
    pub purpose_key: String,
    /// Lifecycle status at snapshot time.
    pub status: String,
}

/// Persisted cross-database Apply recovery journal record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologyApplyRecovery {
    /// Store the Apply is scoped to (cross-database compensation identity).
    pub store_id: String,
    /// Branch the topology diff belongs to, when scoped.
    #[serde(default)]
    pub topology_branch_id: Option<String>,
    /// Workspace instance creations to replay on compensation.
    pub creations: Vec<CreateInstanceRequest>,
    /// Pre-mutation workspace row snapshots for restore-on-failure.
    pub snapshots: Vec<WorkspaceApplySnapshot>,
    /// Exact previous topology setting JSON to restore on compensation.
    pub previous_topology: Option<String>,
    /// Exact canonical diagram JSON expected after the Apply. Recovery uses
    /// it to distinguish a crash before the global write from a crash after
    /// it, because the workspace and global databases cannot share a SQLite
    /// transaction.
    #[serde(default)]
    pub desired_topology: Option<String>,
}

/// Restore the topology setting after a compensating Apply failure.
///
/// Diagram settings and workspace instances live in separate SQLite
/// databases, so Apply uses a forward-write plus compensation boundary. The
/// restore itself is transactional and preserves the exact prior raw setting,
/// including legacy envelopes.
///
/// The compiled runtime plan is restored in the same transaction: save
/// and replication write diagram + plan as one atomic pair and the
/// KDS/stock-routing consumers read only the plan, so restoring the
/// diagram alone would leave them routing by the compensated-away
/// topology — targeting workspaces the compensation just deleted. A
/// legacy recovery journal (no `desired_topology`) reaches this restore
/// after a crash past the global commit, where the live plan is the new
/// topology's. A previous envelope carrying nodes/wires arrays recompiles
/// its plan exactly as save compiled it; a previous with no compilable
/// graph (legacy/corrupt bytes, restored verbatim above) and the
/// no-previous case remove the plan instead, so no stale routes survive
/// a diagram that does not describe them. An absent plan is the
/// consumers' legacy fallback, never a wrong route.
pub fn restore_topology_setting(
    conn: &Connection,
    setting_key: &str,
    previous: Option<&str>,
) -> Result<(), TopologyError> {
    refuse_recovery_journal_key(setting_key)?;
    let runtime_key = topology_runtime_setting_key(setting_key)?;
    let tx = conn.unchecked_transaction()?;
    match previous {
        Some(json) => {
            kasirmu_core::Settings::set(&tx, setting_key, json)?;
            let graph = serde_json::from_str::<Value>(json).ok().and_then(|value| {
                let nodes = value.get("nodes")?.as_array()?.clone();
                let wires = value.get("wires")?.as_array()?.clone();
                Some((nodes, wires))
            });
            match graph {
                Some((nodes, wires)) => {
                    let branch_id = setting_key
                        .strip_prefix(&format!("{TOPOLOGY_SETTING_KEY}/"))
                        .map(str::to_owned);
                    let plan = compile_topology_runtime_plan(&nodes, &wires, branch_id);
                    let plan_json = serialize_json(&plan, "topology runtime plan")?;
                    kasirmu_core::Settings::set(&tx, &runtime_key, &plan_json)?;
                }
                None => {
                    kasirmu_core::Settings::remove(&tx, &runtime_key)?;
                }
            }
        }
        None => {
            kasirmu_core::Settings::remove(&tx, setting_key)?;
            kasirmu_core::Settings::remove(&tx, &runtime_key)?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Persist the Apply compensation journal for crash-recovery replay.
pub fn persist_topology_recovery(
    conn: &Connection,
    recovery: &TopologyApplyRecovery,
) -> Result<(), TopologyError> {
    let json = serialize_json(recovery, "topology recovery")?;
    let tx = conn.unchecked_transaction()?;
    kasirmu_core::Settings::set(&tx, TOPOLOGY_APPLY_RECOVERY_KEY, &json)?;
    tx.commit()?;
    Ok(())
}

/// Remove the Apply compensation journal once both databases are settled.
pub fn clear_topology_recovery(conn: &Connection) -> Result<(), TopologyError> {
    let tx = conn.unchecked_transaction()?;
    kasirmu_core::Settings::remove(&tx, TOPOLOGY_APPLY_RECOVERY_KEY)?;
    tx.commit()?;
    Ok(())
}

/// Complete a previously interrupted cross-database Apply before accepting a
/// new mutation. The journal is intentionally retained until both databases
/// are restored, making compensation retryable after a process crash or
/// transient database lock.
pub async fn recover_pending_topology_apply_at_startup(
    db: &tokio::sync::Mutex<Connection>,
    db_manager: &StoreDatabaseManager,
    apply_lock: &tokio::sync::Mutex<()>,
) -> Result<(), TopologyError> {
    let expected_store_id = {
        let db = db.lock().await;
        let Some(raw) = kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY)? else {
            return Ok(());
        };
        serde_json::from_str::<TopologyApplyRecovery>(&raw)
            .map(|recovery| recovery.store_id)
            .map_err(|e| {
                TopologyError::Internal(format!("invalid topology recovery journal: {e}"))
            })?
    };
    let _apply_guard = apply_lock.lock().await;
    recover_pending_topology_apply(db, db_manager, &expected_store_id).await
}

/// Replay or compensate a pending cross-database Apply for one store.
///
/// Shared by the startup recovery daemon and the tests; verifies the journal
/// belongs to the expected store before touching either database.
///
/// Precondition: the caller must already hold the topology apply lock (see
/// [`recover_pending_topology_apply_at_startup`]) and must have authorized the
/// topology write through the command-layer gate; this helper performs no
/// permission gate of its own.
pub async fn recover_pending_topology_apply(
    db: &tokio::sync::Mutex<Connection>,
    db_manager: &StoreDatabaseManager,
    expected_store_id: &str,
) -> Result<(), TopologyError> {
    let recovery = {
        let db = db.lock().await;
        kasirmu_core::Settings::get(&db, TOPOLOGY_APPLY_RECOVERY_KEY)?
            .map(|json| serde_json::from_str::<TopologyApplyRecovery>(&json))
            .transpose()
            .map_err(|e| {
                TopologyError::Internal(format!("invalid topology recovery journal: {e}"))
            })?
    };
    let Some(recovery) = recovery else {
        return Ok(());
    };
    if recovery.store_id != expected_store_id {
        return Err(TopologyError::Internal(format!(
            "topology Apply recovery is pending for store {}, not {}",
            recovery.store_id, expected_store_id
        )));
    }
    // If the desired diagram is already present, the process crashed after
    // the global commit but before clearing the journal. Do not compensate a
    // successful Apply; simply finalize the journal.
    if let Some(desired) = recovery.desired_topology.as_deref() {
        let current = {
            let db = db.lock().await;
            let key = topology_setting_key(recovery.topology_branch_id.as_deref())?;
            kasirmu_core::Settings::get(&db, &key)?
        };
        if current.as_deref() == Some(desired) {
            let db = db.lock().await;
            clear_topology_recovery(&db)?;
            return Ok(());
        }
    }
    compensate_workspace_diff(
        db_manager,
        &recovery.store_id,
        &recovery.creations,
        &recovery.snapshots,
    )
    .await?;
    {
        let db = db.lock().await;
        let setting_key = topology_setting_key(recovery.topology_branch_id.as_deref())?;
        restore_topology_setting(&db, &setting_key, recovery.previous_topology.as_deref())?;
        clear_topology_recovery(&db)?;
    }
    Ok(())
}

/// Capture rows that the workspace portion of Apply will update or archive.
///
/// Precondition: internally ungated - call only from inside an authorized
/// topology Apply (the command layer holds the apply lock and the
/// `topology_settings_write` gate there); this helper locks the store
/// connection itself and needs no caller-held lock.
pub async fn snapshot_workspace_rows(
    db_manager: &StoreDatabaseManager,
    store_id: &str,
    updates: &[UpdateInstanceRequest],
    archives: &[String],
) -> Result<Vec<WorkspaceApplySnapshot>, TopologyError> {
    let conn = db_manager
        .open_store(store_id)
        .map_err(|e| TopologyError::Internal(format!("opening store db for compensation: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| TopologyError::Internal(format!("store db lock for compensation: {e}")))?;
    let mut ids = std::collections::HashSet::new();
    ids.extend(updates.iter().map(|item| item.id.as_str()));
    ids.extend(archives.iter().map(String::as_str));
    let mut snapshots = Vec::with_capacity(ids.len());
    for id in ids {
        // Duplicate-identity refusal, the workspace twin of the
        // revision doors: two rows carrying one workspace id --
        // possible only without the PRIMARY KEY -- must refuse
        // instead of first-row-wins, or the snapshot captures
        // whichever twin the scan visits first and compensation
        // later rewrites BOTH rows to that one snapshot.
        let mut stmt = db
            .prepare(
                "SELECT id, name, description, colour, purpose_key, status \
                 FROM workspace_instances WHERE id = ?1 COLLATE BINARY LIMIT 2",
            )
            .map_err(|e| TopologyError::Internal(format!("snapshot workspace {id}: {e}")))?;
        let mut rows = stmt
            .query_map(rusqlite::params![id], |row| {
                Ok(WorkspaceApplySnapshot {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    colour: row.get(3)?,
                    purpose_key: row.get(4)?,
                    status: row.get(5)?,
                })
            })
            .map_err(|e| TopologyError::Internal(format!("snapshot workspace {id}: {e}")))?;
        let row = rows
            .next()
            .transpose()
            .map_err(|e| TopologyError::Internal(format!("snapshot workspace {id}: {e}")))?
            .ok_or_else(|| {
                TopologyError::Internal(format!("snapshot workspace {id}: no such workspace"))
            })?;
        if rows
            .next()
            .transpose()
            .map_err(|e| TopologyError::Internal(format!("snapshot workspace {id}: {e}")))?
            .is_some()
        {
            return Err(TopologyError::Internal(format!(
                "workspace {id} matches more than one row; identity is ambiguous"
            )));
        }
        snapshots.push(row);
    }
    Ok(snapshots)
}

/// The full-payload match naming the row one Apply creation
/// inserted (see `compensate_workspace_diff`): the duplicate
/// pre-check counts rows matching it and the delete removes the
/// row matching it, so the two must read the same predicate --
/// a count judged by a looser match than the delete would refuse
/// compensation the delete would have performed safely, and a
/// tighter one would let the delete destroy both twins.
const CREATION_MATCH_PREDICATE: &str = "id = ?1 COLLATE BINARY AND type_key = ?2 COLLATE BINARY \
    AND location_id = ?3 COLLATE BINARY \
    AND name = ?4 COLLATE BINARY AND description = ?5 COLLATE BINARY \
    AND colour IS ?6 COLLATE BINARY \
    AND purpose_key = ?7 COLLATE BINARY AND status = 'active' \
    AND bound_location_id IS NULL";

/// Bindings for [`CREATION_MATCH_PREDICATE`], in placeholder order:
/// the Apply CRUD insert's normalisation (name trimmed, absent
/// description stored empty, absent purpose stored 'general').
fn creation_match_params(
    creation: &CreateInstanceRequest,
) -> (&str, &str, &str, &str, &str, Option<&str>, &str) {
    (
        &creation.id,
        &creation.type_key,
        &creation.store_id,
        creation.name.trim(),
        creation.description.as_deref().unwrap_or(""),
        creation.colour.as_deref(),
        creation.purpose_key.as_deref().unwrap_or("general"),
    )
}

/// Compensate workspace mutations after a global diagram write fails.
///
/// Precondition: internally ungated - call only to roll back an already
/// authorized topology Apply whose global write failed (the command layer
/// holds the apply lock and the `topology_settings_write` gate in that
/// window); this helper locks the store connection itself and writes in one
/// transaction.
pub async fn compensate_workspace_diff(
    db_manager: &StoreDatabaseManager,
    store_id: &str,
    creations: &[CreateInstanceRequest],
    snapshots: &[WorkspaceApplySnapshot],
) -> Result<(), TopologyError> {
    let conn = db_manager
        .open_store(store_id)
        .map_err(|e| TopologyError::Internal(format!("opening store db for rollback: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| TopologyError::Internal(format!("store db lock for rollback: {e}")))?;
    let tx = db.unchecked_transaction()?;
    // Duplicate-identity refusal before any mutation, the workspace
    // twin of the revision pin/retention doors: two rows carrying
    // one workspace id -- possible only without the PRIMARY KEY --
    // make every compensation write ambiguous. The snapshot restore
    // below updates by id alone, so it would rewrite BOTH twins to
    // one snapshot; the creation delete matches the full creation
    // payload, so two identical rows would both be destroyed when
    // only one can be the row this Apply created (the other is the
    // pre-existing workspace the creation collided with). Refuse
    // whole and mutate nothing: the recovery journal is retained,
    // so compensation stays retryable once the duplicate is
    // repaired. A creation whose payload matches at most one row
    // still deletes that row even beside a non-matching twin --
    // the payload, not the id alone, names the created row.
    for snapshot in snapshots {
        let matches: i64 = tx.query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM workspace_instances \
             WHERE id = ?1 COLLATE BINARY LIMIT 2)",
            rusqlite::params![snapshot.id],
            |row| row.get(0),
        )?;
        if matches > 1 {
            return Err(TopologyError::Internal(format!(
                "workspace {} matches more than one row; identity is ambiguous",
                snapshot.id
            )));
        }
    }
    for creation in creations {
        let matches: i64 = tx.query_row(
            &format!(
                "SELECT COUNT(*) FROM (SELECT 1 FROM workspace_instances \
                 WHERE {CREATION_MATCH_PREDICATE} LIMIT 2)"
            ),
            creation_match_params(creation),
            |row| row.get(0),
        )?;
        if matches > 1 {
            return Err(TopologyError::Internal(format!(
                "workspace {} matches more than one row; identity is ambiguous",
                creation.id
            )));
        }
    }
    for creation in creations {
        // Delete only a row that still matches what this creation would
        // have inserted (the Apply CRUD insert's normalisation: name
        // trimmed, absent description stored empty, absent purpose
        // stored 'general', status 'active', bound_location_id left
        // NULL). The recovery journal is
        // persisted BEFORE workspace CRUD, so a crash before the journal
        // is cleared can replay compensation for a creation that merely
        // collided with a pre-existing workspace; deleting that row by
        // id alone would destroy a workspace this Apply never created.
        // A mismatched row is left intact. Residual: a pre-existing row
        // coincidentally identical in every compared field is still
        // deleted, and a created row mutated after the Apply (renamed,
        // archived) is left behind rather than deleted -- both need a
        // journal-recorded creation receipt to close fully, and leaving
        // an orphan is the safe side of that trade.
        tx.execute(
            &format!("DELETE FROM workspace_instances WHERE {CREATION_MATCH_PREDICATE}"),
            creation_match_params(creation),
        )?;
    }
    for snapshot in snapshots {
        // Restore only what Apply CRUD can write: name and purpose_key
        // on update, status on archive. Description and colour are
        // never written by Apply (its update passes None/None), so
        // rewriting them here could only clobber an edit made after
        // the snapshot -- e.g. between a crash and recovery replay.
        tx.execute(
            "UPDATE workspace_instances
             SET name = ?2, purpose_key = ?3,
                 status = ?4, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1 COLLATE BINARY",
            rusqlite::params![
                snapshot.id,
                snapshot.name,
                snapshot.purpose_key,
                snapshot.status,
            ],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Verify the canonical Branch Location exists in the given registry
/// database.
///
/// Single-registry form of [`validate_semantic_ownership_in`]; see it for
/// the ownership contract and the ADR #7 rationale for multiple
/// registries.
pub fn validate_semantic_ownership(
    conn: &Connection,
    nodes: &[Value],
    wires: &[Value],
) -> Result<(), TopologyError> {
    validate_semantic_ownership_in(&[conn], nodes, wires)
}

/// Verify the canonical Branch Location exists in at least one of the
/// given registry databases.
///
/// ADR #7: the scoped store-profile family (create/list/delete) writes
/// branch profiles into the **session store's** database, while the global
/// database only carries the seeded default profile. A branch created
/// after bootstrap therefore never appears in the global registry, and a
/// diagram referencing it must not be rejected with
/// `unknown-branch-location`. Ownership passes when the profile id exists
/// in ANY registry; the semantic-shape checks (missing/multiple branch
/// locations) still run once, on the first registry.
pub fn validate_semantic_ownership_in(
    registries: &[&Connection],
    nodes: &[Value],
    wires: &[Value],
) -> Result<(), TopologyError> {
    validate_semantic_json(nodes, wires)?;
    if !has_semantic_fields(nodes, wires) {
        return Ok(());
    }
    // `validate_semantic_json` above already refuses a semantic graph
    // whose Branch Location carries no store_profile_id
    // (`branch-location-missing-identity`), so a missing profile here
    // is unreachable today. It must still fail closed if that gate
    // ever relaxes: an empty profile matches no registry row and
    // refuses as unknown below, where returning Ok would let an
    // unidentified branch publish unchecked.
    let profile_id = semantic_branch_profile_id(nodes, wires).unwrap_or_default();
    for conn in registries {
        // Exact profile identity, not the column's declared
        // collation (the revision doors pin the same way): under a
        // rebuilt/restored `COLLATE NOCASE` locations table, a
        // case-variant profile spelling would be vouched for by a
        // distinct stored profile and Apply would publish routing
        // for a branch profile that does not exactly exist. The
        // workspace snapshot/compensation predicates above carry
        // the same pin: compensation deletes and rewrites by id,
        // so a loose match there destroys a workspace the journal
        // never named.
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM locations WHERE id = ?1 COLLATE BINARY)",
            rusqlite::params![profile_id],
            |row| row.get(0),
        )?;
        if exists {
            return Ok(());
        }
    }
    Err(topology_validation(
        "unknown-branch-location",
        None,
        None,
        None,
        format!("Branch Location references unknown store_profile_id: {profile_id}"),
    ))
}

/// Pre-mutation validation gate for a topology Apply.
///
/// Rejects malformed diagrams BEFORE any workspace creation, update, or
/// archival. The semantic ownership checks are DB-backed (branch identity
/// must exist); the structural checks (duplicate node/wire ids, unknown
/// node types, unknown directions/ports, ghost endpoints) must also run
/// here — running them only at the final save would let a malformed
/// diagram mutate workspace rows and then fail at save, forcing the
/// compensation cycle to unwind a partial apply.
///
/// CONTRACT — this is the gate, not a helper behind it: a caller that mutates
/// workspaces or saves an envelope without having run it first has skipped the
/// only place the canonical semantic shape is required. Production runs it
/// from `apply_topology_diff`'s ownership block in
/// `crates/kasirmu-bridge/src/topology/commands.rs` (the `validate_apply_gate`
/// call), before the workspace block — by name, not line number, because
/// R4 moved the block an earlier citation pointed at.
///
/// STAYS `pub` (M4, `.agents/archived/done-todo/done-todo-topology-editor.md:408`): the
/// extraction to this crate ended the old `pub(crate)` narrowing — the
/// bridge Apply caller at `crates/kasirmu-bridge/src/topology/commands.rs:733`
/// plus mounted tests reach it, so the contract above is the gate.
pub fn validate_apply_gate(
    registries: &[&Connection],
    nodes: &[Value],
    wires: &[Value],
) -> Result<(), TopologyError> {
    // Production Apply is the strict semantic boundary. Legacy geometric
    // payloads remain readable by the low-level load/save compatibility
    // helpers, but they must not bypass ownership and entitlement checks on
    // the authenticated mutation command.
    if !has_semantic_fields(nodes, wires) {
        return Err(topology_validation(
            "semantic-contract-required",
            None,
            None,
            None,
            "topology Apply requires canonical semantic node and wire fields",
        ));
    }
    validate_semantic_ownership_in(registries, nodes, wires)?;
    validate_diagram_payloads(nodes, wires)
}

/// Enforce the subscription-tier warehouse count quota for a topology save.
///
/// CONTRACT — callers must gate; this is not safe to call directly. It checks
/// ONE axis (tier × warehouse count) and no others: not `validate_apply_gate`
/// (semantic shape, ownership, structural validity), not
/// `validate_warehouse_capacity`, not session authority, not the revision
/// conflict. A command that reaches for this helper alone has bypassed every
/// other gate on the path. Production calls it at
/// `crates/kasirmu-bridge/src/topology/commands.rs:813`, after the apply gate.
///
/// STAYS `pub` (M4, `.agents/archived/done-todo/done-todo-topology-editor.md:408`): the
/// extraction to this crate ended the old `pub(crate)` narrowing and the
/// desktop shell's `#[allow(dead_code)]` adapter is deleted. Its callers
/// are the bridge Apply path above plus the mounted `persistence_tests.rs`
/// and `topology_command_tests.rs` cases, so no client can reach a quota
/// check that skipped the gates above it.
pub fn validate_warehouse_quota(
    nodes: &[Value],
    tier: &kasirmu_core::subscription::SubscriptionTier,
) -> Result<(), TopologyError> {
    if let Some(limit) = tier.max_warehouses()
        && nodes
            .iter()
            .filter(|node| value_string(node, "type") == Some("warehouse"))
            .count() as i64
            > limit
    {
        return Err(TopologyError::PermissionDenied(format!(
            "topology warehouse quota exceeded: limit {limit}"
        )));
    }
    Ok(())
}

/// Enforce the backend-owned warehouse capacity invariant for tiers that
/// expose capacity-aware routing. UI validation remains useful feedback, but
/// a direct IPC caller must not be able to route stock into a full warehouse.
///
/// Present numeric stock metadata (`stock`, `capacity`,
/// `lowStockThreshold`) must additionally be finite and non-negative on
/// EVERY tier: the editor inputs refuse negative values, so a negative
/// reaching this door came from a caller bypassing the editor, and it
/// poisons the routing arms below (negative stock fabricates room, a
/// negative threshold silently disables the low-stock warning). Absent
/// or non-numeric fields stay outside the gate, as before.
pub fn validate_warehouse_capacity(
    nodes: &[Value],
    wires: &[Value],
    tier: &kasirmu_core::subscription::SubscriptionTier,
    resolved_issue_keys: &[String],
) -> Result<(), TopologyError> {
    for warehouse in nodes
        .iter()
        .filter(|node| semantic_node_type(node) == Some("warehouse"))
    {
        let Some(metadata) = warehouse.get("metadata") else {
            continue;
        };
        for field in ["stock", "capacity", "lowStockThreshold"] {
            if let Some(value) = metadata.get(field).and_then(Value::as_f64)
                && (!value.is_finite() || value < 0.0)
            {
                let warehouse_id = value_string(warehouse, "id");
                return Err(topology_validation(
                    "warehouse-invalid-capacity-metadata",
                    warehouse_id,
                    None,
                    None,
                    format!(
                        "warehouse {} has invalid {field} metadata ({value}): \
                         stock metadata must be finite and non-negative",
                        warehouse_id.unwrap_or("<unknown>")
                    ),
                ));
            }
        }
    }
    if !matches!(
        tier,
        kasirmu_core::subscription::SubscriptionTier::Pro
            | kasirmu_core::subscription::SubscriptionTier::Premium
            | kasirmu_core::subscription::SubscriptionTier::Enterprise
    ) {
        return Ok(());
    }
    for warehouse in nodes
        .iter()
        .filter(|node| semantic_node_type(node) == Some("warehouse"))
    {
        let Some(metadata) = warehouse.get("metadata") else {
            continue;
        };
        let Some(stock) = metadata.get("stock").and_then(Value::as_f64) else {
            continue;
        };
        let Some(capacity) = metadata.get("capacity").and_then(Value::as_f64) else {
            continue;
        };
        let warehouse_id = value_string(warehouse, "id");
        if stock >= capacity
            && let Some(wire) = wires.iter().find(|wire| {
                value_string(wire, "to_node_id") == warehouse_id
                    && is_warehouse_operational_input_port(value_string(wire, "to_port_id"))
                    && matches!(
                        value_string(wire, "relationship_type"),
                        Some("stock-routing" | "inventory-transfer")
                    )
            })
        {
            return Err(topology_validation(
                "warehouse-at-capacity",
                warehouse_id,
                value_string(wire, "id"),
                value_string(wire, "to_port_id"),
                format!(
                    "warehouse {} is at capacity ({stock}/{capacity})",
                    warehouse_id.unwrap_or("<unknown>")
                ),
            ));
        }

        // A capacity-aware warehouse with room must have an operational
        // stock/transfer route unless the user explicitly dismissed this
        // branch-scoped prompt in the topology document. This mirrors the
        // frontend contract but remains authoritative for direct IPC callers.
        if stock < capacity {
            let has_operational_route = wires.iter().any(|wire| {
                value_string(wire, "to_node_id") == warehouse_id
                    && is_warehouse_operational_input_port(value_string(wire, "to_port_id"))
                    && matches!(
                        value_string(wire, "relationship_type"),
                        Some("stock-routing" | "inventory-transfer")
                    )
            });
            let issue_key = format!(
                "node:{}:topology-validation-warehouse-missing-stock-routing",
                warehouse_id.unwrap_or_default()
            );
            if !has_operational_route && !resolved_issue_keys.iter().any(|key| key == &issue_key) {
                return Err(topology_validation(
                    "warehouse-missing-stock-routing",
                    warehouse_id,
                    None,
                    None,
                    format!(
                        "warehouse {} has capacity but no operational stock or transfer route",
                        warehouse_id.unwrap_or("<unknown>")
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Parse raw diagram values into the legacy typed payloads and run the
/// structural validator (duplicate ids, unknown types/directions/ports,
/// ghost endpoints) without persisting them. `branch-location` is a
/// semantic alias, so normalize it only for the temporary validation copy;
/// the raw command payload is persisted intact.
pub fn validate_diagram_payloads(nodes: &[Value], wires: &[Value]) -> Result<(), TopologyError> {
    let typed_node_values: Vec<Value> = nodes
        .iter()
        .map(|node| {
            let mut node = node.clone();
            if node.get("type").and_then(Value::as_str) == Some("branch-location") {
                node["type"] = Value::String("store".into());
            }
            node
        })
        .collect();
    let typed_nodes: Vec<TopologyNodePayload> =
        serde_json::from_value(Value::Array(typed_node_values))
            .map_err(|e| TopologyError::Internal(format!("invalid topology nodes: {e}")))?;
    let typed_wires: Vec<TopologyWirePayload> =
        serde_json::from_value(Value::Array(wires.to_vec()))
            .map_err(|e| TopologyError::Internal(format!("invalid topology wires: {e}")))?;
    // Reuse the existing structural validator without persisting its legacy
    // representation — the save callers write the raw command payload intact.
    validate_topology_structure(&typed_nodes, &typed_wires)
}

/// Build the `invalid-identity` refusal for one typed identity field,
/// the same structured code the semantic gate reports.
fn invalid_identity(node_id: Option<&str>, wire_id: Option<&str>, field: &str) -> TopologyError {
    topology_validation(
        "invalid-identity",
        node_id,
        wire_id,
        None,
        format!("{field} must be a non-empty identity without whitespace or control characters"),
    )
}

/// Validate typed node and wire structure without persisting it.
pub fn validate_topology_structure(
    nodes: &[TopologyNodePayload],
    wires: &[TopologyWirePayload],
) -> Result<(), TopologyError> {
    let mut node_ids = std::collections::HashSet::new();
    for node in nodes {
        // Typed payloads always carry ids, so there is no legacy
        // missing-id case: a blank, padded or control spelling is
        // malformed and refuses before duplicate/type checks can read
        // it as a distinct node.
        if classify_identity(&node.id).is_err() {
            return Err(invalid_identity(Some(&node.id), None, "node id"));
        }
        if !node_ids.insert(&node.id) {
            return Err(TopologyError::Internal(format!(
                "duplicate node id: {}",
                node.id
            )));
        }
        if node.node_type == NodeType::Unknown {
            return Err(TopologyError::Internal(format!(
                "node {} has unknown type",
                node.id
            )));
        }
    }
    let mut wire_ids = std::collections::HashSet::new();
    for wire in wires {
        if classify_identity(&wire.id).is_err() {
            return Err(invalid_identity(None, Some(&wire.id), "wire id"));
        }
        for (endpoint, node_id) in [
            ("from_node_id", &wire.from_node_id),
            ("to_node_id", &wire.to_node_id),
        ] {
            if classify_identity(node_id).is_err() {
                return Err(invalid_identity(Some(node_id), Some(&wire.id), endpoint));
            }
        }
        if !wire_ids.insert(&wire.id) {
            return Err(TopologyError::Internal(format!(
                "duplicate wire id: {}",
                wire.id
            )));
        }
        if wire.direction == WireDirection::Unknown {
            return Err(TopologyError::Internal(format!(
                "wire {} has unknown direction",
                wire.id
            )));
        }
        if wire.from_port == Some(PortName::Unknown) || wire.to_port == Some(PortName::Unknown) {
            return Err(TopologyError::Internal(format!(
                "wire {} has unknown port",
                wire.id
            )));
        }
        if !node_ids.contains(&wire.from_node_id) {
            return Err(TopologyError::Internal(format!(
                "wire {} references unknown from_node_id: {}",
                wire.id, wire.from_node_id
            )));
        }
        if !node_ids.contains(&wire.to_node_id) {
            return Err(TopologyError::Internal(format!(
                "wire {} references unknown to_node_id: {}",
                wire.id, wire.to_node_id
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "topology_persistence_tests.rs"]
mod topology_persistence_tests;

#[cfg(test)]
#[path = "persistence_tests.rs"]
mod persistence_tests;
